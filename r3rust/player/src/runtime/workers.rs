//! Coalesced board commands and network operations off the event thread.

use crate::platform::evdev::realtime_us;
use crate::platform::{dac, peripherals};
use crate::runtime::diagnostics::monotonic_us;
use crate::shell::{Route, WifiAp};
use crate::{audio, media, system};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---- system settings -----------------------------------------------------

fn amixer(args: &[&str]) {
    // 用绝对路径：设备上 setsid 启动的进程 PATH 不一定含 /usr/bin。
    match std::process::Command::new("/usr/bin/amixer")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
    {
        Ok(s) if s.success() => {}
        Ok(s) => eprintln!("amixer {:?} exit {:?}", args, s.code()),
        Err(e) => eprintln!("amixer {:?} failed: {}", args, e),
    }
}

fn set_hw_volume(v: i32) {
    // 音量归音频层持有：打开 PCM 时驱动会重置控件，那边会自动重放。
    audio::set_volume(v);
}

pub(super) fn init_mixer(volume: i32) {
    dac::poll_socket();
    amixer(&["-c", "0", "cset", "numid=9", "0"]);
    set_hw_volume(volume);
}

/// Slow system commands (amixer, ifconfig, hciconfig) run on a worker
/// thread so touch handling never waits on a process spawn. Bursts are
/// coalesced: only the newest queued job runs.
#[derive(Clone)]
pub(super) enum SysJob {
    Dac,
    Line(bool, u32),
    Lamp(u8),
    /// 界面心跳。界面线程只发序号和状态，读 /proc/uptime 与写盘都在工作线程。
    Beat {
        seq: u32,
        route: Route,
        playing: bool,
    },
    Wifi(bool),
    WifiScan,
    WifiSelect(String),
    WifiConnect {
        ssid: String,
        psk: String,
        open: bool,
    },
    /// 系统时钟已经由界面线程设好，这里只回写 RTC 并留证据。
    Clock,
    /// 按需网络校时。失败只记事件，不改时间。
    Ntp,
}

/// 后台线程采集、Poller 每 2 秒取一次的网络状态。
#[derive(Default)]
pub(super) struct NetState {
    pub(super) wifi_aps: Vec<WifiAp>,
    pub(super) wifi_saved: Vec<(String, String)>,
    pub(super) wifi_ssid: String,
    pub(super) wifi_scanning: bool,
}

use crate::platform::io::background_priority;

