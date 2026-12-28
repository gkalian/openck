//! Procedural lightning, docs/formats/nif.md#молнии. The rules were read from the CK's code (2026-12-24): how a bolt
//! divides, how it is bent and when it is made anew.

use crate::nif::Nif;
use crate::nif::animation::{Channel, Controller, Lightning, Part, Target, Value, part};
use crate::nif::blocks::{Parsed, Ref, Transform, parse_block};
use crate::nif::cloud::{Live, Rib};

/// The CK makes no bolt of more halvings.
const MOST: u16 = 12;
/// So many pieces at most: their corners are counted by 16 bits.
const PIECES: usize = 16_000;

/// The numbers of a bolt, in the order of its interpolators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Knob {
    Generation,
    Mutation,
    Subdivision,
    Branches,
    BranchesMore,
    Length,
    LengthMore,
    Width,
    Arc,
}

const KNOBS: [(Knob, &[u8]); 9] = [
    (Knob::Generation, b"Generation"),
    (Knob::Mutation, b"Mutation"),
    (Knob::Subdivision, b"Subdivision"),
    (Knob::Branches, b"NumBranches"),
    (Knob::BranchesMore, b"NumBranchesVar"),
    (Knob::Length, b"Length"),
    (Knob::LengthMore, b"LengthVar"),
    (Knob::Width, b"Width"),
    (Knob::Arc, b"ArcOffset"),
];

/// A curve of a bolt.
#[derive(Clone, Debug)]
pub(crate) struct Pull {
    bolt: usize,
    knob: Knob,
    channel: Channel,
}

/// A bolt of the model.
#[derive(Clone, Debug)]
pub struct Bolt {
    /// Its controller, and the node it hangs on.
    pub block: usize,
    pub node: usize,
    /// It is dressed as the first mesh of the node.
    pub shader: Ref,
    pub alpha: Ref,
    what: Lightning,
}

#[derive(Clone, Debug, Default)]
pub struct Bolts {
    pub all: Vec<Bolt>,
    /// Curves that go without a sequence.
    free: Vec<(Controller, Pull)>,
    /// A curve may ask for more lines than the file.
    grows: bool,
}

/// One line of a bolt.
#[derive(Clone, Debug, PartialEq)]
struct Branch {
    /// It begins at a point of this one.
    parent: Option<usize>,
    /// Halvings of the line, and how many lines are between it and the main one.
    halves: u16,
    depth: u16,
    /// The middles of the points and half the width.
    points: Vec<[f32; 3]>,
    wide: f32,
}

/// A bolt between two moments.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flash {
    lines: Vec<Branch>,
    on: bool,
    mutation: bool,
    arc: f32,
}

impl Live {
    /// 0…n − 1.
    fn below(&mut self, n: u32) -> u32 {
        ((self.chance() * n as f32) as u32).min(n.saturating_sub(1))
    }
}

/// A line with what branches off it: every next one has half of the branches and one halving less.
fn divide(live: &mut Live, out: &mut Vec<Branch>, parent: Option<usize>, many: u16, more: u16, halves: u16, depth: u16) {
    let room: usize = out.iter().map(|b| 1 << b.halves).sum();
    if room + (1 << halves) > PIECES {
        return;
    }
    let me = out.len();
    out.push(Branch { parent, halves, depth, points: Vec::new(), wide: 0.0 });
    let least = u32::from(many.saturating_sub(more));
    for _ in 0..least + live.below(u32::from(many) + u32::from(more) + 1 - least) {
        divide(live, out, Some(me), many / 2, more / 2, halves.saturating_sub(1), depth + 1);
    }
}

/// Push the points between `from` and `to` aside, the middle most of all, then each half by half as much.
fn bend(live: &mut Live, line: &mut [[f32; 2]], mut from: usize, to: usize, mut far: f32) {
    while from < to {
        let (sin, cos) = (live.chance() * std::f32::consts::TAU).sin_cos();
        let n = to - from;
        for i in 1..n {
            let k = 1.0 - 2.0 * (i as f32 / n as f32 - 0.5).abs();
            line[from + i][0] += sin * far * k;
            line[from + i][1] += cos * far * k;
        }
        let middle = from + n / 2;
        if middle + 1 >= to {
            return;
        }
        far *= 0.5;
        bend(live, line, from, middle, far);
        from = middle;
    }
}

