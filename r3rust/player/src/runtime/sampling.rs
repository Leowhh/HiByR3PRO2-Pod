//! Asynchronous device sampling and UI-visible status changes.

use crate::platform::io::background_priority;
use crate::platform::io::{cmd_out, read_i64, read_trim};
use crate::platform::peripherals;
use crate::runtime::diagnostics::monotonic_us;
use crate::runtime::diagnostics::ui_busy;
use crate::runtime::workers::NetState;
use crate::runtime::BUILD;
use crate::services::library::MOUNT_POINT;
use crate::shell::{Route, Shell, WifiAp};
use crate::{shell, system};
use std::ffi::CString;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn fs_usage(path: &str) -> Option<(u64, u64)> {
    let c = CString::new(path).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let fr = if st.f_frsize > 0 {
        st.f_frsize as u64
    } else {
        st.f_bsize as u64
    };
    let total = st.f_blocks as u64 * fr;
    let free = st.f_bfree as u64 * fr;
    Some((total.saturating_sub(free), total))
}

pub(super) fn wifi_ip() -> Option<String> {
    let out = cmd_out("/sbin/ifconfig", &["wlan0"])?;
    let mut toks = out.split_whitespace();
    while let Some(t) = toks.next() {
        if let Some(rest) = t.strip_prefix("addr:") {
            return Some(rest.trim_end_matches(',').to_string());
        }
        if t == "inet" {
            if let Some(ip) = toks.next() {
                let ip = ip.split('/').next().unwrap_or(ip);
                return Some(ip.to_string());
            }
        }
    }
    None
}

pub(super) fn local_date(zone: i32) -> Option<(String, String)> {
    let utc = shell::timepiece::unix();
    (utc >= 0).then(|| shell::timepiece::labels(zone, utc))
}

fn fmt_uptime(sec: u64) -> String {
    let d = sec / 86400;
    let h = (sec % 86400) / 3600;
    let m = (sec % 3600) / 60;
    if d > 0 {
        format!("{} 天 {} 小时", d, h)
    } else if h > 0 {
        format!("{} 小时 {} 分钟", h, m)
    } else {
        format!("{} 分钟", m.max(1))
    }
}

#[derive(Clone, Default)]
struct BatterySample {
    bus: shell::board::Bus,
    plugged: bool,
    capacity: i32,
    charging: bool,
    usb_dac: bool,
    voltage_mv: i32,
    temp_c: i32,
    /// 这一轮之后充电上限是否在生效。由 `system::charge` 判定，UI 只读结论。
    limited: bool,
    /// Type-C 协商读数。电池页展示用，事件里也带这一行。
    pd_line: String,
    pd_ok: bool,
}

// Only one outstanding sample. The UI never waits for statfs, network commands
// or a lock held by a network operation.
#[derive(Default)]
struct DetailSample {
    card: Option<(u64, u64)>,
    data: Option<(u64, u64)>,
    wifi_up: bool,
    ip: String,
    ssid: String,
    aps: Vec<WifiAp>,
    wifi_scanning: bool,
    uptime: Option<String>,
}

impl DetailSample {
    fn read(net: &Mutex<NetState>, slow: bool) -> Self {
        let op = read_trim("/sys/class/net/wlan0/operstate").unwrap_or_default();
        let wifi_up = matches!(op.as_str(), "up" | "unknown" | "dormant");
        let mut sample = Self {
            card: fs_usage(MOUNT_POINT).filter(|&(_, total)| total > 0),
            data: fs_usage("/usr/data").filter(|&(_, total)| total > 0),
            wifi_up,
            ip: if wifi_up {
                wifi_ip().unwrap_or_default()
            } else {
                String::new()
            },
            ..Self::default()
        };
        if slow {
            sample.uptime = std::fs::read_to_string("/proc/uptime")
                .ok()
                .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
                .map(|sec| fmt_uptime(sec as u64));
        }
        let n = net.lock().unwrap_or_else(|e| e.into_inner());
        sample.aps = n.wifi_aps.clone();
        for ap in &mut sample.aps {
            if let Some((id, _)) = n.wifi_saved.iter().find(|(_, s)| *s == ap.ssid) {
                ap.saved = true;
                ap.saved_id = id.clone();
            }
        }
        sample.wifi_scanning = n.wifi_scanning;
        sample.ssid = n.wifi_ssid.clone();
        drop(n);
        sample.aps.sort_by(|a, b| b.signal.cmp(&a.signal));
        sample
    }

