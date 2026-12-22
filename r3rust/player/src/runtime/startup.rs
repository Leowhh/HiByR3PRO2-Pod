//! Prototype #startup at 1.5×. Coverage masks let the very first frame
//! use the outlined LYRA OS and Helvetica Neue subtitle before fonts load.
use crate::canvas::Pixel;
use crate::canvas::{rgb, Canvas};
use crate::shell::{preferences::Preferences, timepiece};
use crate::{platform::framebuffer::Fb, font::Text, shell::{H, W}};
use std::time::{Duration, Instant};

const WORD: &[u8; 300 * 60] = include_bytes!("../../assets/boot/lyra.mask");
const MODEL: &[u8; 108 * 24] = include_bytes!("../../assets/boot/r3proii.mask");

pub fn dark(p: &Preferences, manual: bool, utc: i64) -> bool {
    if p.get("autoTheme") != 1 {
        return manual;
    }
    let hour = timepiece::parts(p.get("zone4"), utc + p.get("clockOffset") as i64)[3];
    !(7..19).contains(&hour)
}

// CSS ease-out sampled at 1/16 intervals.
fn fade(ms: u32, duration: u32) -> u32 {
    const EASE: [u32; 17] = [
        0, 26, 51, 74, 96, 117, 138, 157, 175, 192, 207, 220, 231, 241, 249, 253, 255,
    ];
    if ms >= duration {
        return 255;
    }
    let i = (ms * 16 / duration) as usize;
    EASE[i] + (EASE[i + 1] - EASE[i]) * (ms * 16 % duration) / duration
}

const DELAY: u32 = 150;
const REVEAL: u32 = 450;
const READY: u32 = DELAY + REVEAL;
const CROSSFADE: u32 = 320;

fn palette(dark: bool) -> (Pixel, Pixel) {
    if dark {
        (rgb(16, 17, 19), rgb(247, 245, 239))
    } else {
        (rgb(247, 246, 243), rgb(25, 26, 28))
    }
}

fn ink(dark: bool, opacity: u32) -> [Pixel; 256] {
    let (bg, fg) = palette(dark);
    std::array::from_fn(|i| {
        let a = (i as u32 * opacity + 127) / 255;
        if a == 0 {
            bg
        } else {
            crate::canvas::mix(bg, fg, a)
        }
    })
}

fn model(dark: bool, ms: u32) -> [Pixel; 256] {
    ink(dark, fade(ms.saturating_sub(DELAY), REVEAL) * 72 / 100)
}

fn draw(cv: &mut Canvas, dark: bool, ms: u32) {
    cv.fill(palette(dark).0);
    cv.blend_mask_on_solid(WORD, 300, 60, 90, 287, &ink(dark, 255));
    cv.blend_mask_on_solid(MODEL, 108, 24, 186, 390, &model(dark, ms));
}

pub fn load(fb: &mut Fb, dark: bool, app: Instant) -> Option<Text> {
    let font = std::thread::Builder::new()
        .name("boot-font".into())
        .spawn(Text::load);
    // The wordmark is already at its final coordinates on both pages.
    // Font cache hits must not cut the subtitle animation short.
    let mut initialized = [false; 2];
    let start = Instant::now();
    let mut presented = 0;
    loop {
        let tick = Instant::now();
        let ms = start.elapsed().as_millis().min(READY as u128) as u32;
        let back = 1 - fb.front;
        let mut cv = Canvas::new(fb.buf_mut(back), fb.stride(), W, H);
        if !initialized[back] {
            draw(&mut cv, dark, ms);
            initialized[back] = true;
        } else {
            // Only the 108×24 model mask changes. Every nonzero coverage
            // pixel is replaced from the solid background, never accumulated.
            cv.blend_mask_on_solid(MODEL, 108, 24, 186, 390, &model(dark, ms));
        }
        if fb.flip(back) {
            if presented == 0 {
                eprintln!(
                    "first frame at {}ms lyra dark={dark}",
                    app.elapsed().as_millis()
                );
            }
            presented += 1;
        }
        if ms == READY {
            break;
        }
        let wait = if ms < DELAY { DELAY - ms } else { 15 };
        std::thread::sleep(Duration::from_millis(wait as u64).saturating_sub(tick.elapsed()));
    }
    eprintln!(
        "lyra model frames={presented} elapsed={}ms",
        start.elapsed().as_millis()
    );
    match font {
        Ok(job) => job.join().unwrap_or_else(|_| Text::load()),
        Err(_) => Text::load(),
    }
}

