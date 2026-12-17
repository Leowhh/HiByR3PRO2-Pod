//! Project the existing library directory groups one level at a time.
//! No card access during navigation. Only the current level is materialized.
use super::*;
use std::path::Path;
#[derive(Default)]
pub(super) struct Tree {
    // Parent before children, with siblings in the same order as the UI.
    pub order: Vec<String>,
    pub tracks: std::collections::HashMap<String, Vec<usize>>,
    pub rows: Vec<Group>,
    pub path: Option<String>,
    pub target: Option<String>,
    pub parents: Vec<(String, i32)>,
}
impl Tree {
    pub fn prepare(&mut self, host: &Shell) {
        for (i, t) in host.tracks.iter().enumerate() {
            self.tracks.entry(dir_of(&t.path)).or_default().push(i)
        }
        for ids in self.tracks.values_mut() {
            ids.sort_by_cached_key(|&i| {
                let t = &host.tracks[i];
                let name = Path::new(&t.path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                (group::sort_key_of(&name), name.to_lowercase(), t.start_ms)
            })
        }
        self.order = self.tracks.keys().cloned().collect();
        self.order.sort_by_cached_key(|dir| {
            Path::new(dir)
                .components()
                .map(|p| {
                    let name = p.as_os_str().to_string_lossy();
                    (group::sort_key_of(&name), name.into_owned())
                })
                .collect::<Vec<_>>()
        });
    }
    pub fn start_at(&mut self, root: &str) {
        if self.path.is_some() {
            return;
        }
        self.path = Some(root.to_owned());
        // The prototype skips only the sole first-level folder. Never swallow
        // deeper levels or hide loose tracks at the root.
        if self.target.is_some() || self.tracks.contains_key(root) {
            return;
        }
        let base = Path::new(root);
        let Some(first) = self
            .order
            .first()
            .and_then(|p| Path::new(p).strip_prefix(base).ok())
            .and_then(|p| p.components().next())
        else {
            return;
        };
        let child = base.join(first);
        if self.order.iter().all(|p| Path::new(p).starts_with(&child)) {
            self.parents.push((root.to_owned(), 0));
            self.path = Some(child.to_string_lossy().into_owned());
        }
    }
    pub fn subtree(&self, i: usize) -> Vec<usize> {
        let Some(folder) = self.rows.get(i) else {
            return Vec::new();
        };
        self.order
            .iter()
            .filter(|p| Path::new(p).starts_with(&folder.key))
            .flat_map(|p| self.tracks[p].iter().copied())
            .collect()
    }
    pub fn direct(&self) -> &[usize] {
        self.path
            .as_ref()
            .and_then(|p| self.tracks.get(p))
            .map_or(&[], Vec::as_slice)
    }
    pub fn rebuild(&mut self, dirs: &[Group], visible: &[usize]) {
        self.rows.clear();
        let Some(&first) = visible.first() else {
            return;
        };
        if self.path.is_none() {
            let mut base = Path::new(&dirs[first].key);
            for &idx in visible {
                let path = Path::new(&dirs[idx].key);
                while !path.starts_with(base) {
                    let Some(parent) = base.parent() else { break };
                    base = parent;
                }
            }
            if visible.len() == 1 {
                base = base.parent().unwrap_or(base)
            }
            self.path = Some(base.to_string_lossy().into_owned());
        }
        let root = self.path.as_ref().unwrap();
        let mut index = group::GroupIndex::default();
        for &idx in visible {
            let g = &dirs[idx];
            let Ok(tail) = Path::new(&g.key).strip_prefix(&*root) else {
                continue;
            };
            let mut parts = tail.components();
            let part = parts.next();
            let nested = parts.next().is_some();
            let (key, label) = if let Some(name) = part {
                (
                    Path::new(root).join(name).to_string_lossy().into_owned(),
                    name.as_os_str().to_string_lossy().into_owned(),
                )
            } else {
                continue;
            };
            let at = group::add_group_indexed(&mut self.rows, &mut index, &key, &label, "", "");
            let r = &mut self.rows[at];
            r.count += g.count.saturating_sub(1);
            r.branch |= nested;
        }
        self.rows
            .sort_by_cached_key(|g| (group::sort_key_of(&g.name), g.name.clone()));
    }
}
impl LibraryApp {
    pub(super) fn folder_action(&mut self, h: &mut Shell, i: usize, action: usize, now: u64) {
        let mut songs = self.tree.subtree(i);
        if songs.is_empty() {
            return;
        }
        match action {
            0 | 1 => {
                if h.shuffle != (action == 1) {
                    h.toggle_shuffle()
                }
                let start = if action == 1 {
                    crate::shell::random_below(songs.len(), None)
                } else {
                    0
                };
                h.play_next = None;
                h.play_row(songs[start], now, songs);
            }
            2 | 3 => {
                let Some(cur) = h.playback.track_index().filter(|&n| n < h.tracks.len()) else {
                    h.show_toast("请先播放曲库中的歌曲".into());
                    return;
                };
                songs.retain(|&id| id != cur);
                if songs.is_empty() {
                    h.show_toast("已是当前歌曲".into());
                    return;
                }
                let moved = songs
                    .iter()
                    .copied()
                    .collect::<std::collections::HashSet<_>>();
                h.ensure_queue();
                h.queue.retain(|n| !moved.contains(n));
                if !h.queue.contains(&cur) {
                    h.queue.insert(0, cur)
                }
                if action == 2 {
                    let at = h.queue_pos(cur) + 1;
                    h.play_next = Some(songs[0]);
                    h.queue.splice(at..at, songs);
                } else {
                    if h.play_next.is_some_and(|n| moved.contains(&n)) {
                        h.play_next = None;
                    }
                    h.queue.extend(songs);
                }
                h.persist_now();
                h.show_toast(format!(
                    "已将 {} 首{}",
                    moved.len(),
                    if action == 2 {
                        "排在当前歌曲后"
                    } else {
                        "移到队尾"
                    }
                ));
            }
            _ => self.lists.add_many(h, &songs),
        }
    }
    pub(super) fn open_dir(&mut self, i: usize) {
        let Some(row) = self.tree.rows.get(i) else {
            return;
        };
        let key = row.key.clone();
        if let Some(old) = self.tree.path.replace(key) {
            self.tree.parents.push((old, self.scroll))
        }
        self.refresh_dir(0)
    }
    pub(super) fn parent_dir(&mut self) -> bool {
        if let Some((old, y)) = self.tree.parents.pop() {
            self.tree.path = Some(old);
            self.refresh_dir(y);
            return true;
        }
        false
    }
    fn refresh_dir(&mut self, y: i32) {
        self.reset_scroll();
        self.tree.rebuild(&self.folders, &self.folder_view);
        self.chrome_key = ChromeKey::empty();
        self.scroll = y.min(self.max_scroll());
    }
}
#[test]
fn hierarchy_keeps_siblings_distinct_and_counts_direct_tracks() {
    let mut dirs = Vec::new();
    let mut index = group::GroupIndex::default();
    for path in ["/Music/A", "/Music/A/CD1", "/Music/A/CD1", "/Music/AB/CD2"] {
        group::add_group_indexed(&mut dirs, &mut index, path, path, "", "");
    }
    let mut tree = Tree::default();
    tree.rebuild(&dirs, &[0, 1, 2]);
    assert_eq!(tree.path.as_deref(), Some("/Music"));
    assert_eq!(tree.rows.len(), 2);
    assert_eq!(tree.rows[0].count, 3);
    assert_eq!(tree.rows[1].count, 1);
    tree.path = Some("/Music/A".into());
    tree.rebuild(&dirs, &[0, 1, 2]);
    assert_eq!(tree.rows.len(), 1);
    assert_eq!(tree.rows[0].name, "CD1");
    assert_eq!(tree.rows[0].count, 2);
    tree.tracks.insert("/Music/A".into(), vec![0]);
    assert_eq!(tree.direct(), &[0]);
}