pub(super) fn spawn_sys_worker(
    net: Arc<Mutex<NetState>>,
    state: Arc<media::SharedState>,
) -> std::sync::mpsc::Sender<SysJob> {
    let (tx, rx) = std::sync::mpsc::channel::<SysJob>();
    std::thread::spawn(move || {
        background_priority();
        // Never drop an unrelated
        // operation (e.g. a DAC change immediately followed by volume).
        // The switch driver already debounces its ADC/GPIO for 200 ms.
        // Only read its cached states here, without polling the DAC bus.
        let mut probe = Instant::now();
        loop {
            if Instant::now() >= probe {
                dac::poll_socket();
                probe = Instant::now()
                    + Duration::from_millis(if dac::socket().1 { 1000 } else { 125 });
            }
            let job = match rx.recv_timeout(probe.saturating_duration_since(Instant::now())) {
                Ok(job) => job,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let n = net.clone();
            match job {
                SysJob::Line(on, key) => dac::choose_line(on, key, &state),
                SysJob::Dac => dac::apply(false),
                SysJob::Lamp(v) => peripherals::lamp(v),
                SysJob::Beat {
                    seq,
                    route,
                    playing,
                } => {
                    let state = format!("{route:?}{}", if playing { "+play" } else { "" });
                    let uptime = std::fs::read_to_string("/proc/uptime").unwrap_or_default();
                    let beat = system::watchdog::Beat {
                        pid: std::process::id() as i32,
                        seq,
                        uptime_s: system::watchdog::uptime_s(&uptime).unwrap_or(0),
                        state,
                    };
                    if let Err(e) = system::watchdog::write(system::watchdog::BEAT, &beat) {
                        eprintln!("heartbeat: {e}");
                    }
                }
                SysJob::Wifi(on) => spawn_net(move || set_wifi(on)),
                SysJob::WifiScan => spawn_net(move || wifi_scan(&n)),
                SysJob::WifiSelect(id) => spawn_net(move || {
                    wifi_apply(&id);
                    wifi_scan(&n);
                }),
                SysJob::WifiConnect { ssid, psk, open } => spawn_net(move || {
                    wifi_connect(&ssid, &psk, open);
                    wifi_scan(&n);
                }),
                SysJob::Clock => {
                    // 系统时钟已在界面线程设好，这里只做 RTC 回写这一件慢事。
                    let now = system::clock::system_epoch();
                    let at = monotonic_us() / 1000;
                    match system::clock::to_rtc() {
                        Ok(()) => {
                            system::event::report(
                                at,
                                system::event::Kind::Clock,
                                "clock_set",
                                format!("{} · RTC 已回写", system::clock::stamp(now)),
                            );
                        }
                        Err(e) => {
                            system::event::report(
                                at,
                                system::event::Kind::Clock,
                                "clock_rtc_fail",
                                e,
                            );
                        }
                    }
                }
                SysJob::Ntp => spawn_net(move || {
                    let at = monotonic_us() / 1000;
                    let result = system::clock::ntp();
                    // ntpdate 可能已经改了系统时钟（即使后续 RTC 回写失败），
                    // 事件时间偏移要立刻跟新墙钟对齐。
                    system::event::resync(monotonic_us() / 1000, realtime_us() / 1000);
                    match result {
                        Ok(epoch) => {
                            system::event::report(
                                at,
                                system::event::Kind::Clock,
                                "clock_ntp",
                                format!("{} · RTC 已回写", system::clock::stamp(epoch)),
                            );
                        }
                        Err(system::clock::NtpError::RtcFailed { epoch, msg }) => {
                            system::event::report(
                                at,
                                system::event::Kind::Clock,
                                "clock_ntp_rtc_fail",
                                format!("{} · {msg}", system::clock::stamp(epoch)),
                            );
                        }
                        Err(system::clock::NtpError::Failed(e)) => {
                            system::event::report(
                                at,
                                system::event::Kind::Clock,
                                "clock_ntp_fail",
                                e,
                            );
                        }
                    }
                }),
            }
        }
    });
    tx
}

/// 网络与蓝牙命令可能耗时数秒，放到独立低优先级线程，避免堵住音量等快命令。
fn spawn_net(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        background_priority();
        f();
    });
}

