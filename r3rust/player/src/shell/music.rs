//! In-process music API for native apps. The host lends a short-lived view
//! for each callback. Windows keep only the cursors they actually use.
use super::Shell;
pub use super::{Repeat, Track};
pub use crate::media::Snapshot;
use crate::services::{
    artwork::browser::{Covers, GRID_COVER, ROW_THUMB},
    collection::{key, Key},
    library::{
        catalog::{GroupBuild, Groups, GROUP_BUILD_BATCH},
        group::{self, SongViewId, Tab},
        search::Search,
    },
};
pub use crate::services::{
    collection::List,
    details::{Details, PLAIN},
    library::group::Group,
};
use crate::{canvas::Pixel, eq};
use std::cell::Ref;

pub struct Music<'a>(&'a Shell);
pub struct MusicMut<'a>(&'a mut Shell);

impl Shell {
    pub(crate) fn music(&self) -> Music<'_> {
        Music(self)
    }
    pub(crate) fn music_mut(&mut self) -> MusicMut<'_> {
        MusicMut(self)
    }
}

/// Indices can be reused by the next scan. Clients retain this pair instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SongId {
    revision: u64,
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Equalizer {
    pub enabled: bool,
    pub gains: [i8; eq::BANDS],
    pub preamp: usize,
}

impl<'a> Music<'a> {
    pub fn revision(&self) -> u64 {
        self.0.tracks_revision
    }
    pub fn tracks(&self) -> &'a [Track] {
        &self.0.tracks
    }
    pub fn song(&self, index: usize) -> Option<SongId> {
        self.tracks().get(index)?;
        Some(SongId {
            revision: self.revision(),
            index,
        })
    }
    pub fn track(&self, id: SongId) -> Option<&'a Track> {
        if id.revision != self.revision() {
            return None;
        }
        self.tracks().get(id.index)
    }
    pub fn current(&self) -> Option<SongId> {
        self.song(self.playback().track_index()?)
    }
    pub fn playback(&self) -> &'a Snapshot {
        &self.0.playback
    }
    pub fn waveform(&self) -> Option<&'a [u8]> {
        self.0.waveform.as_ref().map(|v| &v[..])
    }
    pub fn queue(&self) -> &'a [usize] {
        &self.0.queue
    }
    pub fn modes(&self) -> (bool, Repeat) {
        (self.0.shuffle, self.0.repeat)
    }
    pub fn equalizer(&self) -> Equalizer {
        Equalizer {
            enabled: self.0.eq_on,
            gains: self.0.eq_gains,
            preamp: self.0.eq_preamp,
        }
    }
    pub fn favorite(&self, id: SongId) -> Option<bool> {
        self.track(id).map(|t| self.0.is_favorite(t))
    }
    pub fn favorites(&self) -> impl Iterator<Item = SongId> + '_ {
        self.tracks().iter().enumerate().filter_map(|(i, t)| {
            self.0.is_favorite(t).then_some(SongId {
                revision: self.revision(),
                index: i,
            })
        })
    }
    pub fn playlist_tracks(&self, index: usize) -> Option<Vec<usize>> {
        let list = self.playlists().get(index)?;
        let positions = self
            .tracks()
            .iter()
            .enumerate()
            .map(|(i, t)| ((t.path.as_str(), t.start_ms), i))
            .collect::<std::collections::HashMap<_, _>>();
        Some(
            list.entries
                .iter()
                .filter_map(|(path, start)| positions.get(&(path.as_str(), *start)).copied())
                .collect(),
        )
    }
    pub fn playlists(&self) -> &'a [List] {
        &self.0.collection.lists
    }
    pub fn album_tracks(&self, key: &str) -> Vec<usize> {
        let mut result = Vec::new();
        self.append_album(key, &mut result);
        result
    }
    pub fn append_album(&self, key: &str, out: &mut Vec<usize>) {
        let start = out.len();
        out.extend(
            self.tracks()
                .iter()
                .enumerate()
                .filter_map(|(i, t)| t.in_album(key).then_some(i)),
        );
        group::album_order(&mut out[start..], self.tracks());
    }
    pub fn artist_tracks(&self, key: &str) -> Vec<usize> {
        self.tracks()
            .iter()
            .enumerate()
            .filter_map(|(i, t)| (group::artist_of(t) == key).then_some(i))
            .collect()
    }
    pub fn request_details(&self, details: &mut Details, lyrics: bool) -> bool {
        details.request(
            self.revision(),
            self.playback().art_key().unwrap_or_default(),
            lyrics,
        )
    }
    /// Borrow the original playback image. Row images are never enlarged.
    pub fn playing_cover(&self) -> Option<&'a [Pixel]> {
        self.0
            .player_cover_pixels(self.playback().art_key()?)
            .map(|px| px.as_slice())
    }
}