// A fully locked home renders the lock screen alone. Never blend an
// intermediate unlock position or hold back the first user event.
pub fn can_blend(home: bool, lock: i32, input: bool) -> bool {
    home && matches!(lock, 0 | 1024) && !input
}

// Convert the 0..=32 smoothstep weight to mix256's 0..=256 scale.
#[inline(always)]
fn dissolve(out: &mut [Pixel], home: &[Pixel], base: Pixel, weight: u32) {
    for (pixel, &src) in out.iter_mut().zip(home) {
        *pixel = crate::canvas::mix256(base, src, weight * 8);
    }
}

// Draw the clean desktop once in cached RAM. Stream each blend straight
// to the back page without reading uncached framebuffer memory.
pub struct Departure {
    start: Option<Instant>,
    home: Vec<Pixel>,
    word: [Pixel; 256],
    model: [Pixel; 256],
    frames: u32,
}
impl Departure {
    pub fn new(dark: bool, render: impl FnOnce(&mut Canvas)) -> Option<Self> {
        let mut home = Vec::new();
        let n = (W * H) as usize;
        home.try_reserve_exact(n).ok()?;
        home.resize(n, 0);
        render(&mut Canvas::new(&mut home, W as usize, W, H));
        Some(Self {
            home,
            word: ink(dark, 255),
            model: model(dark, READY),
            start: None,
            frames: 0,
        })
    }

    fn elapsed(&self) -> u32 {
        self.start
            .map_or(0, |t| t.elapsed().as_millis().min(CROSSFADE as u128) as u32)
    }

    // The shell precomputes several app snapshots after its first flip.
    // Start the clock after the visible glyph pass, not during prewarm.
    pub fn begin(&mut self) {
        self.start.get_or_insert_with(Instant::now);
    }

    pub fn finished(&self) -> bool {
        self.elapsed() == CROSSFADE
    }

    pub fn paint(&mut self, cv: &mut Canvas) {
        self.paint_at(cv, self.elapsed());
        self.frames += 1;
    }

    pub fn refresh(&mut self, render: impl FnOnce(&mut Canvas)) {
        render(&mut Canvas::new(&mut self.home, W as usize, W, H));
    }

    pub fn drawn(&self) -> u32 {
        self.frames
    }