fn run_cmd(prog: &str, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new(prog).args(args).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn quiet_cmd(prog: &str, args: &[&str]) {
    let _ = std::process::Command::new(prog)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn wpa(args: &[&str]) -> Option<String> {
    let mut v = vec!["-i", "wlan0"];
    v.extend_from_slice(args);
    run_cmd("/usr/sbin/wpa_cli", &v)
}

fn supplicant_alive() -> bool {
    wpa(&["ping"]).map(|s| s.contains("PONG")).unwrap_or(false)
}

fn set_wifi(on: bool) {
    if on {
        quiet_cmd("/usr/sbin/rfkill", &["unblock", "wifi"]);
        if !supplicant_alive() {
            // 原厂脚本会选对驱动路径（bcm / 组合芯片），并拉起 supplicant 与 udhcpc。
            quiet_cmd("/usr/bin/wifi_on.sh", &[]);
            for _ in 0..40 {
                if supplicant_alive() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        quiet_cmd("/sbin/ifconfig", &["wlan0", "up"]);
        // 配置里可能有被 select_network 连带禁用的旧网络，先全部放开再重连。
        let _ = wpa(&["enable_network", "all"]);
        let _ = wpa(&["reconnect"]);
    } else {
        quiet_cmd("/usr/bin/wifi_off.sh", &[]);
        quiet_cmd("/sbin/ifconfig", &["wlan0", "down"]);
    }
    eprintln!("wifi {}", if on { "up" } else { "down" });
}

fn parse_scan_results(s: &str) -> Vec<WifiAp> {
    let mut out: Vec<WifiAp> = Vec::new();
    for line in s.lines().skip(1) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 5 {
            continue;
        }
        let ssid = f[4].trim();
        if ssid.is_empty() {
            continue;
        }
        let signal = f[2].trim().parse::<i32>().unwrap_or(-99);
        let flags = f[3];
        let secure = flags.contains("WPA")
            || flags.contains("WEP")
            || flags.contains("EAP")
            || flags.contains("IEEE8021X");
        if let Some(ap) = out.iter_mut().find(|a| a.ssid == ssid) {
            if signal > ap.signal {
                ap.signal = signal;
            }
        } else {
            out.push(WifiAp {
                ssid: ssid.to_string(),
                signal,
                secure,
                saved: false,
                saved_id: String::new(),
            });
        }
    }
    out.sort_by(|a, b| b.signal.cmp(&a.signal));
    out
}

fn parse_networks(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in s.lines().skip(1) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() >= 2 && !f[1].trim().is_empty() {
            out.push((f[0].trim().to_string(), f[1].trim().to_string()));
        }
    }
    out
}

fn connected_ssid(status: &str) -> String {
    let done = status.lines().any(|l| l.trim() == "wpa_state=COMPLETED");
    if !done {
        return String::new();
    }
    status
        .lines()
        .find_map(|l| l.trim().strip_prefix("ssid="))
        .unwrap_or("")
        .to_string()
}

fn wifi_scan(net: &Mutex<NetState>) {
    if let Ok(mut n) = net.lock() {
        if n.wifi_scanning {
            return;
        }
        n.wifi_scanning = true;
    }
    let _ = wpa(&["scan"]);
    std::thread::sleep(Duration::from_millis(1800));
    let res = wpa(&["scan_results"]).unwrap_or_default();
    let saved = wpa(&["list_network"])
        .map(|s| parse_networks(&s))
        .unwrap_or_default();
    let status = wpa(&["status"]).unwrap_or_default();
    let aps = parse_scan_results(&res);
    let ssid = connected_ssid(&status);
    if let Ok(mut n) = net.lock() {
        n.wifi_aps = aps;
        n.wifi_saved = saved;
        n.wifi_ssid = ssid;
        n.wifi_scanning = false;
    }
}

/// 选中一条网络并重新要地址（udhcpc 常驻，-b 会在后台等租约）。
fn wifi_apply(id: &str) {
    let _ = wpa(&["enable_network", id]);
    let _ = wpa(&["select_network", id]);
    // select_network 会把其它网络一并禁用，而 save_config 会把这个状态写进配置；
    // 再放开一次，避免换过一次网之后旧网络永久变成 DISABLED。
    let _ = wpa(&["enable_network", "all"]);
    let _ = wpa(&["save_config"]);
    quiet_cmd("/usr/bin/killall", &["udhcpc"]);
    let _ = std::process::Command::new("/sbin/udhcpc")
        .args(["-b", "-i", "wlan0"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn wifi_connect(ssid: &str, psk: &str, open: bool) {
    if !supplicant_alive() {
        set_wifi(true);
        for _ in 0..40 {
            if supplicant_alive() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    // 已保存的同名网络直接选中，避免重复建条目。
    let list = wpa(&["list_network"]).unwrap_or_default();
    if let Some((id, _)) = parse_networks(&list).into_iter().find(|(_, s)| s == ssid) {
        wifi_apply(&id);
        return;
    }
    let id = match wpa(&["add_network"]).map(|s| s.trim().to_string()) {
        Some(v) if !v.is_empty() => v,
        _ => return,
    };
    let quoted = format!("\"{}\"", ssid);
    let _ = wpa(&["set_network", &id, "ssid", &quoted]);
    if open {
        let _ = wpa(&["set_network", &id, "key_mgmt", "NONE"]);
    } else {
        let quoted = format!("\"{}\"", psk);
        let _ = wpa(&["set_network", &id, "psk", &quoted]);
    }
    wifi_apply(&id);
}