/// Lay the lines out anew.
fn shape(live: &mut Live, lines: &mut [Branch], l: &Lightning) {
    for i in 0..lines.len() {
        let (n, depth) = (1usize << lines[i].halves, i32::from(lines[i].depth));
        let half = 0.5f32.powi(depth);
        let length = half * l.length + 0.25f32.powi(depth) * l.length_more * live.both();
        let mut aside = vec![[0.0; 2]; n + 1];
        bend(live, &mut aside, 0, n, half * l.arc);
        // From the first half of the line it leaves.
        let start = lines[i].parent.map_or([0.0; 3], |p| {
            let k = live.below((1 << lines[p].halves) / 2) as usize;
            lines[p].points[k]
        });
        lines[i].wide = 0.5 * l.width * l.child_width.powi(depth);
        lines[i].points = aside.iter().enumerate().map(|(k, a)| [start[0] + a[0], start[1] + length * k as f32 / n as f32, start[2] + a[1]]).collect();
    }
}

impl Pull {
    pub(crate) fn grows(&self) -> bool {
        matches!(self.knob, Knob::Subdivision | Knob::Branches | Knob::BranchesMore)
    }
}

impl Bolts {
    pub(crate) fn read(nif: &Nif) -> Bolts {
        let mut out = Bolts::default();
        let get = |r: Ref| usize::try_from(r).ok().and_then(|i| nif.blocks.get(i));
        for (block, b) in nif.blocks.iter().enumerate() {
            let Ok(Some(Part::Controller(c))) = part(b) else { continue };
            let Target::Lightning(l) = &c.what else { continue };
            let Some(Ok(Some(Parsed::Node(node)))) = get(c.target).map(|b| parse_block(b, nif.header.bs_version)) else { continue };
            let first = node.children.first().and_then(|&r| get(r)).and_then(|b| parse_block(b, nif.header.bs_version).ok().flatten());
            let (shader, alpha) = match first {
                Some(Parsed::TriShape(s)) => (s.shader, s.alpha),
                Some(Parsed::Geometry(g)) => (g.shader, g.alpha),
                _ => (-1, -1),
            };
            let bolt = out.all.len();
            for (i, (knob, _)) in l.interpolators.iter().zip(KNOBS) {
                if let Some(channel) = Channel::read(nif, *i).filter(|x| !x.blends() && c.active()) {
                    out.free.push((c.clone(), Pull { bolt, knob, channel }));
                }
            }
            out.grows |= out.free.iter().any(|x| x.1.grows());
            out.all.push(Bolt { block, node: c.target as usize, shader, alpha, what: (**l).clone() });
        }
        out
    }

    /// A curve of a sequence: the controller, the name of the interpolator and the interpolator.
    pub(crate) fn pull(&self, nif: &Nif, controller: Ref, name: Ref, interpolator: Ref) -> Option<Pull> {
        let bolt = self.all.iter().position(|b| b.block as Ref == controller)?;
        let name = nif.string(name)?;
        let knob = KNOBS.iter().find(|k| k.1.eq_ignore_ascii_case(name))?.0;
        Some(Pull { bolt, knob, channel: Channel::read(nif, interpolator).filter(|c| !c.blends())? })
    }

    pub(crate) fn grow(&mut self) {
        self.grows = true;
    }

    /// Whether any goes without a sequence.
    pub fn free(&self) -> bool {
        !self.free.is_empty()
    }

    /// The curves that go by themselves.
    pub(crate) fn curves(&self) -> impl Iterator<Item = &Controller> {
        self.free.iter().map(|x| &x.0)
    }

