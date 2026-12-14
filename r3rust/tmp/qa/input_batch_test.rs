//! Host-side checks for the MT coordinate batch state used by main.rs.
//! This mirrors the small state machine; keep it in sync if main.rs changes.

#[derive(Default)]
struct Batch {
    x: i32,
    y: i32,
    have_x: bool,
    have_y: bool,
    down_pending: bool,
    up_pending: bool,
    touching: bool,
}

impl Batch {
    fn tracking(&mut self, value: i32) {
        if value >= 0 {
            if !self.touching && !self.down_pending {
                self.down_pending = true;
                self.up_pending = false;
                self.have_x = false;
                self.have_y = false;
            }
        } else if self.touching || self.down_pending {
            self.up_pending = true;
        }
    }
    fn btn(&mut self, value: i32) {
        if value != 0 {
            if !self.touching && !self.down_pending {
                self.down_pending = true;
                self.up_pending = false;
                self.have_x = false;
                self.have_y = false;
            }
        } else if self.touching || self.down_pending {
            self.up_pending = true;
        }
    }
    fn x(&mut self, x: i32) { self.x = x; self.have_x = true; }
    fn y(&mut self, y: i32) { self.y = y; self.have_y = true; }
    // returns Some((x,y)) for DOWN, MOVE, UP in that order at SYN.
    fn syn(&mut self) -> (Option<(i32, i32)>, Option<(i32, i32)>, Option<(i32, i32)>) {
        let mut down = None;
        if self.down_pending && self.have_x && self.have_y {
            self.down_pending = false;
            self.touching = true;
            down = Some((self.x, self.y));
        }
        let mut mv = None;
        if down.is_none() && self.touching {
            mv = Some((self.x, self.y));
        }
        let mut up = None;
        if self.up_pending && self.touching {
            self.up_pending = false;
            self.down_pending = false;
            self.touching = false;
            up = Some((self.x, self.y));
        }
        (down, mv, up)
    }
}

fn main() {
    // tracking and coordinates may arrive in either order before SYN.
    let mut b = Batch::default();
    b.tracking(1); b.x(240); b.y(620);
    assert_eq!(b.syn(), (Some((240, 620)), None, None));
    b.x(238); // only X changed; Y is retained
    assert_eq!(b.syn(), (None, Some((238, 620)), None));
    b.tracking(-1); b.x(180); // final X, Y retained; MOVE and UP both delivered
    let (_, mv, up) = b.syn();
    assert_eq!(mv, Some((180, 620)));
    assert_eq!(up, Some((180, 620)));

    // A new sequence must not inherit axes from the previous touch.
    let mut b = Batch::default();
    b.tracking(1); b.x(10); b.y(20); b.syn();
    b.tracking(-1); b.syn();
    b.tracking(2);
    let (down, _, _) = b.syn();
    assert_eq!(down, None, "DOWN without both axes must wait");
    b.x(300); b.y(400);
    let (down, _, _) = b.syn();
    assert_eq!(down, Some((300, 400)));

    // BTN_TOUCH fallback and duplicate DOWN do not clear coordinates that
    // arrived after tracking id in the same batch.
    let mut b = Batch::default();
    b.btn(1); b.x(100); b.y(200); b.tracking(1);
    assert_eq!(b.syn().0, Some((100, 200)));
    b.btn(0);
    assert!(b.syn().2.is_some());

    println!("input batch state tests ok");
}
