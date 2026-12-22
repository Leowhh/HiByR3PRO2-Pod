//! Optional scripted input for diagnostics.

use crate::shell::Shell;

// ---- scripted input (debug aid) ------------------------------------------

#[derive(Clone, Copy)]
enum ScriptAct {
    Tap(i32, i32),
    Drag(i32, i32, i32, i32),
}

/// Drives synthetic touches so transitions can be measured without hands.
/// Format: `tap:x,y@ms;drag:x0,y0,x1,y1@ms`.
pub(super) struct Script {
    steps: Vec<(u64, ScriptAct)>,
    pub(super) next: usize,
    pub(super) drag: Option<(i32, i32, i32, i32, u64)>,
}

impl Script {
    pub(super) fn parse(spec: &str) -> Script {
        let mut steps = Vec::new();
        for part in spec.split(';') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (body, at) = match part.rsplit_once('@') {
                Some((b, a)) => (
                    b,
                    a.parse::<u64>().unwrap_or(0),
                ),
                None => (part, 0),
            };
            let (kind, args) = match body.split_once(':') {
                Some(v) => v,
                None => continue,
            };
            let nums: Vec<i32> = args
                .split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect();
            match kind {
                "tap" if nums.len() == 2 => steps.push((at, ScriptAct::Tap(nums[0], nums[1]))),
                "drag" if nums.len() == 4 => {
                    steps.push((at, ScriptAct::Drag(nums[0], nums[1], nums[2], nums[3])))
                }
                _ => {}
            }
        }
        steps.sort_by_key(|s| s.0);
        Script {
            steps,
            next: 0,
            drag: None,
        }
    }

    pub(super) fn active(&self) -> bool {
        self.next < self.steps.len() || self.drag.is_some()
    }

    pub(super) fn tick(&mut self, now: u64, sh: &mut Shell, dirty: &mut bool) {
        if let Some((x0, y0, x1, y1, t0)) = self.drag {
            let el = now.saturating_sub(t0);
            if el >= 280 {
                sh.up(x1, y1, now);
                self.drag = None;
            } else {
                let t = (el as i32 * 1024 / 280).min(1024);
                sh.mv(x0 + (x1 - x0) * t / 1024, y0 + (y1 - y0) * t / 1024, now);
            }
            *dirty = true;
            return;
        }
        while self.next < self.steps.len() && now >= self.steps[self.next].0 {
            let act = self.steps[self.next].1;
            self.next += 1;
            match act {
                ScriptAct::Tap(x, y) => {
                    eprintln!("script: tap {},{} at {}ms", x, y, now);
                    sh.down(x, y, now);
                    sh.up(x, y, now + 60);
                }
                ScriptAct::Drag(x0, y0, x1, y1) => {
                    eprintln!("script: drag {},{} -> {},{} at {}ms", x0, y0, x1, y1, now);
                    sh.down(x0, y0, now);
                    self.drag = Some((x0, y0, x1, y1, now));
                }
            }
            *dirty = true;
        }
    }
}