impl MusicMut<'_> {
    /// No navigation. The existing Music app applies its own after-play preference.
    pub fn play(&mut self, id: SongId, queue: Vec<usize>) -> bool {
        if id.revision != self.0.tracks_revision
            || (!queue.is_empty()
                && (!queue.contains(&id.index) || queue.iter().any(|&i| i >= self.0.tracks.len())))
        {
            return false;
        }
        self.play_indices(id.index, queue)
    }
    pub(super) fn play_indices(&mut self, index: usize, queue: Vec<usize>) -> bool {
        if index >= self.0.tracks.len() {
            return false;
        }
        self.0.queue = if queue.is_empty() {
            (0..self.0.tracks.len()).collect()
        } else {
            queue
        };
        self.0.play_track(index);
        true
    }
    pub fn enqueue(&mut self, id: SongId, next: bool) -> bool {
        let api = self.0.music();
        if api.track(id).is_none() || api.current().is_none_or(|current| current == id) {
            return false;
        }
        self.0.enqueue(id.index, next);
        true
    }
    pub fn toggle(&mut self) {
        self.0.toggle_play()
    }
    pub fn set_playing(&mut self, on: bool) {
        if self.0.playback.playing != on {
            self.toggle()
        }
    }
    pub fn next(&mut self) {
        self.0.next_track()
    }
    pub fn previous(&mut self) {
        self.0.prev_track()
    }
    pub fn seek(&mut self, seconds: u32) {
        self.0.seek_sec(seconds)
    }
    pub fn shuffle(&mut self, on: bool) {
        if self.0.shuffle != on {
            self.0.toggle_shuffle()
        }
    }
    pub fn cycle_repeat(&mut self) {
        self.0.cycle_repeat()
    }
    pub fn toggle_current_favorite(&mut self) {
        self.0.toggle_like()
    }
    pub fn toggle_favorite(&mut self, id: SongId) -> bool {
        if self.0.music().track(id).is_none() {
            return false;
        }
        self.0.toggle_track_like(id.index);
        true
    }
    pub fn create_playlist(&mut self, name: &str) -> Option<usize> {
        let name = name.trim();
        let lists = &mut self.0.collection.lists;
        if name.is_empty()
            || name.chars().count() > 32
            || name.chars().any(char::is_control)
            || lists.iter().any(|l| l.name == name)
        {
            return None;
        }
        let i = lists.len();
        lists.push(List {
            name: name.into(),
            entries: Vec::new(),
        });
        self.0.save_lists();
        Some(i)
    }
    pub fn append(&mut self, list: usize, ids: &[SongId]) -> bool {
        let Some(keys) = ids
            .iter()
            .map(|&id| self.0.music().track(id).map(key))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        self.append_keys(list, keys)
    }
    pub(super) fn append_keys(&mut self, index: usize, keys: Vec<Key>) -> bool {
        let Some(list) = self.0.collection.lists.get_mut(index) else {
            return false;
        };
        let before = list.entries.len();
        let mut seen: std::collections::HashSet<_> = list.entries.iter().cloned().collect();
        list.entries
            .extend(keys.into_iter().filter(|v| seen.insert(v.clone())));
        if list.entries.len() == before {
            return false;
        }
        self.0.save_lists();
        true
    }
    pub fn set_equalizer(&mut self, settings: Equalizer) -> bool {
        if settings.preamp >= eq::PREAMP_MODES.len()
            || settings.gains.iter().any(|&v| eq::clamp_db(v.into()) != v)
        {
            return false;
        }
        self.0
            .set_eq(settings.enabled, settings.gains, settings.preamp);
        true
    }
    pub fn artwork(&mut self) -> Artwork {
        if self.0.covers.live().is_none() {
            self.0.thumbnails = Default::default();
        }
        Artwork(self.0.covers.open())
    }
}

