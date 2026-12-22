//! Deterministic scene setup for the offline renderer.

use super::*;

impl Shell {
    /// 强制显示某个屏幕（预览/调试用，无动画）。
    pub fn preview_route(&mut self, route: Route) {
        self.detail=None;
        self.route = route;
        // A direct preview skips the usual first draw but is still an open
        // application, including when used as another page's return target.
        self.with_app(route, |_, _| ());
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        self.modal_p = if route == Route::NowPlaying { 1024 } else { 0 };
        self.modal_anim = None;
        self.sheet_p = 0;
        self.sheet_anim = None;
        self.surface = None;
        self.home_retry = None;
        self.home_snap = None;
        self.home_dim_snap = None;
        self.drag = Drag::None;
    }

    pub fn preview_page(&mut self, page: i32) {
        self.home_page = page;
        self.page_off = -page * W;
    }

    pub fn preview_settings_scroll(&mut self, v: i32) {
        self.with_app(Route::Settings, |app, _host| app.debug_scroll(v));
    }

    /// 预览工具用：直接进设置的某个二级页（0 根页 / 1 Wi-Fi / 2 蓝牙 /
    /// 3 显示 / 4 声音 / 5 电量 / 6 存储 / 7 关于）。
    pub fn preview_settings_page(&mut self, v: i32) {
        self.with_app(Route::Settings, |app, _host| app.debug_page(v));
    }

    /// 预览工具用：切到音乐库的某个分类（0 歌曲 / 1 专辑 / 2 歌手 / 3 文件夹）。
    pub fn preview_library_tab(&mut self, v: i32) {
        self.with_app(Route::Library, |app, _host| app.debug_tab(v));
    }

    /// 预览工具用：给音乐库塞一个搜索关键字。
    pub fn preview_library_query(&mut self, q: &str) {
        let q = q.to_string();
        self.with_app(Route::Library, move |app, host| {
            app.on_input(host, Some(q))
        });
    }

    /// 预览工具用：直接进入音乐库的搜索历史视图。
    pub fn preview_library_history(&mut self, hist: Vec<String>) {
        self.search_hist = hist.clone();
        self.with_app(Route::Library, move |app, _host| {
            app.debug_history(hist)
        });
    }

    /// 预览工具用：直接拉起系统输入浮层，可选预敲一串按键。
    pub fn preview_input(&mut self, req: InputRequest, typed: &str) {
        let now = self.now;
        self.input.open(self.route, req, now);
        self.input.debug_type(typed);
    }

    /// 预览工具用：直接摆出“正在播放第 i 首”的快照（不经过播放服务）。
    pub fn preview_playback(&mut self, i: usize, pos: u32, total: u32, rate: u32) {
        if let Some(tr) = self.tracks.get(i) {
            self.playback.media = Some(Arc::new(MediaMeta {
                id: MediaId::Track(i),
                title: tr.title.clone(),
                artist: tr.artist.to_string(),
                art_key: tr.path.clone(),
                ext: tr.ext.to_string(),
                kind: MediaKind::Local,
            }));
        }
        self.playback.playing = true;
        self.playback.pos = pos;
        self.playback.total = total;
        self.playback.rate = rate;
    }

    pub fn preview_sheet(&mut self, p: i32) {
        self.sheet_anim=None;
        self.sheet_bottom=false;
        self.sheet_p = p;
    }

    pub fn preview_modal(&mut self, p: i32) {
        self.preview_route(Route::Library);
        self.modal_from = Route::Library;
        self.shared_track = None;
        self.modal_p = p;
        self.route = if p >= 1024 {
            Route::NowPlaying
        } else {
            Route::Library
        };
    }

    pub fn preview_launch(&mut self, route: Route, p: i32) {
        self.route = Route::Home;
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        self.snap_route = None;
        self.home_retry = None;
        self.home_snap = None;
        self.home_dim_snap = None;
        self.surface = Some(Surface {
            route,
            rect: self.app_origin(route),
            p,
            anim: None,
        });
    }

    pub fn preview_close(&mut self, p: i32) {
        let route = self.route;
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        self.snap_route = None;
        self.home_retry = None;
        self.home_snap = None;
        self.home_dim_snap = None;
        self.surface = Some(Surface {
            route,
            rect: self.app_origin(route),
            p,
            anim: None,
        });
        self.route = Route::Home;
    }
}
