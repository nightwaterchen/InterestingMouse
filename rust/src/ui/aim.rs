use super::*;
/// Original SubmenuSafeTriangle: 4px apex pad, 2px reversal allowance, 300ms stall.
pub(super) struct Aim {
    apex: (i32, i32),
    row: Option<usize>,
    last: Option<(i32, i32)>,
    advanced: Instant,
    pending: bool,
}
impl Default for Aim {
    fn default() -> Self {
        Self {
            apex: (0, 0),
            row: None,
            last: None,
            advanced: Instant::now(),
            pending: false,
        }
    }
}
impl Aim {
    pub fn leave(&mut self) {
        self.pending = false;
        self.last = None;
    }
    pub fn hold(
        &mut self,
        old: Option<usize>,
        new: Option<usize>,
        point: (i32, i32),
        parent: (i32, i32, i32, i32),
        child: Option<(i32, i32, i32, i32)>,
        scale: f32,
        pressed: bool,
    ) -> bool {
        let edge = child.and_then(|(x, _, w, _)| {
            if x + w <= parent.0 {
                Some(x + w)
            } else if x >= parent.0 + parent.2 {
                Some(x)
            } else {
                None
            }
        });
        let held = if let (Some(edge), Some(child)) = (edge, child) {
            let before = (edge - self.last.unwrap_or(self.apex).0).abs();
            let now = (edge - point.0).abs();
            if pressed
                || self.row != old
                || new == old
                || !covers(self.apex, edge, child, point, (4.0 * scale).round() as i32)
                || now > before + (2.0 * scale).max(2.0) as i32
            {
                false
            } else {
                if now < before || !self.pending {
                    self.advanced = Instant::now();
                }
                self.advanced.elapsed() < Duration::from_millis(300)
            }
        } else {
            false
        };
        if held {
            self.last = Some(point);
            self.pending = true;
        } else {
            self.apex = point;
            self.row = new;
            self.leave();
        }
        held
    }
}
fn covers(
    apex: (i32, i32),
    edge: i32,
    child: (i32, i32, i32, i32),
    p: (i32, i32),
    pad: i32,
) -> bool {
    let a = (apex.0 + if edge < apex.0 { pad } else { -pad }, apex.1);
    let b = (edge, child.1);
    let c = (edge, child.1 + child.3);
    let cross = |a: (i32, i32), b: (i32, i32)| {
        (b.0 - a.0) as i64 * (p.1 - a.1) as i64 - (b.1 - a.1) as i64 * (p.0 - a.0) as i64
    };
    let d = [cross(a, b), cross(b, c), cross(c, a)];
    !(d.iter().any(|&v| v < 0) && d.iter().any(|&v| v > 0))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_triangle_releases_when_reversing_or_overlapping() {
        let parent = (300, 0, 300, 500);
        let child = (0, 100, 296, 400);
        let mut aim = Aim::default();
        assert!(!aim.hold(None, Some(1), (500, 200), parent, Some(child), 1.0, false));
        assert!(aim.hold(
            Some(1),
            Some(2),
            (450, 240),
            parent,
            Some(child),
            1.0,
            false
        ));
        assert!(!aim.hold(
            Some(1),
            Some(2),
            (460, 242),
            parent,
            Some(child),
            1.0,
            false
        ));
        assert!(!aim.hold(
            Some(2),
            Some(1),
            (450, 200),
            parent,
            Some((200, 100, 296, 400)),
            1.0,
            false
        ));
    }
}