    fn apply(self, d: &mut shell::Device) -> bool {
        let mut changed = false;
        if let Some((used, total)) = self.card {
            changed |= update_sample(&mut d.card_used, used);
            changed |= update_sample(&mut d.card_total, total);
        }
        if let Some((used, total)) = self.data {
            changed |= update_sample(&mut d.data_used, used);
            changed |= update_sample(&mut d.data_total, total);
        }
        if let Some(uptime) = self.uptime {
            changed |= update_sample(&mut d.uptime, uptime);
        }
        if !d.wifi_busy {
            changed |= update_sample(&mut d.wifi_up, self.wifi_up);
            changed |= update_sample(&mut d.wifi_ip, self.ip);
            let ssid = if self.wifi_up {
                self.ssid
            } else {
                String::new()
            };
            changed |= update_sample(&mut d.wifi_ssid, ssid);
        }
        changed |= update_sample(&mut d.wifi_aps, self.aps);
        changed |= update_sample(&mut d.wifi_scanning, self.wifi_scanning);
        changed
    }
}

// Polling a battery reading must not clone every Wi-Fi/BT device and
// string on the UI thread. Always apply all fields even after a change.
fn update_sample<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value {
        return false;
    }
    *slot = value;
    true
}

#[test]
fn detail_sample_reports_only_display_changes_and_preserves_busy_wifi() {
    let mut sh = Shell::new();
    let d = &mut sh.device;
    d.wifi_busy = true;
    d.wifi_ssid = "pending".into();
    let update = || DetailSample {
        card: Some((17, 31)),
        data: Some((41, 62)),
        wifi_scanning: true,
        wifi_up: true,
        ssid: "connected".into(),
        ip: "local".into(),
        ..DetailSample::default()
    };
    assert!(update().apply(d));
    assert_eq!(
        (d.card_used, d.card_total, d.data_used, d.data_total),
        (17, 31, 41, 62)
    );
    assert_eq!(d.wifi_ssid, "pending");
    assert!(d.wifi_scanning);
    assert!(!update().apply(d));
    d.wifi_busy = false;
    assert!(update().apply(d));
    assert_eq!(d.wifi_ssid, "connected");
    assert_eq!(d.wifi_ip, "local");
    assert!(!update().apply(d));
    assert!(DetailSample::default().apply(d));
    assert!(d.wifi_ssid.is_empty() && !d.wifi_scanning);
    assert_eq!(d.card_used, 17);
}

pub(super) struct Poller {
    request: crate::ui_sync::UiSender<bool>,
    results: crate::ui_sync::UiReceiver<DetailSample>,
    sampling: bool,
    t_fast: Instant,
    pub(super) t_clock: Instant,
    t_slow: Instant,
    detailed: bool,
    battery_rx: crate::ui_sync::UiReceiver<BatterySample>,
    /// 连接/配对这类长操作的忙碌提示过期时间。
    pub(super) busy_until: Option<Instant>,
    /// 最近一次 refresh 的分段耗时（us）：收消息、应用电池、应用详情、刷新时钟。
    pub(super) diag: [u64; 4],
}

