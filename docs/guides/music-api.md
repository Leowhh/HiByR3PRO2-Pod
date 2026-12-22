# 原生应用接入音乐系统 API

r147 P6 的入口在 [shell/music.rs](../../r3rust/player/src/shell/music.rs)，由 [lib.rs](../../r3rust/player/src/lib.rs) 导出为 `r3player::music`。这是播放器进程内的 Rust API。内置应用在回调里从宿主 `h` 短暂借用 `h.music()` 查询，或用 `h.music_mut()` 发出操作。窗口管理器保持私有。接入时无需启动音乐页或播放页，也无需创建第二个音频引擎。

iPod 风格应用可以保留自己的菜单栈和滚轮选区，独立唱片架可以保留自己的翻片进度。以下代码使用原生应用回调里的 `h: &mut Shell`。新应用还需按[代码导览](code-map.md)注册路由和窗口工厂。

## 从专辑开始播放

在页面状态里保存一个 `crate::music::GroupView::default()`。每次刷新调用一次 `view.albums(&h.music())`。首次构建每次最多处理 192 首，返回 `None` 时安排下一帧继续，返回 `Some(&[])` 表示确实没有专辑。歌手页使用另一个视图的 `artists`。两个窗口可以借用同一份已完成的分组，选中位置各自保存。

用户点按专辑时，用当次分组的 `Group.key` 取得队列。专辑内按碟号、曲序和标题排序。

```rust
let api = h.music();
let queue = api.album_tracks(&album.key);
if let Some(id) = queue.first().and_then(|&i| api.song(i)) {
    let accepted = h.music_mut().play(id, queue);
    // accepted 表示选曲请求有效，实际播放状态和输出错误要看下一次快照。
}
```

`play` 不跳转页面，空队列表示全库。非空队列必须包含选中项且所有下标有效。保留 `SongId` 供跨帧操作，直接使用 `api.track(id)` 检查有效性。扫描或换卡后 `revision()` 改变，需刷新所有行号、队列下标和选区。应用不要跨版本、跨进程保存这些下标。系统歌单用文件路径与分轨起点区分同一文件里的多首 CUE 曲目。

## 查询与控制

| 用途 | 接口和约定 |
| --- | --- |
| 曲库与搜索 | `tracks()` 借用列表，`artist_tracks` 和 `album_tracks` 生成当前版本的下标。进入搜索页时创建 `SongSearch::new()`，输入变化时调用 `request(&api, query)`，轮询 `poll(&api)`。仅最新请求可以发布。收到结果后停止轮询，换库要重新请求。离开时释放搜索对象。 |
| 播放与队列 | `playback()` 返回快照，`pos` 和 `total` 的单位是采样帧，可直接用 `progress_1024()` 画进度。读取 `current()`、`queue()`、`modes()`，操作用 `toggle`、`set_playing`、`next`、`previous`、`enqueue`、`shuffle`、`cycle_repeat`。调用 `seek(seconds)` 传分轨内的秒数，系统换算整轨时间。 |
| 歌词、标签、波形 | 页面保留 `Details::default()`，换曲或换库先调用 `api.request_details(&mut details, true)`，只需标签时传 `false`。在 `pending()` 期间用 `poll()` 接收，再读 `lines()`、`size()`、`tags()`。歌词时间为源文件毫秒，`PLAIN` 代表无时间戳。CUE 对齐需考虑 `start_ms`。`api.waveform()` 借用当前波形，尚未就绪时为空。 |
| 喜爱与歌单 | 用 `favorite`、`favorites`、`playlists`、`playlist_tracks` 读取。用 `toggle_favorite`、`create_playlist`、`append` 修改，追加自动去重。歌单下标按当前列表取，歌曲 ID 失效时整批拒绝。 |
| 均衡器 | `equalizer()` 取系统当前参数。用 `set_equalizer` 一次提交开关、增益和前级编号，越界返回 `false`。 |

## 共用封面，按需释放

打开浏览页面时调用一次 `let mut art = h.music_mut().artwork();`，把句柄放在窗口状态中。每次绘制按可见范围请求，读取专辑图时选用该组 `sample` 路径对应的歌曲。歌曲行用 `Row`（64），唱片架用 `Sleeve`（208），大图用 `Full`（336）。播放中的大图可直接借用 `playing_cover()`。

```rust
use crate::music::{Cover, CoverSize};

match art.get(&h.music(), id, CoverSize::Sleeve) {
    Cover::Ready(pixels) => draw_sleeve(&pixels),
    Cover::Playing(pixels) => draw_sleeve(pixels),
    Cover::Pending => draw_placeholder(),
    Cover::Missing => draw_default_cover(),
    Cover::Stale => refresh_selection(),
}
```

这里的绘制和刷新函数由应用实现。像素只在本次绘制中借用。把 `art.pending()` 接入窗口的资源等待判定，`art.poll()` 有变化时重绘，仍为 `Pending` 的可见项再请求。不要在回调内自旋等图，也不要把未完成请求当作缺图写入缓存。

[浏览封面服务](../../r3rust/player/src/services/artwork/browser.rs) 统一调度解码和 TF 卡缓存读取，最多 6 个在途请求，已解码的正缓存最多 32 张、合计 2.5 MiB。这个预算仅覆盖浏览缓存里的像素。当前播放与邻曲大图由[播放封面服务](../../r3rust/player/src/services/artwork/current_cover.rs)管理。最后一个浏览窗口释放句柄后，共用浏览缓存和解码线程可以回收。桌面和锁屏仍有小型缩图缓存。

窗口退出时释放分组视图、搜索、详情、封面句柄和绘制缓存。仅关闭「正在播放」卡片会触发原有停播逻辑。关闭「音乐」不会清空队列，桌面和锁屏都能继续控制播放。跨窗口约束见[接入测试](../../r3rust/player/src/shell/music/tests.rs)。