/// Independent views advance at most one batch per frame. After publication
/// two views hold the very same groups, never two copies of the track list.
#[derive(Default)]
pub struct GroupView {
    source: Option<(u64, Tab)>,
    build: Option<GroupBuild>,
    published: Groups,
}
impl GroupView {
    pub fn albums(&mut self, api: &Music<'_>) -> Option<&[Group]> {
        self.advance(api, Tab::Albums)
    }
    pub fn artists(&mut self, api: &Music<'_>) -> Option<&[Group]> {
        self.advance(api, Tab::Artists)
    }
    fn advance(&mut self, api: &Music<'_>, tab: Tab) -> Option<&[Group]> {
        let source = Some((api.revision(), tab));
        if self.source != source {
            self.source = source;
            self.published = Groups::default();
            self.build = Some(GroupBuild::new(if tab == Tab::Albums { 1 } else { 2 }));
        }
        if let Some(build) = &mut self.build {
            if let Some(existing) = api.0.catalog.cached(tab) {
                self.published = existing;
            } else {
                let done = if tab == Tab::Albums {
                    build.advance(
                        api.tracks(),
                        GROUP_BUILD_BATCH,
                        Some(&mut self.published),
                        None,
                        None,
                    )
                } else {
                    build.advance(
                        api.tracks(),
                        GROUP_BUILD_BATCH,
                        None,
                        Some(&mut self.published),
                        None,
                    )
                };
                if !done {
                    return None;
                }
                api.0.catalog.publish(tab, &mut self.published);
            }
            self.build = None;
        }
        Some(&self.published)
    }
}

/// Latest-query-wins worker. Create only on entry to a search view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchError {
    LibraryChanged,
    WorkerFailed,
}
pub struct SongSearch {
    worker: Search,
    current: Option<SongViewId>,
}
impl Default for SongSearch {
    fn default() -> Self {
        Self::new()
    }
}
impl SongSearch {
    pub fn new() -> Self {
        Self {
            worker: Search::new(),
            current: None,
        }
    }
    pub fn request(&mut self, api: &Music<'_>, query: &str) {
        let generation = self
            .current
            .as_ref()
            .map_or(1, |s| s.generation.wrapping_add(1).max(1));
        let id = SongViewId {
            generation,
            revision: api.revision(),
            query: query.trim().to_lowercase(),
            scope: None,
            sort: api.0.lib_sort,
        };
        self.worker.begin(generation);
        self.worker.submit(api.0, id.clone());
        self.current = Some(id);
    }
    /// None means pending. An error means the caller must issue a new request.
    pub fn poll(&self, api: &Music<'_>) -> Option<Result<Vec<usize>, SearchError>> {
        let id = self.current.as_ref()?;
        if api.revision() != id.revision {
            return Some(Err(SearchError::LibraryChanged));
        }
        match self.worker.take()? {
            Ok(result) if group::song_id_matches(id, &result.id) => Some(Ok(result.songs)),
            Err(generation) if generation == id.generation => Some(Err(SearchError::WorkerFailed)),
            _ => None,
        }
    }
}

pub struct Artwork(Covers);
pub enum CoverSize {
    Row,
    Sleeve,
    Full,
}
pub enum Cover<'a> {
    Playing(&'a [Pixel]),
    Ready(Ref<'a, [Pixel]>),
    Missing,
    Pending,
    Stale,
}

impl Artwork {
    pub fn pending(&self) -> bool {
        self.0.borrow().pending()
    }
    pub fn poll(&mut self) -> bool {
        self.0
            .try_borrow_mut()
            .is_ok_and(|mut c| c.poll_art(|_| {}))
    }
    /// Borrow pixels only for the current draw. The key for an album is
    /// identical to the native rack, including its representative path.
    pub fn get<'a>(&'a mut self, api: &Music<'a>, id: SongId, size: CoverSize) -> Cover<'a> {
        let Some(track) = api.track(id) else {
            return Cover::Stale;
        };
        if !api
            .0
            .covers
            .live()
            .is_some_and(|cache| std::rc::Rc::ptr_eq(&self.0, &cache))
        {
            return Cover::Stale;
        }
        let path = &track.path;
        let owned;
        let (key, side) = match size {
            CoverSize::Row => (path.as_str(), ROW_THUMB),
            CoverSize::Sleeve => {
                owned = format!("{GRID_COVER}\0{}", track.album_id());
                (owned.as_str(), GRID_COVER)
            }
            CoverSize::Full => {
                if let Some(px) = api.0.player_cover_pixels(path) {
                    return Cover::Playing(px);
                }
                if api.playback().art_key() == Some(path.as_str()) && api.0.player_cover_pending {
                    return Cover::Pending;
                }
                owned = format!("336\0{path}");
                (owned.as_str(), 336)
            }
        };
        if !self.0.borrow().art_contains(key) {
            if let Ok(mut cache) = self.0.try_borrow_mut() {
                cache.queue_art(key, path, side, None);
            }
            return Cover::Pending;
        }
        match Ref::filter_map(self.0.borrow(), |cache| {
            cache.art_px(key).map(Vec::as_slice)
        }) {
            Ok(px) => Cover::Ready(px),
            Err(_) => Cover::Missing,
        }
    }
}

#[cfg(test)]
mod tests;