    fn paint_at(&self, cv: &mut Canvas, ms: u32) {
        // Smoothstep: zero velocity at both sides of the dissolve.
        let t = ms.min(CROSSFADE) * 256 / CROSSFADE;
        let weight = (t * t * (768 - 2 * t) + (1 << 18)) >> 19;
        for (y, (dst, src)) in cv
            .buf
            .chunks_mut(cv.stride)
            .zip(self.home.chunks_exact(W as usize))
            .enumerate()
        {
            let dst = &mut dst[..W as usize];
            let (x, mask, lut) = match y {
                287..347 => (90, &WORD[(y - 287) * 300..][..300], &self.word),
                390..414 => (186, &MODEL[(y - 390) * 108..][..108], &self.model),
                _ => {
                    dissolve(dst, src, self.word[0], weight);
                    continue;
                }
            };
            let end = x + mask.len();
            dissolve(&mut dst[..x], &src[..x], self.word[0], weight);
            for (i, &coverage) in mask.iter().enumerate() {
                dissolve(
                    &mut dst[x + i..x + i + 1],
                    &src[x + i..x + i + 1],
                    lut[coverage as usize],
                    weight,
                );
            }
            dissolve(&mut dst[end..], &src[end..], self.word[0], weight);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_accepts_both_resting_pages_and_yields_to_input() {
        for lock in [0, 1024] {
            assert!(can_blend(true, lock, false));
            assert!(!can_blend(true, lock, true));
            assert!(!can_blend(false, lock, false));
        }
        assert!(!can_blend(true, 512, false));
    }

    #[test]
    fn first_frame_matches_local_clock_or_manual_theme() {
        let mut prefs = Preferences::default();
        let noon = 1_735_732_800; // 2025-01-01 12:00 UTC
        for manual in [true, false] {
            assert_eq!(dark(&prefs, manual, noon), manual);
        }
        prefs.set("autoTheme", 1);
        let zone = prefs.get("zone4");
        for (hour, expected) in [(6, true), (7, false), (18, false), (19, true)] {
            let t = timepiece::resolve(zone, [2025, 1, 1, hour, 0, 0]).unwrap();
            assert_eq!(dark(&prefs, !expected, t), expected);
        }
    }

    #[test]
    fn fixed_wordmark_and_model_reveal() {
        for night in [true, false] {
            let mut pixels = vec![0xdead; 488 * 720];
            let mut cv = Canvas::new(&mut pixels, 488, W, H);
            draw(&mut cv, night, 0);
            let word = cv.buf[287 * 488..347 * 488].to_vec();
            draw(&mut cv, night, DELAY);
            let bg = cv.buf[0];
            assert_eq!(
                bg,
                if night {
                    rgb(16, 17, 19)
                } else {
                    rgb(247, 246, 243)
                }
            );
            let ink = |cv: &Canvas, y: usize| {
                cv.buf
                    .chunks(488)
                    .skip(y)
                    .take(24)
                    .any(|row| row[..480].iter().any(|&p| p != bg))
            };
            assert!(ink(&cv, 300));
            assert!(!ink(&cv, 390));
            draw(&mut cv, night, DELAY + REVEAL / 2);
            assert!(ink(&cv, 390));
            let midway = cv.buf[390 * 488..414 * 488].to_vec();
            draw(&mut cv, night, READY);
            assert_ne!(midway, cv.buf[390 * 488..414 * 488]);
            assert_eq!(word, cv.buf[287 * 488..347 * 488]);
            assert!(ink(&cv, 390));
            assert!(cv
                .buf
                .chunks(488)
                .all(|row| row[480..].iter().all(|&p| p == 0xdead)));
            if let Some(out) = std::env::var_os("R3_BOOT_PREVIEW") {
                let path =
                    std::path::Path::new(&out).join(if night { "dark.raw" } else { "light.raw" });
                let raw: Vec<_> = cv
                    .buf
                    .chunks(488)
                    .flat_map(|row| row[..480].iter().flat_map(|p| p.to_le_bytes()))
                    .collect();
                std::fs::write(path, raw).unwrap();
            }
        }
    }

    #[test]
    fn packed_blend_matches_rounded_channels() {
        for a in 0..=32 {
            for (base, src) in [
                (0, 0xffffff),
                (0xffffff, 0),
                (0xff00ff, 0x00ff00),
                (0xffffff, 0xffffff),
                (0x3d811b, 0xfa5ec0),
            ] {
                let mut out = [0];
                dissolve(&mut out, &[src], base, a);
                for shift in [0, 8, 16] {
                    let channel = |p: Pixel| (p >> shift) & 255u32;
                    assert_eq!(
                        channel(out[0]),
                        (channel(base) * (32 - a) + channel(src) * a + 16) / 32
                    );
                }
            }
        }
    }

    #[test]
    fn crossfade_uses_clean_desktop_once_and_preserves_stride() {
        for night in [true, false] {
            let mut raw = vec![0xdead; 488 * 720];
            let mut cv = Canvas::new(&mut raw, 488, W, H);
            let mut calls = 0;
            let mut transition = Departure::new(night, |home| {
                calls += 1;
                home.fill(0x173d);
                home.rect(30, 200, 410, 300, 0xf920);
            })
            .unwrap();
            transition.paint(&mut cv);
            assert_eq!(transition.elapsed(), 0);
            assert!(transition.start.is_none());
            transition.refresh(|cv| cv.fill(0x1234));
            transition.paint(&mut cv);
            assert_eq!(transition.elapsed(), 0);
            transition.begin();
            let start = transition.start.unwrap();
            transition.begin();
            assert_eq!(transition.start, Some(start));
            draw(&mut cv, night, READY);
            let splash = cv.buf.to_vec();
            for ms in [0, CROSSFADE / 2, CROSSFADE] {
                transition.paint_at(&mut cv, ms);
                for (y, row) in cv.buf.chunks(488).enumerate() {
                    for x in 0..480 {
                        let p = splash[y * 488 + x];
                        let q = transition.home[y * 480 + x];
                        let expected = match ms {
                            0 => p,
                            CROSSFADE => q,
                            _ => (p | q) - (((p ^ q) & 0xfefefe) >> 1),
                        };
                        assert_eq!(row[x], expected);
                    }
                    assert_eq!(&row[480..], &[0xdead; 8]);
                }
            }
            assert_eq!(calls, 1);
            transition.refresh(|cv| cv.fill(0x5432));
            transition.paint_at(&mut cv, CROSSFADE);
            assert_eq!(cv.buf[400 * 488 + 205], 0x5432);
        }
    }
}
