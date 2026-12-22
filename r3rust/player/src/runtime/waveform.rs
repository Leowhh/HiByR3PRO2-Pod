//! Translate library/URI identity and apply waveform results on the UI thread.
use crate::{
    audio::wave::Worker,
    media::{MediaId, MediaKind},
    shell::Shell,
};

pub(super) fn poll(worker: &mut Worker, h: &mut Shell) -> bool {
    let src = h
        .playback
        .media
        .as_ref()
        .filter(|m| m.kind == MediaKind::Local)
        .and_then(|m| match &m.id {
            MediaId::Track(i) => h
                .tracks
                .get(*i)
                .filter(|t| t.path == m.art_key)
                .map(|t| (t.path.as_str(), t.start_ms, t.end_ms)),
            MediaId::Uri(path) => Some((path.as_str(), 0, 0)),
        });
    let mut dirty = worker.select(src, h.tracks_revision) && h.waveform.take().is_some();
    while let Some(bars) = worker.take_ready() {
        h.restore_wave_timing(bars.rate, bars.bits, bars.channels, bars.frames);
        h.waveform = Some(bars.bars);
        dirty = true;
    }
    dirty
}