impl Poller {
    pub(super) fn new(
        sh: &mut Shell,
        net: Arc<Mutex<NetState>>,
        charge_pct: Arc<std::sync::atomic::AtomicI32>,
    ) -> Poller {
        let serial = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("Serial"))
                    .and_then(|l| l.split(':').nth(1))
                    .map(|v| v.trim().to_string())
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into());
        sh.device.serial = serial;
        sh.device.build = BUILD.to_string();
        let now = Instant::now();
        let (battery_tx, battery_rx) = crate::ui_sync::channel(1);
        let (request, work) = crate::ui_sync::channel(1);
        let (publish, results) = crate::ui_sync::channel(1);
        std::thread::spawn(move || {
            background_priority();
            while let Ok(slow) = work.recv() {
                let t = shell::telemetry::start();
                let sample = DetailSample::read(&net, slow);
                shell::telemetry::finish(t, "worker", "poll_detail", 0, 1, 0, true);
                if publish.send(sample).is_err() {
                    break;
                }
            }
        });
        let mut p = Poller {
            request,
            results,
            sampling: false,
            t_fast: now - Duration::from_secs(10),
            t_clock: now - Duration::from_secs(100),
            t_slow: now - Duration::from_secs(100),
            detailed: true,
            battery_rx,
            busy_until: None,
            diag: [0; 4],
        };
        std::thread::spawn(move || {
            background_priority();
            let mut history = shell::board::InputHistory::default();
            let origin = Instant::now();
            // 充电上限：启动时读一次节点基线，之后每 2 秒只按结论写。
            let baseline = system::charge::read();
            let release_ua = system::charge::release_value(baseline);
            let mut limiter = system::power::Limiter::new(system::charge::percent(
                charge_pct.load(std::sync::atomic::Ordering::Relaxed),
            ));
            let mut pct = charge_pct.load(std::sync::atomic::Ordering::Relaxed);
            // 真实停充状态看 step_charging_enabled（0 为已停充）。旧版本曾把
            // charge_control_limit 写成 0，那不是停充；发现遗留 0 时置 None，
            // 让第一轮按实际配置重新写一遍并把电流上限恢复。
            let mut applied = if baseline == Some(0) {
                None
            } else {
                system::charge::limited_now()
            };
            let mut pd_sig: Option<(bool, Option<u16>, Option<u16>, Option<u16>)> = None;
            loop {
                let t = shell::telemetry::start();
                // Sysfs may initiate synchronous I2C transfers. Prefer a quiet
                // window, but continue reporting battery on long drags.
                for _ in 0..12 {
                    if !ui_busy() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(175));
                }
                let plugged = read_i64("/sys/class/power_supply/fusb302-typec-source-power/online")
                    == Some(1);
                let mut bus = peripherals::bus(plugged);
                let dac_active = plugged && bus.dac;
                history.observe(&mut bus, origin.elapsed().as_secs());
                let capacity = read_i64("/sys/class/power_supply/battery/capacity")
                    .map(|v| v.clamp(0, 100) as i32)
                    .unwrap_or(-1);
                let temp_c = read_i64("/sys/class/power_supply/mp2731-charger/temp")
                    .filter(|v| (-50..=150).contains(v))
                    .map(|v| v as i32 * 10)
                    .unwrap_or(i32::MIN);
                let pd = system::pd::read();
                let now_pct = charge_pct.load(std::sync::atomic::Ordering::Relaxed);
                if now_pct != pct {
                    // 改档从“未限流”重新判断，避免沿用上一档的 armed。
                    pct = now_pct;
                    limiter = system::power::Limiter::new(system::charge::percent(pct));
                    applied = None;
                }
                // 每轮读回真实节点，外部或驱动改动后能重新收敛，不只信内存状态。
                if applied.is_some() {
                    if let Some(actual) = system::charge::limited_now() {
                        if applied != Some(actual) {
                            applied = Some(actual);
                        }
                    }
                }
                let mut want = if dac_active {
                    // USB DAC 已枚举：不按充电上限停充，若之前已限充则恢复。
                    limiter.release();
                    (applied != Some(false)).then_some(false)
                } else {
                    system::charge::decide(
                        system::charge::Sample {
                            plugged,
                            capacity,
                            temp_c,
                        },
                        &mut limiter,
                        applied,
                    )
                };
                // 限流档与真实 ENABLE 已一致时 decide 返回 None；但如果
                // charge_control_limit 因旧版遗留或恢复失败留在错误值（尤其 0
                // 会把输入压到 100mA），必须按当前目标补一轮恢复，直到读回
                // 等于基线值。停充状态下同样要修，避免插线时系统被低输入拖垮。
                if want.is_none() {
                    if let Some(limit) = applied {
                        if matches!(system::charge::read(), Some(v) if v != release_ua) {
                            want = Some(limit);
                        }
                    }
                }
                if let Some(limit) = want {
                    let at = monotonic_us() / 1000;
                    match system::charge::set(limit, release_ua) {
                        Ok(()) => {
                            applied = Some(limit);
                            system::event::report(
                                at,
                                system::event::Kind::Power,
                                if limit {
                                    "charge_limit"
                                } else {
                                    "charge_release"
                                },
                                system::charge::line(
                                    system::charge::percent(pct),
                                    system::charge::Sample {
                                        plugged,
                                        capacity,
                                        temp_c,
                                    },
                                    limit,
                                ),
                            );
                        }
                        // 写失败不改 applied，下一轮重试；事件里带读回的实测值。
                        Err(e) => {
                            system::event::report(at, system::event::Kind::Power, "charge_fail", e);
                        }
                    }
                }
                // 供电协商：只在结论变化时记一条。电压在 4.92/4.98 V 之间
                // 每 2 秒跳一次，直接比摘要会把日志刷爆，所以比稳定签名。
                if Some(pd.signature()) != pd_sig {
                    system::event::report(
                        monotonic_us() / 1000,
                        system::event::Kind::Power,
                        "pd_change",
                        pd.summary(),
                    );
                    pd_sig = Some(pd.signature());
                }
                // 联动：只有建立 PD 契约时才按对端声明的电流设输入限流。
                // 没有契约就不动内核已经固定好的 2 A。
                if let Err(e) = pd.apply_input_limit() {
                    system::event::report(
                        monotonic_us() / 1000,
                        system::event::Kind::Power,
                        "pd_limit_fail",
                        e,
                    );
                }
                let sample = BatterySample {
                    plugged,
                    bus,
                    capacity,
                    limited: !dac_active && applied == Some(true),
                    usb_dac: dac_active,
                    pd_line: pd.summary(),
                    pd_ok: pd.pd(),
                    charging: read_trim("/sys/class/power_supply/battery/status")
                        .is_some_and(|s| s == "Charging"),
                    voltage_mv: read_i64("/sys/class/power_supply/battery/voltage_now")
                        .map(|v| (v / 1000) as i32)
                        .unwrap_or(-1),
                    temp_c,
                };
                shell::telemetry::finish(t, "worker", "poll_battery", 0, 1, 0, true);
                // 通道满时跳过本次发布；下一轮 2 秒采样会覆盖。
                if let Err(crate::ui_sync::TrySendError::Disconnected(_)) =
                    battery_tx.try_send(sample)
                {
                    break;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        p.refresh(sh, true);
        p
    }

    /// Returns true when a displayed value changed.
    pub(super) fn refresh(&mut self, sh: &mut Shell, force: bool) -> bool {
        let now = Instant::now();
        let detailed = matches!(
            sh.route,
            Route::Home | Route::Settings | Route::Connect | Route::Storage | Route::About
        );
        if detailed != self.detailed {
            // Do not start network/storage probes during the first frame
            // of every return to Home. Existing samples remain usable.
            self.t_fast = now + Duration::from_millis(160);
            self.t_slow = self.t_fast;
            self.detailed = detailed;
        }
        let t_recv = Instant::now();
        let battery = self.battery_rx.try_recv().ok();
        let result = self.results.try_recv().ok();
        if result.is_some() {
            self.sampling = false;
        }
        let busy_expired = self.busy_until.is_some_and(|t| now >= t);
        let slow_due = force || now >= self.t_slow;
        if detailed
            && !self.sampling
            && (slow_due || now >= self.t_fast)
            && (force
                || !ui_busy()
                || now.saturating_duration_since(self.t_fast) >= Duration::from_secs(3))
        {
            self.sampling = self.request.try_send(slow_due).is_ok();
            self.t_fast = now + Duration::from_secs(2);
            if slow_due {
                self.t_slow = now + Duration::from_secs(5);
            }
        }
        let clock_due = force || now >= self.t_clock;
        let recv_us = t_recv.elapsed().as_micros() as u64;
        if !busy_expired && battery.is_none() && result.is_none() && !clock_due {
            self.diag = [recv_us, 0, 0, 0];
            return false;
        }
        let mut changed = false;
        let t_batt = Instant::now();
        if let Some(sample) = battery {
            changed |= update_sample(&mut sh.device.bus, sample.bus);
            if sample.capacity >= 0 {
                changed |= update_sample(&mut sh.device.battery, sample.capacity);
                let unix = sh.wall();
                if unix > 0 {
                    let hour = (unix as i64
                        + shell::zones::offset(sh.prefs.get("zone4"), unix as i64) as i64)
                        .div_euclid(3600);
                    if sh.prefs.sample(hour, sample.capacity, sample.charging) {
                        sh.save_prefs()
                    }
                }
            }
            let d = &mut sh.device;
            changed |= update_sample(&mut d.voltage_mv, sample.voltage_mv);
            changed |= update_sample(&mut d.temp_c, sample.temp_c);
            changed |= update_sample(&mut d.charging, sample.charging);
            changed |= update_sample(&mut d.plugged, sample.plugged || sample.charging);
            changed |= update_sample(&mut d.charge_limited, sample.limited);
            changed |= update_sample(&mut d.usb_dac, sample.usb_dac);
            changed |= update_sample(&mut d.pd_line, sample.pd_line);
            changed |= update_sample(&mut d.pd_ok, sample.pd_ok);
        }
        let batt_us = t_batt.elapsed().as_micros() as u64;
        let t_res = Instant::now();
        if let Some(sample) = result {
            if detailed {
                changed |= sample.apply(&mut sh.device);
            }
        }
        if let Some(t) = self.busy_until {
            if now >= t {
                changed |= update_sample(&mut sh.device.wifi_busy, false);
                self.busy_until = None;
            }
        }
        let res_us = t_res.elapsed().as_micros() as u64;
        let t_clk = Instant::now();
        if clock_due {
            self.t_clock = now + Duration::from_secs(60 - sh.wall().rem_euclid(60) as u64);
            let time = std::mem::take(&mut sh.device.time);
            let date = std::mem::take(&mut sh.device.date_line);
            sh.refresh_clock();
            changed |= sh.device.time != time || sh.device.date_line != date;
        }
        let clk_us = t_clk.elapsed().as_micros() as u64;
        self.diag = [recv_us, batt_us, res_us, clk_us];
        changed
    }
}