    /// Go on to a moment.
    pub(crate) fn step(&self, live: &mut Live, time: f32, pulls: &[Pull]) {
        let mut flashes = std::mem::take(&mut live.flashes);
        flashes.resize_with(self.all.len(), Flash::default);
        for (n, (b, flash)) in self.all.iter().zip(&mut flashes).enumerate() {
            let (mut l, mut on, mut mutation) = (b.what.clone(), false, false);
            let free = self.free.iter().map(|(c, p)| (p, c.time(live.age)));
            for (p, t) in free.chain(pulls.iter().map(|p| (p, time))).filter(|(p, _)| p.bolt == n) {
                let whole = |x: f32| x.clamp(0.0, f32::from(u16::MAX)) as u16;
                match (p.knob, p.channel.at(t)) {
                    (Knob::Generation, Some(Value::Bool(x))) => on = x,
                    (Knob::Mutation, Some(Value::Bool(x))) => mutation = x,
                    (Knob::Subdivision, Some(Value::Float(x))) => l.halves = whole(x),
                    (Knob::Branches, Some(Value::Float(x))) => l.branches = whole(x),
                    (Knob::BranchesMore, Some(Value::Float(x))) => l.branches_more = whole(x),
                    (Knob::Length, Some(Value::Float(x))) => l.length = x,
                    (Knob::LengthMore, Some(Value::Float(x))) => l.length_more = x,
                    (Knob::Width, Some(Value::Float(x))) => l.width = x,
                    (Knob::Arc, Some(Value::Float(x))) => l.arc = x,
                    _ => {}
                }
            }
            if !on {
                flash.lines.clear();
            } else if !flash.on {
                flash.lines.clear();
                if (1..=MOST).contains(&l.halves) {
                    divide(live, &mut flash.lines, None, l.branches, l.branches_more, l.halves, 0);
                    shape(live, &mut flash.lines, &l);
                }
            } else if mutation != flash.mutation {
                shape(live, &mut flash.lines, &l);
            } else if l.animate_arc && flash.arc != 0.0 {
                let k = l.arc / flash.arc;
                flash.lines.iter_mut().flat_map(|b| &mut b.points).for_each(|p| (p[0], p[2]) = (p[0] * k, p[2] * k));
            }
            (flash.on, flash.mutation, flash.arc) = (on, mutation, l.arc);
        }
        live.flashes = flashes;
    }

    /// The bolts as crossed bands in the space of the model, by the block of each; `place` is where a node is, if it is seen.
    pub(crate) fn bands(&self, live: &Live, place: impl Fn(usize) -> Option<Transform>) -> Vec<(usize, Vec<Vec<Rib>>)> {
        let one = |(b, flash): (&Bolt, &Flash)| {
            let t = place(b.node)?;
            let turned = |v: [f32; 3]| std::array::from_fn(|r| t.scale * (0..3).map(|c| t.rotation[r][c] * v[c]).sum::<f32>());
            let line = |x: &Branch| {
                let n = x.points.len() - 1;
                let fades = if x.parent.is_some() { b.what.fade_children } else { b.what.fade_main };
                let sides = [turned([x.wide, 0.0, 0.0]), turned([0.0, 0.0, x.wide])];
                let rib = |(i, p): (usize, &[f32; 3])| {
                    let along = i as f32 / n as f32;
                    // The ends are clear in any case, but for where a branch leaves its parent.
                    let alpha = match i {
                        0 if x.parent.is_none() => 0.0,
                        i if i == n => 0.0,
                        _ if fades => 1.0 - along * along,
                        _ => 1.0,
                    };
                    Rib { at: t.apply(*p), sides, color: [1.0, 1.0, 1.0, alpha], along }
                };
                x.points.iter().enumerate().map(rib).collect::<Vec<_>>()
            };
            Some((b.block, flash.lines.iter().map(line).collect()))
        };
        self.all.iter().zip(&live.flashes).filter_map(one).collect()
    }

