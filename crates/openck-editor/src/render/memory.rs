//! What one picture of a target keeps for the next: the brightness the eye is used to and how far double vision has turned
//! (docs/ck/image-space.md).

/// The engine moves by at least this much in a frame, however slow the eye is: the last bit is never waited for.
const LEAST: f32 = 1.0 / 256.0;
const FRAME: f32 = 1.0 / 60.0;
/// The engine counts the share of the way in frames of this many a second.
const FRAMES: f32 = 30.0;
/// The two pictures of double vision go round by so many degrees in a second.
const TURN: f32 = 4.0;

/// The share of the way in one of [`FRAMES`] for the slow and for the fast brightness, from Eye Adapt Speed and Eye
/// Adapt Strength.
fn shares([speed, strength]: [f32; 2]) -> [f32; 2] {
    let slow = if speed <= 0.0 { 0.0 } else { 0.05 * speed / strength.max(0.0) };
    [slow, 0.02 * speed]
}

/// The mean brightness as the eye has it: what follows it slowly and what follows it fast. The picture is multiplied by
/// the second over the first, so a place that gets brighter is too bright for a while.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub slow: f32,
    pub fast: f32,
}

impl Eye {
    fn used(mean: f32) -> Eye {
        Eye { slow: mean, fast: mean }
    }

    pub fn times(self) -> f32 {
        self.fast / self.slow
    }

    /// `rates` are Eye Adapt Speed and Eye Adapt Strength.
    fn after(self, mean: f32, rates: [f32; 2], seconds: f32) -> Eye {
        let to = |was: f32, share: f32| {
            let left = mean - was;
            let part = 1.0 - (1.0 - share).clamp(0.0, 1.0).powf(FRAMES * seconds);
            let step = (part * left).abs().max(LEAST * seconds / FRAME);
            // Exactly there at the end, or the window would be drawn for ever.
            if step >= left.abs() { mean } else { was + step.copysign(left) }
        };
        let [slow, fast] = shares(rates);
        Eye { slow: to(self.slow, slow), fast: to(self.fast, fast) }
    }
}

#[derive(Debug, Default)]
pub struct Memory {
    eye: Option<Eye>,
    turned: f32,
    /// The next picture of the same scene will be another one.
    pub changes: bool,
}

impl Memory {
    /// The eye in a picture of this mean brightness. The first one is seen as if it were looked at for long.
    pub fn look(&mut self, mean: f32, rates: [f32; 2], seconds: f32) -> Eye {
        // Black has no share to be brighter by; what is not a number is not remembered.
        let mean = if mean.is_finite() { mean.max(0.00001) } else { self.eye.map_or(1.0, |e| e.fast) };
        let now = self.eye.map_or(Eye::used(mean), |e| e.after(mean, rates, seconds));
        self.changes |= now != Eye::used(mean);
        self.eye = Some(now);
        now
    }

    /// Without an image space nobody looks.
    pub fn close(&mut self) {
        self.eye = None;
    }

    /// How far the two pictures of double vision are from the middle, in shares of the window: they never stand.
    pub fn doubled(&mut self, strength: f32, seconds: f32) -> [f32; 2] {
        if strength <= 0.0 {
            self.turned = 0.0;
            return [0.0; 2];
        }
        self.changes = true;
        let (sin, cos) = self.turned.to_radians().sin_cos();
        self.turned = (self.turned + TURN * seconds) % 360.0;
        [cos * strength, sin * strength]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A brighter place is too bright at first, a darker one too dark, and both come to rest at the mean itself.
    #[test]
    fn eye() {
        for (from, to) in [(0.1, 0.8), (0.8, 0.1)] {
            let mut m = Memory::default();
            assert_eq!(m.look(from, [37.0, 15.0], 0.016), Eye::used(from));
            assert!(!m.changes);
            let first = m.look(to, [37.0, 15.0], 0.016);
            assert!(m.changes && (first.times() > 1.0) == (to > from), "{first:?}");
            let mut frames = 1;
            loop {
                m.changes = false;
                let e = m.look(to, [37.0, 15.0], 0.016);
                assert!((from.min(to)..=from.max(to)).contains(&e.slow));
                if !m.changes {
                    assert_eq!(e, Eye::used(to));
                    break;
                }
                frames += 1;
                assert!(frames < 600);
            }
            assert!(frames > 5, "{frames}");
        }
        // Black, what is not a number and an eye that does not move by its own speed.
        let mut m = Memory::default();
        assert!(m.look(0.0, [0.0, 0.0], 0.016).times() == 1.0);
        assert!(m.look(f32::NAN, [0.0, 0.0], 0.016).times() == 1.0);
        assert!(m.look(1.0, [0.0, 0.0], 0.016).slow > 0.003);
        m.close();
        assert_eq!(m.look(1.0, [0.0, 0.0], 0.016), Eye::used(1.0));
    }

    /// The numbers of the engine: at a speed of 25 a half of the way goes in a thirtieth of a second.
    #[test]
    fn shares_of_the_way() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let [slow, fast] = shares([25.0, 5.0]);
        assert!(near(slow, 0.25) && near(fast, 0.5));
        assert_eq!((shares([0.0, 0.0]), shares([1.0, 0.0])[0]), ([0.0; 2], f32::INFINITY));
        let e = Eye::used(1.0).after(3.0, [25.0, 5.0], 1.0 / 30.0);
        assert!(near(e.fast, 2.0) && near(e.slow, 1.5));
        // Two halves of a frame are a frame.
        let e = Eye::used(1.0).after(3.0, [25.0, 5.0], 1.0 / 60.0).after(3.0, [25.0, 5.0], 1.0 / 60.0);
        assert!(near(e.fast, 2.0) && near(e.slow, 1.5));
    }

    #[test]
    fn double_vision() {
        let mut m = Memory::default();
        assert_eq!((m.doubled(0.0, 1.0), m.changes), ([0.0; 2], false));
        assert_eq!((m.doubled(0.1, 22.5), m.changes), ([0.1, 0.0], true));
        let [x, y] = m.doubled(0.1, 0.0);
        assert!(x.abs() < 1e-6 && (y - 0.1).abs() < 1e-6);
        // The next one begins anew.
        m.doubled(0.0, 1.0);
        assert_eq!(m.doubled(0.1, 1.0), [0.1, 0.0]);
    }
}
