// All radio work is serialized outside the render and audio threads.
// A BlueZ ACL connection alone is not a playback route.
use crate::{media::Wireless, platform::board::BtDevice};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};
use std::thread;
const CTL: &str = "/usr/bin/bluetoothctl";
const CLI: &str = "/usr/bin/bluealsa-cli";
use crate::services::storage::{self, BLUETOOTH as LAST};

pub enum Job {
    Power(bool),
    Find,
    Connect(String),
    Disconnect(String),
    Forget(String),
    Auto(bool),
    Level(String, i32),
}
#[derive(Clone, Default)]
pub struct Status {
    pub on: bool,
    pub busy: bool,
    pub scanning: bool,
    pub devices: Vec<BtDevice>,
    pub output: Option<Wireless>,
    pub level: Option<i32>,
    pub message: String,
    pub forgotten: Option<String>,
}
fn valid(s: &str) -> bool {
    s.len() == 17
        && s.bytes().enumerate().all(|(i, c)| {
            if i % 3 == 2 {
                c == b':'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}
fn run(bin: &str, args: &[&str], timeout: u64) -> Option<String> {
    use std::io::Read;
    use std::os::unix::io::AsRawFd;
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take().unwrap();
    let fd = pipe.as_raw_fd();
    let end = Instant::now() + Duration::from_secs(timeout);
    let mut bytes = Vec::new();
    if unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) } >= 0 {
        while Instant::now() < end && bytes.len() < 262144 {
            let mut buf = [0; 4096];
            match pipe.read(&mut buf) {
                Ok(0) => match child.try_wait() {
                    Ok(Some(s)) => {
                        return s
                            .success()
                            .then(|| String::from_utf8_lossy(&bytes).into_owned())
                    }
                    _ => thread::sleep(Duration::from_millis(15)),
                },
                Ok(n) => bytes.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    let mut p = libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    unsafe {
                        libc::poll(&mut p, 1, 100);
                    }
                }
                _ => break,
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}
fn powered() -> bool {
    run("/usr/bin/bt-adapter", &["-i"], 3)
        .is_some_and(|s| s.lines().any(|l| l.trim().starts_with("Powered: 1")))
}
fn peers(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let (mac, name) = l.trim().strip_prefix("Device ")?.split_once(' ')?;
            if !valid(mac) {
                return None;
            }
            let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
            Some((mac.to_uppercase(), name))
        })
        .take(96)
        .collect()
}
fn device_list(scan: bool) -> Vec<BtDevice> {
    let mut list: Vec<_> = peers(&run(CTL, &["paired-devices"], 3).unwrap_or_default())
        .into_iter()
        .map(|(mac, name)| BtDevice {
            mac,
            name,
            paired: true,
            connected: false,
        })
        .collect();
    if scan {
        let all = run(CTL, &["devices"], 3).unwrap_or_default();
        let props = run(
            "/usr/bin/gdbus",
            &[
                "call",
                "--system",
                "--dest",
                "org.bluez",
                "--object-path",
                "/",
                "--method",
                "org.freedesktop.DBus.ObjectManager.GetManagedObjects",
            ],
            3,
        )
        .unwrap_or_default();
        for (mac, name) in peers(&all) {
            if list.iter().any(|d| d.mac == mac) {
                continue;
            }
            let key = format!("'/org/bluez/hci0/dev_{}':", mac.replace(':', "_"));
            let spec = props
                .split_once(&key)
                .map(|(_, s)| s.split("'/org/bluez/").next().unwrap_or(""))
                .unwrap_or("");
            if spec.contains("0000110b-")
                || spec.contains("audio-")
                || spec.contains("headset")
                || spec.contains("headphones")
                || props.is_empty()
            {
                list.push(BtDevice {
                    mac,
                    name,
                    paired: false,
                    connected: false,
                });
            }
        }
    }
    list
}
fn field<'a>(s: &'a str, k: &str) -> Option<&'a str> {
    s.lines()
        .find_map(|l| l.trim().strip_prefix(k).map(str::trim))
}
fn parse_endpoint(path: &str, s: &str) -> Option<Wireless> {
    let mac = path
        .strip_prefix("/org/bluealsa/hci0/dev_")?
        .strip_suffix("/a2dpsrc/sink")?
        .replace('_', ":");
    if !valid(&mac)
        || field(s, "Transport:")? != "A2DP-source"
        || field(s, "Mode:")? != "sink"
        || field(s, "Channels:")? != "2"
    {
        return None;
    }
    let bits = match field(s, "Format:")? {
        "S16_LE" => 16,
        "S32_LE" => 32,
        _ => return None,
    };
    let rate = field(s, "Sampling:")?
        .split_whitespace()
        .next()?
        .parse::<u32>()
        .ok()?;
    if !(16000..=192000).contains(&rate) {
        return None;
    }
    Some(Wireless {
        mac,
        path: path.into(),
        codec: field(s, "Selected codec:")?.to_owned(),
        rate,
        bits,
    })
}
fn path_for(mac: &str) -> String {
    format!(
        "/org/bluealsa/hci0/dev_{}/a2dpsrc/sink",
        mac.replace(':', "_")
    )
}
// Only expose the native transport control. Do not apply a second
// software gain or overwrite an asymmetric hardware balance.
fn native_level(info: &str) -> Option<i32> {
    if field(info, "SoftVolume:")? != "false" {
        return None;
    }
    let (l, r) = field(info, "Volume:")?.strip_prefix("L: ")?.split_once(" R: ")?;
    let n: i32 = l.parse().ok()?;
    (l == r && (0..=127).contains(&n)).then_some(n)
}
fn read_level(path: &str) -> Option<i32> {
    native_level(&run(CLI, &["info", path], 2)?)
}
fn endpoint(mac: &str) -> Option<Wireless> {
    let path = path_for(mac);
    parse_endpoint(&path, &run(CLI, &["info", &path], 3)?)
}
struct Worker {
    state: Status,
    tx: crate::ui_sync::UiSender<Status>,
    scan: Option<(Child, Instant)>,
    last: String,
    auto: bool,
    retry: Option<Instant>,
    attempt: u8,
}
impl Worker {
    fn adjust_level(&mut self, mac: &str, delta: i32) {
        let Some(e) = self.state.output.as_ref().filter(|e| e.mac == mac) else { return };
        let Some(old) = read_level(&e.path) else {
            self.state.level = None;
            self.publish("暂时无法读取耳机音量");
            return;
        };
        let target = (old + delta.clamp(-4, 4)).clamp(0, 127);
        if old != target {
            let _ = run(CLI, &["volume", &e.path, &target.to_string()], 2);
        }
        self.state.level = read_level(&e.path);
        self.publish(if self.state.level == Some(target) { "" } else { "耳机音量未确认" });
    }
    fn publish(&mut self, msg: &str) {
        if self.state.output.is_none() { self.state.level = None; }
        for d in &mut self.state.devices {
            d.connected = self.state.output.as_ref().is_some_and(|e| e.mac == d.mac);
        }
        self.state
            .devices
            .sort_by_key(|d| (!d.connected, !d.paired));
        self.state.scanning = self.scan.is_some();
        self.state.message = msg.into();
        let _ = self.tx.send(self.state.clone());
        self.state.forgotten = None;
    }
    fn save(&self) {
        let text = format!("{}\n{}\n", self.state.on as u8, self.last);
        if let Err(e) = storage::save(LAST, &text) {
            eprintln!("bluetooth state write failed: {e}");
        }
    }
    fn cancel(&mut self) {
        if let Some((mut c, _)) = self.scan.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn find(&mut self) {
        if !self.state.on || self.scan.is_some() {
            return;
        }
        self.scan = Command::new(CTL)
            .args(["--timeout", "7", "scan", "on"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
            .map(|p| (p, Instant::now()));
        self.publish(if self.scan.is_some() {
            ""
        } else {
            "无法启动搜索"
        });
    }
    fn connect(&mut self, mac: &str, manual: bool) -> bool {
        if !valid(mac) || !self.state.on {
            return false;
        }
        self.cancel();
        self.state.busy = true;
        self.publish("");
        if let Some(old) = &self.state.output {
            if old.mac != mac {
                let _ = run(CTL, &["disconnect", &old.mac], 6);
                if endpoint(&old.mac).is_some() {
                    self.state.busy = false;
                    self.publish("请先断开当前耳机");
                    return false;
                }
                self.state.output = None;
                self.publish("");
            }
        }
        let paired = |mac: &str| {
            peers(&run(CTL, &["paired-devices"], 3).unwrap_or_default())
                .iter()
                .any(|(m, _)| m == mac)
        };
        if !paired(mac) {
            if manual {
                let _ = run(CTL, &["pair", mac], 20);
            }
            if !paired(mac) {
                self.state.busy = false;
                self.publish(if manual {
                    "配对失败，请让耳机进入配对模式"
                } else {
                    ""
                });
                return false;
            }
            let _ = run(CTL, &["trust", mac], 3);
        }
        let mut output = endpoint(mac);
        if output.is_none() {
            let _ = run(CTL, &["connect", mac], 13);
            for _ in 0..8 {
                output = endpoint(mac);
                if output.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(220));
            }
        }
        self.state.devices = device_list(false);
        self.state.busy = false;
        if let Some(e) = output {
            self.last = mac.to_owned();
            self.state.level = read_level(&e.path);
            self.state.output = Some(e);
            self.attempt = 0;
            self.retry = None;
            self.save();
            self.publish("已连接蓝牙耳机");
            true
        } else {
            self.publish(if manual {
                "未建立音频连接，请检查耳机"
            } else {
                ""
            });
            false
        }
    }
    fn schedule(&mut self) {
        if self.auto && self.state.on && valid(&self.last) && self.attempt < 3 {
            self.retry =
                Some(Instant::now() + Duration::from_secs([3, 12, 35][self.attempt as usize]));
            self.attempt += 1;
        }
    }
    fn power(&mut self, on: bool) {
        self.cancel();
        self.retry = None;
        self.attempt = 0;
        self.state.busy = true;
        self.publish("");
        let _ = run(
            "/usr/bin/bt-adapter",
            &["--set", "Powered", if on { "1" } else { "0" }],
            5,
        );
        self.state.on = powered();
        self.state.busy = false;
        if !self.state.on {
            self.state.output = None;
            self.state.devices.clear();
        } else {
            self.state.devices = device_list(false);
        }
        self.save();
        if self.state.on != on {
            self.publish("蓝牙开关操作失败");
            return;
        }
        self.publish("");
        if on {
            if self.auto && valid(&self.last) {
                if !self.connect(&self.last.clone(), false) {
                    self.schedule();
                }
            } else {
                self.find();
            }
        }
    }
    fn detach(&mut self, mac: &str, forget: bool) {
        if !valid(mac) {
            return;
        }
        self.cancel();
        self.retry = None;
        self.state.busy = true;
        self.publish("");
        let _ = run(CTL, &[if forget { "remove" } else { "disconnect" }, mac], 7);
        self.state.devices = device_list(false);
        self.state.busy = false;
        if (forget && self.state.devices.iter().any(|d| d.mac == mac)) || endpoint(mac).is_some() {
            self.publish("操作失败，请重试");
            return;
        }
        if self.state.output.as_ref().is_some_and(|e| e.mac == mac) {
            self.state.output = None;
        }
        if self.last == mac {
            self.last.clear();
            self.save();
        }
        if forget {
            self.state.forgotten = Some(mac.to_owned());
        }
        self.publish(if forget {
            "已忘记设备"
        } else {
            "蓝牙耳机已断开"
        });
    }
    fn poll(&mut self) {
        if let Some((c, time)) = &mut self.scan {
            if c.try_wait().ok().flatten().is_some() || time.elapsed() > Duration::from_secs(9) {
                self.cancel();
                self.state.devices = device_list(true);
                self.publish("");
            }
        }
        if !self.state.on {
            return;
        }
        if let Some(e) = &self.state.output {
            let probe = |attempt: bool| -> Option<String> {
                if attempt {
                    std::thread::sleep(Duration::from_millis(250));
                }
                run(CLI, &["info", &e.path], 3)
                    .filter(|text| parse_endpoint(&e.path, text).is_some())
            };
            // bluealsa-cli 在单核高负载/大文件建索引时可能一次查询超过 3s 或
            // 偶发非零退出；一次失败不能判定耳机真的断开，短暂重试一次。
            if let Some(text) = probe(false).or_else(|| probe(true)) {
                let level = native_level(&text);
                if self.state.level != level {
                    self.state.level = level;
                    self.publish("");
                }
            } else {
                self.state.output = None;
                self.publish("蓝牙耳机已断开");
                self.schedule();
            }
        } else if self.retry.is_some_and(|t| t <= Instant::now()) {
            self.retry = None;
            if !self.connect(&self.last.clone(), false) {
                self.schedule();
            }
        }
    }
}
pub fn start(auto: bool) -> (Sender<Job>, crate::ui_sync::UiReceiver<Status>) {
    let (tx, rx) = mpsc::channel();
    let (out, events) = crate::ui_sync::channel(32);
    thread::spawn(move || {
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 8);
        }
        let cfg = storage::read(LAST).unwrap_or_default();
        let mut w = Worker {
            state: Status::default(),
            tx: out,
            scan: None,
            last: cfg.lines().nth(1).filter(|s| valid(s)).unwrap_or("").into(),
            auto,
            retry: None,
            attempt: 0,
        };
        // bt_init powers the controller OFF just before signalling ready.
        // Seeing the adapter earlier does not mean it is safe to restore it.
        if std::path::Path::new("/usr/bin/bt_init").exists() {
            for _ in 0..100 {
                if std::path::Path::new("/tmp/bt_init_ok").exists() {
                    break;
                }
                thread::sleep(Duration::from_millis(250));
            }
        }
        if cfg.lines().next() == Some("1") {
            w.power(true);
        } else {
            w.state.on = powered();
            if w.state.on {
                w.state.devices = device_list(false);
            }
            w.publish("");
        }
        loop {
            let timeout = if w.scan.is_some() {
                400
            } else if w.state.output.is_some() {
                2400
            } else if w.retry.is_some() {
                1000
            } else {
                60000
            };
            match rx.recv_timeout(Duration::from_millis(timeout)) {
                Ok(Job::Power(on)) => w.power(on),
                Ok(Job::Level(mac, delta)) => w.adjust_level(&mac, delta),
                Ok(Job::Find) => w.find(),
                Ok(Job::Connect(mac)) => {
                    w.retry = None;
                    w.connect(&mac, true);
                }
                Ok(Job::Disconnect(mac)) => w.detach(&mac, false),
                Ok(Job::Forget(mac)) => w.detach(&mac, true),
                Ok(Job::Auto(v)) => {
                    w.auto = v;
                    if !v {
                        w.retry = None;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => w.poll(),
                Err(_) => {
                    w.cancel();
                    break;
                }
            }
        }
    });
    (tx, events)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_accept_audio_sink() {
        let s="Transport: A2DP-source\nMode: sink\nRunning: false\nChannels: 2\nFormat: S16_LE\nSampling: 48000 Hz\nSelected codec: AAC";
        let p = path_for("01:23:45:67:89:AB");
        let e = parse_endpoint(&p, s).unwrap();
        assert_eq!((e.rate, e.bits), (48000, 16));
        for bad in [
            "Channels: 2",
            "Transport: A2DP-source",
            "Mode: sink",
            "Sampling: 48000 Hz",
            "Format: S16_LE",
        ] {
            assert!(parse_endpoint(&p, &s.replace(bad, "")).is_none());
        }
        assert!(parse_endpoint(&p.replace("sink", "source"), s).is_none());
    }
    #[test]
    fn hardware_volume_is_distinct_from_software_volume() {
        for (soft,l,r,expected) in [("false",64,64,Some(64)),("false",127,127,Some(127)),
            ("false",0,0,Some(0)),("true",64,64,None),("false",60,70,None),("false",128,128,None)] {
            assert_eq!(native_level(&format!("SoftVolume: {soft}\nVolume: L: {l} R: {r}")),expected);
        }
    }
    #[test]
    fn bluez_554() {
        assert_eq!(
            peers("Device 11:22:33:44:55:66 Test Phones\nDevice bogus Bt").len(),
            1
        );
        assert!(!valid("11:22:33:44:55:6Z"));
    }
}