    /// The most pieces a bolt can have.
    pub fn room(&self, bolt: &Bolt) -> usize {
        fn pieces(many: usize, halves: u16) -> usize {
            let own = 1usize << halves;
            if many == 0 || own >= PIECES { own } else { own.saturating_add(many.saturating_mul(pieces(many / 2, halves.saturating_sub(1)))) }
        }
        let b = &bolt.what;
        let most = usize::from(b.branches) + usize::from(b.branches_more);
        if self.grows { PIECES } else { pieces(most, b.halves.min(MOST)).min(PIECES) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nif::Play;

    #[test]
    fn lines_divide() {
        let mut live = Live::default();
        let mut lines = Vec::new();
        divide(&mut live, &mut lines, None, 4, 0, 5, 0);
        // 4 of the main one, 2 of each of them, 1 of each of those.
        let of = |d: u16| lines.iter().filter(|b| b.depth == d).collect::<Vec<_>>();
        assert_eq!([of(0).len(), of(1).len(), of(2).len(), of(3).len()], [1, 4, 8, 8]);
        assert!(lines.iter().all(|b| b.halves == 5 - b.depth));
        for _ in 0..50 {
            lines.clear();
            divide(&mut live, &mut lines, None, 1, 1, 3, 0);
            assert!((1..=3).contains(&lines.len()), "0…2 branches: {}", lines.len());
        }
        lines.clear();
        divide(&mut live, &mut lines, None, 60_000, 0, 12, 0);
        assert!(lines.iter().map(|b| 1usize << b.halves).sum::<usize>() <= PIECES);
    }

    #[test]
    fn lines_bend() {
        let mut live = Live::default();
        let mut line = vec![[0.0; 2]; 9];
        bend(&mut live, &mut line, 0, 8, 10.0);
        assert_eq!((line[0], line[8]), ([0.0; 2], [0.0; 2]));
        // The middle goes aside once, by the whole of it.
        assert!((line[4][0].hypot(line[4][1]) - 10.0).abs() < 1e-3, "{line:?}");
        assert!(line[2][0].hypot(line[2][1]) <= 10.0 + 1e-3);
    }

    /// Made at the start, bent anew at 0.5, gone at 1.5; wider and wider meanwhile.
    #[test]
    fn a_bolt_strikes() {
        let nif = Nif::parse(&openck_testdata::bolt()).unwrap();
        let p = Play::read(&nif).unwrap();
        assert_eq!((p.acts[0].passed, p.bolts.all.len()), (0, 1));
        let b = &p.bolts.all[0];
        assert_eq!((b.block, b.node, b.shader, p.bolts.room(b)), (4, 1, 3, 8 + 4));
        let mut live = Live::default();
        let mut at = |t: f32| p.run(&mut live, Some(0), t).bolts[0].1.clone();
        let one = at(0.1);
        assert_eq!(one.iter().map(Vec::len).collect::<Vec<_>>(), [9, 5], "the main line and its branch");
        let main = &one[0];
        // The node is 10 units up; the bolt goes 100 units along Y and is 4 wide.
        assert_eq!((main[0].at, main[8].at), ([0.0, 0.0, 10.0], [0.0, 100.0, 10.0]));
        assert_eq!((main[0].sides, main[3].along), ([[2.0, 0.0, 0.0], [0.0, 0.0, 2.0]], 0.375));
        assert_eq!((main[0].color[3], main[4].color[3], main[8].color[3]), (0.0, 0.75, 0.0));
        let from = one[1][0].at;
        assert!(main[..4].iter().any(|r| r.at == from) && one[1][0].color[3] == 1.0 && one[1][0].sides[0][0] == 1.0);
        assert!((one[1][4].at[1] - from[1] - 50.0).abs() < 1e-3);
        let far = |l: &[Rib]| l[4].at[0].hypot(l[4].at[2] - 10.0);
        let near = far(main);
        // The same bolt with a larger arc.
        let two = at(0.4);
        assert!(far(&two[0]) > near * 1.1 && (two[0][4].at[0] / main[4].at[0] - far(&two[0]) / near).abs() < 1e-2);
        let three = at(0.6);
        assert_ne!((three[0][4].at[0] / far(&three[0])).to_bits(), (two[0][4].at[0] / far(&two[0])).to_bits());
        assert!(at(1.6).is_empty());
        assert!(p.run(&mut Live::default(), None, 0.5).bolts[0].1.is_empty(), "without a sequence there is none");
    }
}
