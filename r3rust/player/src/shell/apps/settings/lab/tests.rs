use super::*;
fn fixture(name: S) -> (SettingsApp, Shell) {
    let mut h = Shell::new();
    h.lock = 0;
    h.route = Route::Settings;
    let mut a = SettingsApp::new();
    a.page = Page::Menu(name);
    a.stack.push(a.page);
    a.offsets.push(0);
    a.lab.begin(a.page, &h);
    (a, h)
}
fn tap(a: &mut SettingsApp, h: &mut Shell, x: i32, y: i32) {
    h.tx0 = x;
    h.ty0 = y;
    assert!(a.touch_down(h, x, y, 100));
    a.touch_up(h, x, y, 140)
}
fn drag(a: &mut SettingsApp, h: &mut Shell, x: i32, y: i32, r: i32, b: i32) {
    h.tx0 = x;
    h.ty0 = y;
    a.touch_down(h, x, y, 10);
    a.touch_move(h, r, b, 75);
    a.touch_up(h, r, b, 100)
}
#[test]
fn graphic_tabs_do_not_enable_eq_until_a_gesture() {
    let (mut a, mut h) = fixture("均衡器");
    tap(&mut a, &mut h, 234, 78);
    assert_eq!(a.lab.mode, Param);
    tap(&mut a, &mut h, 337, 77);
    assert_eq!(a.lab.mode, Ten);
    assert!(!h.eq_on);
    tap(&mut a, &mut h, 411, 602);
    assert_eq!(a.lab.half, 1);
    drag(&mut a, &mut h, 70, 449, 378, 412);
    assert!(h.eq_on);
    let p = profile(&h);
    assert_eq!(p.kind, 1);
    assert_eq!(p.graphic[5], 6000);
    assert_eq!(p.graphic[9], 0);
    assert_eq!(p.bands(192000, true, [0; 5], 0).0[5], (1000, 6000, 10141));
    let pref = Preferences::decode(&h.prefs.encode()).unwrap();
    assert_eq!(graphic(|k| pref.get(k))[5], 60);
    tap(&mut a, &mut h, 108, 73);
    tap(&mut a, &mut h, 230, 209);
    assert_eq!(h.eq_gains, eq::PRESETS[1].gains);
    assert_eq!(profile(&h).kind, 0);
    drag(&mut a, &mut h, 420, 427, 411, 357);
    assert_eq!(h.eq_gains[4], 12);
    tap(&mut a, &mut h, 420, 150);
    assert!(!h.eq_on);
}
#[test]
fn peq_monitor_is_reversible_and_never_saved_by_an_unrelated_write() {
    let (mut a, mut h) = fixture("参数均衡");
    let before = h.prefs.encode();
    drag(&mut a, &mut h, 226, 300, 268, 276);
    assert_eq!(a.lab.point, 4);
    assert!(a.lab.dirty());
    assert_eq!(a.lab.draft.bands[4].gain, 60);
    tap(&mut a, &mut h, 206, 659);
    assert!(a.lab.monitor);
    assert_eq!(h.prefs.encode(), before);
    assert!(!h.eq_on);
    let eq::Monitor(p, on, _, _) = eq::active();
    assert!(on);
    assert_eq!(p.kind, 2);
    assert_eq!(p.bands(192000, on, [0; 5], 0).0[4].1, 6000);
    tap(&mut a, &mut h, 380, 80);
    assert_eq!(a.lab.popup, Popup::Leave(Some(Ten)));
    let y = a.lab.panel_top(&h) + 125 + 76;
    tap(&mut a, &mut h, 160, y);
    assert_eq!(a.lab.mode, Ten);
    assert_eq!(a.lab.draft, a.lab.saved);
    assert!(!a.lab.monitor);
    assert_eq!(h.prefs.encode(), before)
}
#[test]
fn peq_persist_thirty_bands_and_voice_without_overwriting_old_data() {
    let (mut a, mut h) = fixture("参数均衡");
    tap(&mut a, &mut h, 100, 482);
    assert_eq!(a.lab.popup, Popup::Bands);
    tap(&mut a, &mut h, 200, 202);
    assert_eq!(a.lab.popup, Popup::Count);
    let y = a.lab.panel_top(&h) + 125 + 5 * 76;
    tap(&mut a, &mut h, 200, y);
    assert_eq!(a.lab.draft.count, 30);
    assert_eq!(a.lab.point, 29);
    tap(&mut a, &mut h, 369, 482);
    let y = a.lab.panel_top(&h) + 125 + 76;
    tap(&mut a, &mut h, 198, y);
    assert_eq!(a.lab.draft.bands[29].side, 1);
    tap(&mut a, &mut h, 230, 565);
    tap(&mut a, &mut h, 392, 562);
    tap(&mut a, &mut h, 350, 658);
    assert_eq!(a.lab.draft.bands[29].gain, 10);
    tap(&mut a, &mut h, 351, 655);
    assert!(!a.lab.dirty());
    assert!(h.eq_on);
    assert_eq!(profile(&h).kind, 2);
    let mut p = Preferences::decode(&h.prefs.encode()).unwrap();
    let read = PeqBank::read(|k| p.get(k));
    assert_eq!(read, a.lab.saved);
    VoiceBank {
        axes: VOICES[1].1,
        depth: 1,
    }
    .save(|k, v| p.set(k, v));
    p.set("tone", 1);
    let eq = eq::Profile::new(|k| p.get(k));
    let (filters, n, _) = eq.bands(192000, true, [0; 5], 0);
    assert_eq!(filters[29].2, 20141);
    assert_eq!(n, 46);
}
#[test]
fn voicing_controls_preset_name_and_bypass() {
    let (mut a, mut h) = fixture("听感调校");
    tap(&mut a, &mut h, 226, 147);
    assert_eq!(a.lab.popup, Popup::Voices);
    let y = a.lab.panel_top(&h) + 201;
    tap(&mut a, &mut h, 173, y);
    assert_eq!(a.lab.voice.axes, VOICES[1].1);
    tap(&mut a, &mut h, 295, 327);
    drag(&mut a, &mut h, 290, 410, 403, 496);
    assert!(a.lab.voice.axes[5] > 90);
    assert_eq!(a.lab.voice.axes[6], 13);
    let before = h.prefs.encode();
    tap(&mut a, &mut h, 84, 668);
    assert!(a.lab.before);
    assert!(eq::active().0.voice.is_none());
    assert_eq!(h.prefs.encode(), before);
    tap(&mut a, &mut h, 263, 666);
    assert!(!a.lab.before);
    assert_eq!(profile(&h).voice, Some(a.lab.voice));
    a.lab.naming = true;
    assert!(a.lab.name_input(&mut h, Some("晚间听感 🎧")));
    let saved = Preferences::decode(&h.prefs.encode()).unwrap();
    assert_eq!(
        personal(&saved, 0),
        Some(("晚间听感 🎧".into(), a.lab.voice))
    );
    a.lab.naming = true;
    a.lab.name_input(&mut h, Some("晚间听感 🎧"));
    assert_eq!(a.lab.popup, Popup::Overwrite(0));
    assert!(a.back(&mut h));
    assert_eq!(a.lab.popup, Popup::None);
    assert!(a.page == Page::Menu("听感调校"));
}
#[test]
fn field_width_and_balance_do_not_raise_output_or_share_hits() {
    let (mut a, mut h) = fixture("声场");
    drag(&mut a, &mut h, 222, 485, 444, 489);
    assert_eq!(h.prefs.get("width"), 200);
    let m = profile(&h).matrix;
    assert!(m[0] + m[1].abs() <= 32768);
    assert!(m[1] < 0);
    tap(&mut a, &mut h, 206, 657);
    assert_eq!(h.prefs.get("width"), 100);
    let (mut a, mut h) = fixture("声道平衡");
    drag(&mut a, &mut h, 250, 251, 426, 250);
    let m = profile(&h).matrix;
    assert!(m[0] < 32768 && m[3] == 32768);
    tap(&mut a, &mut h, 56, 329);
    assert_eq!(h.prefs.get("balance"), 0);
    tap(&mut a, &mut h, 426, 594);
    assert_eq!(profile(&h).matrix, [0, 32768, 32768, 0])
}
