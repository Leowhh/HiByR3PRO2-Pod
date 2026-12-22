//! Incremental grouping. Weak slots only reference complete results in live views.
use super::group::{add_group_indexed, album_of, artist_of, dir_of, Group, GroupIndex, Tab};
use crate::shell::Track;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

pub(crate) const GROUP_BUILD_BATCH: usize = 192;
pub(crate) type Groups = Rc<Vec<Group>>;

#[derive(Default)]
pub(crate) struct Catalog {
    slots: RefCell<[Weak<Vec<Group>>; 3]>,
    pub(crate) index: std::sync::Arc<super::database::Index>,
}

impl Catalog {
    fn slot(tab: Tab) -> usize {
        match tab {
            Tab::Albums => 0,
            Tab::Artists => 1,
            Tab::Folders => 2,
            Tab::Songs => unreachable!("songs use the track slice"),
        }
    }
    pub(crate) fn cached(&self, tab: Tab) -> Option<Groups> {
        self.slots.borrow()[Self::slot(tab)].upgrade()
    }
    pub(crate) fn publish(&self, tab: Tab, groups: &mut Groups) {
        let mut slots = self.slots.borrow_mut();
        let slot = &mut slots[Self::slot(tab)];
        if let Some(existing) = slot.upgrade() {
            *groups = existing;
        } else {
            *slot = Rc::downgrade(groups);
        }
    }
}

fn folder_name(path: &str) -> String {
    let s = std::path::Path::new(path)
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("");
    s.replace(".-.", " · ").replace('_', " ")
}

pub(crate) struct GroupBuild {
    pub(crate) mask: u8,
    pub(crate) next_track: usize,
    album_index: GroupIndex,
    artist_index: GroupIndex,
    folder_index: GroupIndex,
}

impl GroupBuild {
    pub(crate) fn new(mask: u8) -> Self {
        Self {
            mask,
            next_track: 0,
            album_index: GroupIndex::default(),
            artist_index: GroupIndex::default(),
            folder_index: GroupIndex::default(),
        }
    }
}

impl GroupBuild {
    pub(crate) fn advance(
        &mut self,
        tracks: &[Track],
        limit: usize,
        albums: Option<&mut Groups>,
        artists: Option<&mut Groups>,
        folders: Option<&mut Groups>,
    ) -> bool {
        let build = self;
        let mut albums = albums.and_then(Rc::get_mut);
        let mut artists = artists.and_then(Rc::get_mut);
        let mut folders = folders.and_then(Rc::get_mut);
        const ALBUM: u8 = 1;
        const ARTIST: u8 = 2;
        const FOLDER: u8 = 4;
        let mask = build.mask;
        let end = (build.next_track.saturating_add(limit)).min(tracks.len());
        for tr in &tracks[build.next_track..end] {
            let dir = if mask & FOLDER != 0 {
                dir_of(&tr.path)
            } else {
                String::new()
            };
            let album = if mask & (ALBUM | ARTIST) != 0 {
                album_of(tr)
            } else {
                String::new()
            };
            let artist = if mask & (ALBUM | ARTIST) != 0 {
                artist_of(tr)
            } else {
                ""
            };
            if mask & ALBUM != 0 {
                let albums = albums.as_deref_mut().expect("private group build");
                let id = add_group_indexed(
                    albums,
                    &mut build.album_index,
                    &tr.album_id(),
                    &album,
                    tr.owner(),
                    &tr.path,
                );
                let album = &mut albums[id];
                album.seconds = album.seconds.saturating_add(tr.seconds);
            }
            if mask & ARTIST != 0 {
                let artists = artists.as_deref_mut().expect("private group build");
                add_group_indexed(
                    artists,
                    &mut build.artist_index,
                    artist,
                    artist,
                    &album,
                    &tr.path,
                );
            }
            if mask & FOLDER != 0 {
                let folders = folders.as_deref_mut().expect("private group build");
                let folder = {
                    let n = folder_name(&tr.path);
                    if n.is_empty() {
                        dir.clone()
                    } else {
                        n
                    }
                };
                add_group_indexed(
                    folders,
                    &mut build.folder_index,
                    &dir,
                    &folder,
                    "",
                    &tr.path,
                );
            }
        }
        build.next_track = end;
        end >= tracks.len()
    }
}
