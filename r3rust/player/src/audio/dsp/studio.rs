//! Shared controls for the settings editors, preview and DSP.
//! Frequencies are in Hz, gains in tenths of a dB, Q in hundredths.
//! Preserve old settings until a user explicitly edits a bank.
pub const MAX: usize = 30;
pub const POINTS: usize = 185;
pub const FREQ: [i32; 10] = [31, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub hz: i32,
    pub gain: i32,
    pub q: i32,
    pub kind: i32, // peak, low shelf, high shelf
    pub side: i32, // both, L, R
    pub on: bool,
}
impl Band {
    pub fn flat(hz: i32) -> Self {
        Self {
            hz,
            gain: 0,
            q: 141,
            kind: 0,
            side: 0,
            on: true,
        }
    }
    pub fn encode(self) -> (i32, i32, i32) {
        let tag = 10000 * (self.side.clamp(0, 2) + 1)
            + match self.kind {
                1 => 2001,
                2 => 2002,
                _ => self.q.clamp(10, 1600),
            };
        (
            self.hz.clamp(20, 20000),
            if self.on {
                self.gain.clamp(-240, 240) * 100
            } else {
                0
            },
            tag,
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Param {
    pub count: usize,
    pub trim: Option<i32>,
    pub bands: [Band; MAX],
}
impl Default for Param {
    fn default() -> Self {
        let mut bands = [Band::flat(1000); MAX];
        for i in 0..MAX {
            bands[i] = Band::flat(if i < 10 {
                FREQ[i]
            } else {
                hz_at((i - 9) as i32, 21)
            });
        }
        Self {
            count: 10,
            trim: None,
            bands,
        }
    }
}
impl Param {
    pub fn read(v: impl Fn(&str) -> i32) -> Self {
        let mut p = Self::default();
        let n = v("labCount");
        if n >= 10 {
            p.count = n.min(MAX as i32) as usize;
            for (i, b) in p.bands.iter_mut().take(p.count).enumerate() {
                let key = |s| v(&format!("lab{s}{i}"));
                let flags = key("S");
                *b = Band {
                    hz: key("F").clamp(20, 20000),
                    gain: key("G").clamp(-240, 240),
                    q: key("Q").clamp(10, 1600),
                    kind: (flags & 3).min(2),
                    side: ((flags >> 2) & 3).min(2),
                    on: flags & 16 == 0,
                };
            }
            p.trim = (v("labManual") == 1).then(|| v("labTrim").clamp(-240, 0));
        } else if v("eqType") == 2 || (0..5).any(|i| v(&format!("pg{i}")) != 0) {
            // The previous editor had five indexed, parametric peaks.
            for i in 0..5 {
                p.bands[i] = Band {
                    hz: super::HZ[v(&format!("hz{i}")).clamp(0, 9) as usize],
                    gain: v(&format!("pg{i}")).clamp(-12, 12) * 10,
                    q: v(&format!("q{i}")).clamp(3, 50) * 10,
                    ..Band::flat(1000)
                };
            }
            for (i, b) in p.bands[5..10].iter_mut().enumerate() {
                *b = Band::flat(FREQ[2 * i]);
            }
        }
        p
    }
    pub fn save(&self, mut set: impl FnMut(&str, i32)) {
        set("labCount", self.count as i32);
        set("labManual", i32::from(self.trim.is_some()));
        set("labTrim", self.trim.unwrap_or(0));
        for (i, b) in self.bands.iter().take(self.count).enumerate() {
            for (key, val) in [
                ("F", b.hz),
                ("G", b.gain),
                ("Q", b.q),
                ("S", b.kind + b.side * 4 + if b.on { 0 } else { 16 }),
            ] {
                set(&format!("lab{key}{i}"), val);
            }
        }
    }
    pub fn filters(&self) -> &[Band] {
        &self.bands[..self.count]
    }
}
pub const VOICES: [(&str, [i32; 10]); 5] = [
    ("平直", [0; 10]),
    ("人声靠前", [4, 9, 6, -3, -8, 36, 13, -17, -12, 0]),
    ("低频紧实", [8, -6, 0, 42, -32, 0, 0, 0, 0, 17]),
    ("弦乐通透", [-14, 4, 26, 0, -7, 7, 14, 0, -8, 22]),
    ("柔和耐听", [26, 12, 2, 4, 0, 8, -5, -24, -20, -25]),
];
pub const BANKS: [(&str, [i32; 10]); 7] = [
    ("平直", [0; 10]),
    ("自然人声", [-8, -10, -12, -12, 0, 14, 28, 11, -8, 3]),
    ("暖调", [25, 30, 20, 7, 0, -3, -10, -10, -15, -10]),
    ("明亮", [-7, -5, -10, -4, 2, 3, 7, 15, 25, 14]),
    ("流行", [-10, -5, 20, 30, 35, 40, 30, 10, 0, -10]),
    ("摇滚", [40, 30, 20, 0, -20, -10, 20, 30, 40, 40]),
    ("爵士", [30, 20, 10, 5, -10, 0, 10, 10, 20, 25]),
];
pub fn graphic(v: impl Fn(&str) -> i32) -> [i32; 10] {
    std::array::from_fn(|i| {
        if v("labGraphic") == 1 {
            v(&format!("labT{i}")).clamp(-120, 120)
        } else {
            v(&format!("g{i}")).clamp(-12, 12) * 10
        }
    })
}
pub fn ten(g: [i32; 10]) -> [Band; 10] {
    std::array::from_fn(|i| Band {
        gain: g[i],
        ..Band::flat(FREQ[i])
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Voice {
    pub axes: [i32; 10],
    pub depth: i32,
}
impl Default for Voice {
    fn default() -> Self {
        Self {
            axes: [0; 10],
            depth: 1,
        }
    }
}
impl Voice {
    pub fn read(v: impl Fn(&str) -> i32) -> Self {
        if v("labVoice") == 1 {
            Self {
                axes: std::array::from_fn(|i| v(&format!("labV{i}")).clamp(-100, 100)),
                depth: v("labDepth").clamp(0, 2),
            }
        } else {
            let mut axes = [0; 10];
            for (i, j) in [0, 3, 9, 1, 2, 4, 5, 6, 7, 8].iter().enumerate() {
                axes[i] = v(&format!("tone{j}")).clamp(-20, 20) * if i == 7 { -5 } else { 5 };
            }
            Self { axes, depth: 1 }
        }
    }
    pub fn save(self, mut set: impl FnMut(&str, i32)) {
        set("labVoice", 1);
        set("labDepth", self.depth);
        for (i, v) in self.axes.iter().enumerate() {
            set(&format!("labV{i}"), *v)
        }
    }
    fn ratio(self) -> i32 {
        [50, 100, 145][self.depth.clamp(0, 2) as usize]
    }
    pub fn attack(self) -> i32 {
        self.axes[9] * self.ratio() * 3 / 10
    } // millidecibels
    pub fn filters(self) -> [Band; 16] {
        // One control can drive several filters. The transient stage is
        // stereo-linked and deliberately excluded from the static graph.
        [
            (0, 1, 460, 70, 290),
            (0, 2, 3800, 70, -220),
            (1, 0, 355, 78, 380),
            (1, 0, 1050, 115, -80),
            (2, 2, 11000, 70, 460),
            (3, 1, 62, 70, 550),
            (3, 0, 104, 120, -55),
            (4, 0, 118, 112, 360),
            (4, 0, 240, 105, 120),
            (5, 0, 1560, 84, 360),
            (5, 0, 420, 89, -78),
            (6, 0, 3200, 132, 310),
            (6, 0, 6600, 190, 55),
            (7, 0, 5050, 214, 480),
            (8, 0, 7800, 245, 510),
            (8, 0, 9700, 220, 85),
        ]
        .map(|(i, kind, hz, q, scale)| {
            let g: i32 = scale * self.axes[i] * self.ratio();
            Band {
                kind,
                gain: (g + 50000 * g.signum()) / 100000,
                q,
                ..Band::flat(hz)
            }
        })
    }
}

pub fn hz_at(x: i32, w: i32) -> i32 {
    (20. * 1000f64.powf(x.clamp(0, w) as f64 / w as f64)).round() as i32
}
pub fn position(hz: i32, w: i32) -> i32 {
    ((hz.clamp(20, 20000) as f64 / 20.).log10() * w as f64 / 3.).round() as i32
}
/// Bilinear-transform magnitude. Cache individual filters so dragging one
/// node never recalculates an entire cascade on the software-float CPU.
#[derive(Default)]
pub struct Curve {
    rate: u32,
    warp: Vec<f64>,
    pieces: Vec<(Band, [i16; POINTS])>,
    pub db: Vec<[i32; 2]>,
    pub peak: i32,
    pub split: bool,
}
impl Curve {
    pub fn update(&mut self, filters: &[Band], rate: u32) {
        let rate = if rate < 8000 { 48000 } else { rate };
        let warp = |hz: f64| (std::f64::consts::PI * hz / rate as f64).tan().powi(2);
        if rate != self.rate {
            self.rate = rate;
            self.warp = (0..POINTS)
                .map(|j| warp(hz_at(j as i32, POINTS as i32 - 1) as f64))
                .collect();
            self.pieces.clear();
        } else if self.pieces.len() == filters.len()
            && self.pieces.iter().zip(filters).all(|(v, b)| v.0 == *b)
        {
            return;
        }
        self.pieces.truncate(filters.len());
        self.db.clear();
        self.db.resize(POINTS, [0; 2]);
        self.split = false;
        // The graph samples 20 Hz to 20 kHz, while shelving filters keep
        // changing outside that interval. Account for both end limits.
        let mut ends = [[0i32; 2]; 2];
        for (i, &b) in filters.iter().enumerate() {
            if self.pieces.get(i).is_none_or(|(prev, _)| *prev != b) {
                let mut row = [0i16; POINTS];
                if b.on && b.gain != 0 && b.hz * 100 < (rate as i32) * 45 {
                    let a2 = 10f64.powf(b.gain as f64 / 200.);
                    let k = 1. / warp(b.hz as f64);
                    let q2 = (100. / b.q as f64).powi(2);
                    for (x, &w) in self.warp.iter().enumerate() {
                        let s = w * k;
                        let factor = match b.kind {
                            1 => (s * s + a2) / (s * s + 1. / a2),
                            2 => (1. + s * s * a2) / (1. + s * s / a2),
                            _ => {
                                let p = (1. - s).powi(2);
                                (p + s * q2 * a2) / (p + s * q2 / a2)
                            }
                        };
                        row[x] = (1000. * factor.log10()).round() as i16;
                    }
                    // A narrow peak may fall between plot samples, especially
                    // near Nyquist. Preserve the actual peak at its display bin.
                    if b.kind == 0 {
                        let centre = position(b.hz, POINTS as i32 - 1) as usize;
                        row[centre] = (b.gain * 10) as i16;
                    }
                }
                if self.pieces.len() == i {
                    self.pieces.push((b, row))
                } else {
                    self.pieces[i] = (b, row)
                }
            }
            let live = b.on && b.gain != 0 && b.hz * 100 < (rate as i32) * 45;
            self.split |= live && b.side != 0;
            if live && matches!(b.kind, 1 | 2) {
                let limit = &mut ends[(b.kind - 1) as usize];
                if b.side != 2 {
                    limit[0] += b.gain * 10;
                }
                if b.side != 1 {
                    limit[1] += b.gain * 10;
                }
            }
            for (out, &v) in self.db.iter_mut().zip(self.pieces[i].1.iter()) {
                if b.side != 2 {
                    out[0] += i32::from(v)
                }
                if b.side != 1 {
                    out[1] += i32::from(v)
                }
            }
        }
        self.peak = self
            .db
            .iter()
            .chain(&ends)
            .flatten()
            .copied()
            .max()
            .unwrap_or(0)
            .max(0);
    }
    pub fn trim(&self) -> i32 {
        -((self.peak + 9) / 10).min(240)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_narrow_peak_and_shelf_extremes_count_toward_headroom() {
        let mut c = Curve::default();
        let mut b = Band {
            gain: 120,
            q: 1600,
            side: 2,
            ..Band::flat(18100)
        };
        c.update(&[b], 44100);
        assert_eq!(c.trim(), -120);
        assert_eq!(c.db[position(18100, 184) as usize], [0, 1200]);
        b.kind = 1;
        b.hz = 20;
        c.update(&[b], 48000);
        assert_eq!(c.trim(), -120);
        b.kind = 2;
        b.hz = 20000;
        c.update(&[b], 44100);
        assert_eq!(c.trim(), 0);
        assert!(!c.split);
        c.update(&[b], 96000);
        assert_eq!(c.trim(), -120);
    }
    #[test]
    fn anchors_and_channels() {
        assert_eq!(hz_at(0, 100), 20);
        assert_eq!(hz_at(100, 100), 20000);
        let mut c = Curve::default();
        let mut b = Band {
            gain: 60,
            side: 1,
            ..Band::flat(632)
        };
        for (kind, expect) in [(0, 600), (1, 300), (2, 300)] {
            b.kind = kind;
            c.update(&[b], 48000);
            assert!((c.db[92][0] - expect).abs() < 2);
            assert_eq!(c.db[92][1], 0);
        }
        b.on = false;
        c.update(&[b], 48000);
        assert_eq!(c.peak, 0);
    }
}
