//! The app contract. The shell is a host that owns navigation, transitions,
//! overlays (player sheet, quick sheet, lock screen) and shared services
//! (theme, playback, device, tracks). Every screen is an `App` that draws
//! itself and handles the touches the host forwards to it.
//!
//! Register a new route in APP_ROUTES and `Shell::build_app`.
//! The app owns its view state and
//! caches; the host owns everything that must stay consistent app-to-app.

use crate::canvas::Pixel;
use crate::canvas::Canvas;
use crate::font::Text;
use crate::shell::{Rect, Route, Shell};

pub trait App {
    /// Stable identity used by the host for the back stack and snapshots.
    fn id(&self) -> Route;

    /// 仅 QA 诊断向下读取聚合计时；业务状态不依赖具体 APP 类型。
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }

    /// Where this page lives on the home screen: the rect it expands from
    /// on launch and shrinks into when dismissed with an edge gesture.
    /// Apps that are not on the home grid use the last grid slot.
    fn origin(&self) -> Rect {
        Rect {
            x: 272,
            y: 528,
            w: 112,
            h: 112,
        }
    }

    /// 桌面 APP 用：`route` 当前摆在哪一格。桌面会因为拖动换位而移动图标，
    /// 转场起点必须跟着当前布局，不能写死。只有桌面实现它。
    fn home_slot(&self, _route: Route) -> Option<Rect> {
        None
    }

    /// A normal mini bar or unobscured player can share a cover transition.
    fn can_morph(&self) -> bool { false }
    fn desktop_gesture(&self) -> bool { false }
    fn on_wallpaper(&self)->bool {false}
    // Reuse resident library artwork. The host handles requests after dismissal.
    fn thumbnail(&mut self,_c:&mut Canvas,_path:&str,_x:i32,_y:i32,_size:i32,_round:bool){}
    fn cached_art(&self,_path:&str)->Option<(&[Pixel],usize)>{None}
    fn thumbnails_pending(&self)->bool{false}
    fn poll_thumbnails(&mut self)->bool{false}
    fn saved_grid(&self)->Option<String>{None}
    fn restore_grid(&mut self, _text:&str)->bool { false }
    /// A shortcut resets the page. Only reuse an existing frame if the app
    /// can verify its contents and refresh any changing pixels in place.
    fn refresh_launch_frame(&self, _host: &mut Shell, _id: u8) -> bool { false }
    fn shortcut(&mut self, _host:&mut Shell, _id:u8, _now:u64) {}

    /// 桌面布局从配置里恢复（小组件在上还是在下、四格的顺序）。
    fn set_home_layout(&mut self, _widget_bottom: bool, _order: [usize; 4]) {}

    /// 预览工具用：直接摆出桌面编辑态。
    fn time_key(&mut self, _host:&mut Shell, _key:u16)->bool {false}
    fn debug_home_edit(&mut self) {}

    /// The page uses the standard header (back chevron at the top-left) and
    /// lets the host handle that tap. Overlays with their own back control
    /// return false.
    fn host_back(&self) -> bool {
        true
    }

    /// Draw the page into `c` (full screen, origin 0,0).
    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, now: u64);

    /// A held progress slider follows input and needs no autonomous frames.
    fn scrubbing(&self) -> bool { false }
    fn bare_player(&self) -> bool { false }
    fn draw_transport_rows(&self, _host:&Shell, _c:&mut Canvas, _font:&mut Text) -> bool { false }

    /// Draw as a sliding layer (the player sheet). `dy` is the vertical
    /// offset in pixels, `alpha` 0..=255. Defaults to a plain full-page draw.
    fn draw_layer(
        &mut self,
        host: &mut Shell,
        c: &mut Canvas,
        font: &mut Text,
        now: u64,
        dy: i32,
        alpha: u32,
    ) {
        let _ = (dy, alpha);
        self.draw(host, c, font, now);
    }

    /// Finger went down. Return true to own the whole gesture: the host then
    /// forwards move/up to the app. Screen-edge swipes are system gestures
    /// and still take the touch over when they show intent.
    fn touch_down(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        let _ = (host, x, y, now);
        false
    }

    /// The gesture started in a screen-edge zone and turned into a vertical
    /// drag: let the app take it over (scrollable lists use this).
    fn drag_begin(&mut self, host: &mut Shell, y0: i32, y: i32, now: u64) -> bool {
        let _ = (host, y0, y, now);
        false
    }

    fn touch_move(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        let _ = (host, x, y, now);
    }

    fn touch_up(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        let _ = (host, x, y, now);
    }

    /// The host took the gesture away (edge swipe, sheet dismiss): drop any
    /// pressed state and stop dragging.
    fn touch_cancel(&mut self) {}

    /// 页内层级用于在进入详情时保留上一页画面。
    fn depth(&self) -> usize { 0 }
    fn draw_parent(&mut self, _h:&mut Shell,_c:&mut Canvas,_f:&mut Text,_now:u64) {}

    /// 回退成功时宿主不再回桌面。

    fn back(&mut self, host: &mut Shell) -> bool {
        let _ = host;
        false
    }

    /// 设置页自行合成两层，其他二级页由宿主平移，完成后再调用 back。
    fn back_begin(&mut self, host: &mut Shell, x0: i32) -> bool {
        let _ = (host, x0);
        false
    }

    /// Per-frame update for app-owned animations (scroll momentum, tweens).
    fn tick(&mut self, host: &mut Shell, now: u64) {
        let _ = (host, now);
    }

    /// A stationary contact can wait for an explicit press-feedback timer.
    fn delayed_press(&self) -> bool { false }
    /// A cached horizontal desktop drag can sample contacts at display cadence.
    fn home_left(&self)->Option<i32>{None}
    /// 桌面缓存是否已建好。没建好时宿主用快照当底图，避免每帧现场重画 40ms。
    fn deck_ready(&self)->bool{false}
    fn deck_stale(&self, _host: &Shell) -> bool { false }
    fn tracking_page(&self, _now: u64) -> bool { false }
    /// True while the app still owes frames.
    fn animating(&self, now: u64) -> bool {
        let _ = now;
        false
    }

    /// Earliest timer-driven change, independent of continuous motion.
    fn wake_after_ms(&self, _now: u64) -> Option<u64> { None }

    /// 是否有后台资源需要主循环定期接收，但尚未产生可见变化。
    fn assets_pending(&self) -> bool {
        false
    }

    /// Accept ready data behind the frozen opening frame. Must not block,
    /// draw, or change the snapshot already in flight.
    fn prepare_launch(&mut self, _host: &Shell, _font: &mut Text) {}

    /// A quiet timeout, with no event or animation waiting for a frame.
    fn discard_transient(&mut self) {}
    fn prepare_idle(&mut self, _host:&Shell, _font: &mut Text) {}

    /// 非阻塞接收后台资源；返回 true 表示需要重绘一次。
    fn poll_assets(&mut self) -> bool {
        false
    }

    /// Status-bar tap. Return true to consume it; returning false makes the
    /// host leave the app and go home.
    fn status_tap(&mut self, host: &mut Shell, now: u64) -> bool {
        let _ = (host, now);
        false
    }

    /// The track list changed (scan finished or card removed).
    fn on_tracks_changed(&mut self, host: &mut Shell) {
        let _ = host;
    }

    /// 系统输入浮层返回结果：`Some(text)` 是确认，`None` 是取消。
    /// 只有通过 `Shell::request_input` 发起输入的那个 APP 会收到。
    fn on_input(&mut self, host: &mut Shell, text: Option<String>) {
        let _ = (host, text);
    }

    /// Theme switched: drop caches derived from the palette.
    fn on_theme_changed(&mut self) {}
    /// Shared thumbnails can be requested independently of the current route.
    fn set_art_paper(&mut self, _paper: i32) {}

    /// Debug hook used by the host preview tool to force a scroll offset.
    fn debug_scroll(&mut self, v: i32) {
        let _ = v;
    }

    /// Preview hook：强制切到某个内部标签页（音乐库的分类）。
    fn debug_tab(&mut self, v: i32) {
        let _ = v;
    }

    /// Preview hook：强制打开某个二级页（设置的子页）。
    fn debug_page(&mut self, v: i32) {
        let _ = v;
    }

    /// Preview hook：直接进入搜索历史视图。
    fn debug_history(&mut self, hist: Vec<String>) {
        let _ = hist;
    }

    /// QA 资源账目：返回 APP 自有的可估算像素/缓存字节，不触发绘制或加载。
    fn debug_mem_bytes(&self) -> usize {
        0
    }
}
