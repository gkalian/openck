//! What a region does to the landscape (docs/formats/regions.md#земля-региона): its landscape textures, the vertex colours
//! round the placed objects and the textures under them. The rules are the CK's.

use std::collections::BTreeSet;

use openck_plugins::{GlobalId, PluginSet};

use crate::CELL_SIZE;
use crate::land::format::{AlphaPoint, Layer, LayerHeader, QUAD_SIDE, SPACING};
use crate::land::terrain::{Op, Stroke, Terrain};
use crate::region::objects::{Ground, NO_PARENT, Object, Placed, edge, flag};
use crate::region::{Region, Result};

/// Points of a quadrant.
const QUAD: usize = QUAD_SIDE * QUAD_SIDE;
/// The most layers over the base of a quadrant that the CK keeps here.
const LAYERS: usize = 5;

/// A region with objects. The FormIDs of the rows are global.
#[derive(Clone, Copy, Debug)]
pub struct Job<'a> {
    pub region: &'a Region,
    pub rows: &'a [Object],
    /// The rows that are landscape textures.
    pub lands: &'a [bool],
    /// Override in the data of the objects.
    pub overrides: bool,
}

/// The base texture of a quadrant and the layers over it, in the opacities of the CK: 0…255.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    pub base: u32,
    pub layers: Vec<(u32, Vec<u8>)>,
}

impl Quad {
    fn read(layers: &[Layer], q: u8) -> Quad {
        let mut out = Quad { base: 0, layers: Vec::new() };
        let mut alpha: Vec<(&LayerHeader, &Option<Vec<AlphaPoint>>)> = Vec::new();
        for l in layers.iter().filter(|l| l.header().quadrant == q) {
            match l {
                Layer::Base(h) => out.base = h.texture,
                Layer::Alpha(h, a) => alpha.push((h, a)),
            }
        }
        alpha.sort_by_key(|x| x.0.layer);
        for (h, a) in alpha {
            let mut v = vec![0; QUAD];
            for p in a.iter().flatten() {
                if let Some(x) = v.get_mut(usize::from(p.position)) {
                    *x = (p.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
            out.layers.push((h.texture, v));
        }
        out
    }

    fn write(&self, q: u8, out: &mut Vec<Layer>) {
        let header = |texture, layer| LayerHeader { texture, quadrant: q, pad: 0, layer };
        if self.base != 0 {
            out.push(Layer::Base(header(self.base, -1)));
        }
        for (n, (texture, v)) in self.layers.iter().filter(|l| l.1.iter().any(|a| *a > 0)).enumerate() {
            let points = v.iter().enumerate().filter(|(_, a)| **a > 0).map(|(i, a)| AlphaPoint { position: i as u16, pad: 0, opacity: f32::from(*a) / 255.0 });
            out.push(Layer::Alpha(header(*texture, n as i16), Some(points.collect())));
        }
    }

    /// Add `by` of a texture at a point. The base has no opacity of its own: the layers over it give way.
    pub fn add(&mut self, texture: u32, at: usize, by: f32) {
        if by <= 0.0 {
            return;
        }
        let by = by.min(1.0);
        if texture == self.base {
            self.layers.iter_mut().for_each(|l| l.1[at] = ((f32::from(l.1[at]) / 255.0 - by).max(0.0) * 255.0) as u8);
            return;
        }
        let i = match self.layers.iter().position(|l| l.0 == texture) {
            Some(i) => i,
            None => {
                if self.layers.len() >= LAYERS {
                    self.layers.retain(|l| l.1.iter().any(|a| *a > 0));
                }
                if self.layers.len() >= LAYERS {
                    return;
                }
                self.layers.push((texture, vec![0; QUAD]));
                self.layers.len() - 1
            }
        };
        let a = &mut self.layers[i].1[at];
        *a = ((f32::from(*a) / 255.0 + by).min(1.0) * 255.0) as u8;
        let sum: u32 = self.layers.iter().map(|l| u32::from(l.1[at])).sum();
        if sum > 255 {
            self.layers.iter_mut().for_each(|l| l.1[at] = (u32::from(l.1[at]) * 255 / sum) as u8);
        }
    }

    /// Over the default texture the first one of a region becomes the base: it covers the whole quadrant, beyond the area too.
    pub fn settle(&mut self, texture: u32) {
        if self.base == 0
            && let Some(i) = self.layers.iter().position(|l| l.0 == texture)
        {
            self.base = texture;
            self.layers.remove(i);
        }
    }
}

/// How much of a row there is at a point: nothing outside the limits of slope and height, less near the border.
fn share(ground: &mut Ground, region: &Region, o: &Object, p: [f32; 2]) -> f32 {
    let Some((z, n)) = ground.at(p) else { return 0.0 };
    if !o.stands(z, n) { 0.0 } else { edge(region, p) }
}

/// The textures under a row, at any depth.
fn below(rows: &[Object], lands: &[bool], i: usize, out: &mut Vec<usize>) {
    for c in (i + 1..rows.len()).filter(|c| usize::from(rows[*c].parent) == i) {
        if lands[c] {
            out.push(c);
        }
        below(rows, lands, c, out);
    }
}

fn corner(x: i32, y: i32, q: u8, i: usize) -> [i32; 2] {
    let half = QUAD_SIDE as i32 - 1;
    [x * 2 * half + i32::from(q & 1) * half + (i % QUAD_SIDE) as i32, y * 2 * half + i32::from(q >> 1) * half + (i / QUAD_SIDE) as i32]
}

/// Paint the landscape of the cells with the texture rows of the regions. A cell whose regions have none is left alone;
/// in the others the textures that were there go away, except where a region with Override and no objects lies.
pub fn textures(t: &mut Terrain, ground: &mut Ground, cells: &BTreeSet<(i32, i32)>, jobs: &[Job]) -> Result<()> {
    for &(x, y) in cells {
        let here: Vec<&Job> = jobs.iter().filter(|j| j.region.covers(x, y)).collect();
        if !here.iter().any(|j| j.lands.contains(&true)) {
            continue;
        }
        let Some(land) = t.land(x, y)? else { continue };
        let old = land.layers.clone();
        let kept: Vec<&&Job> = here.iter().filter(|j| j.overrides && j.rows.is_empty()).collect();
        let tops: Vec<(&Job, usize)> = here.iter().flat_map(|j| (0..j.rows.len()).filter(|i| j.lands[*i] && j.rows[*i].parent == NO_PARENT).map(|i| (*j, i))).collect();
        let mut out = Vec::new();
        for q in 0..4u8 {
            let at: Vec<[f32; 2]> = (0..QUAD).map(|i| corner(x, y, q, i).map(|v| v as f32 * SPACING)).collect();
            let mut quad = Quad { base: 0, layers: Vec::new() };
            if !kept.is_empty() {
                quad = Quad::read(&old, q);
                for (i, p) in at.iter().enumerate() {
                    if !kept.iter().any(|j| j.region.areas.iter().any(|a| a.contains(*p))) {
                        quad.layers.iter_mut().for_each(|l| l.1[i] = 0);
                    }
                }
            }
            for (j, i) in &tops {
                let o = &j.rows[*i];
                for (k, p) in at.iter().enumerate() {
                    quad.add(o.object, k, o.density / 100.0 * share(ground, j.region, o, *p));
                }
                quad.settle(o.object);
            }
            quad.write(q, &mut out);
        }
        t.set_layers(x, y, out);
        if !kept.is_empty() {
            continue;
        }
        // The textures under the texture come out of it in patches.
        for (j, i) in &tops {
            let mut under = Vec::new();
            below(j.rows, j.lands, *i, &mut under);
            for c in under.into_iter().filter(|c| j.rows[*c].object != j.rows[*i].object) {
                let o = &j.rows[c];
                let noise = Noise::new(o.object);
                let scale = if o.clustering >= 1 { f32::from(o.clustering) / 5.0 } else { 1.0 };
                let most = 0.25 + o.density / 100.0 * 0.5;
                let mut done = BTreeSet::new();
                for g in (0..4u8).flat_map(|q| (0..QUAD).map(move |i| corner(x, y, q, i))) {
                    let p = g.map(|v| v as f32 * SPACING);
                    if !done.insert(g) || (noise.at(p.map(|v| v / CELL_SIZE * scale)) + 1.0) / 2.0 >= most {
                        continue;
                    }
                    let s = share(ground, j.region, o, p);
                    if s > 0.5 {
                        t.apply(&[(g[0], g[1], 1.0)], Op::Paint { texture: GlobalId(o.object), strength: s })?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// The ground round the placed objects: vertex colours of the rows with Paint Vertices, and the texture rows right under
/// a row. The size is taken from the Object Bounds.
pub fn under(t: &mut Terrain, set: &PluginSet, rows: &[Object], lands: &[bool], placed: &[Placed]) -> Result<()> {
    for x in placed {
        let o = &rows[x.row];
        let kids: Vec<&Object> = (0..rows.len()).filter(|c| lands[*c] && usize::from(rows[*c].parent) == x.row).map(|c| &rows[c]).collect();
        if o.flags & flag::PAINT == 0 && kids.is_empty() {
            continue;
        }
        let size = bounds(set, GlobalId(o.object));
        let center = [x.transform.pos[0], x.transform.pos[1]];
        // In steps between the points of the landscape, at least one.
        let mut put = |steps: f32, op: Op| t.stroke(&Stroke { center, radius: (steps as u16).max(1) as f32 * SPACING, hardness: 0.0, op });
        if o.flags & flag::PAINT != 0 {
            let steps = f32::from(o.spread()) / 100.0 * (size[0].max(size[1]) / SPACING * x.transform.scale + 0.5);
            put(steps, Op::Color { rgb: o.color(), strength: 1.0 })?;
        }
        for k in kids {
            let steps = (size[0] * x.transform.scale * f32::from(k.spread()) / 100.0 / SPACING).ceil();
            put(steps, Op::Paint { texture: GlobalId(k.object), strength: 1.0 })?;
        }
    }
    Ok(())
}

/// The sides of a form's Object Bounds along X and Y.
fn bounds(set: &PluginSet, g: GlobalId) -> [f32; 2] {
    let fields = set.winner(g).and_then(|(_, r)| r.fields().ok()).unwrap_or_default();
    let Some(d) = fields.iter().find(|f| f.sig.0 == *b"OBND").map(|f| &f.data) else { return [0.0; 2] };
    let v = |k: usize| d.get(2 * k..2 * k + 2).map_or(0.0, |x| f32::from(i16::from_le_bytes([x[0], x[1]])));
    [(v(3) - v(0)).max(0.0), (v(4) - v(1)).max(0.0)]
}

/// Perlin's gradient noise with a table from the C library's generator, as in the CK: the seed is the texture's FormID, so
/// the patches of a texture are always in the same places.
pub struct Noise {
    order: [u8; 256],
    slopes: [[f32; 2]; 256],
}

impl Noise {
    pub fn new(seed: u32) -> Noise {
        let mut state = seed;
        // The generator of Microsoft's C library.
        let mut rand = || {
            state = state.wrapping_mul(214_013).wrapping_add(2_531_011);
            state >> 16 & 0x7FFF
        };
        let mut n = Noise { order: std::array::from_fn(|i| i as u8), slopes: [[0.0; 2]; 256] };
        for s in &mut n.slopes {
            let v = [rand(), rand()].map(|r| (r % 512) as f32 / 256.0 - 1.0);
            let l = v[0].hypot(v[1]);
            *s = if l > 0.0 { v.map(|x| x / l) } else { [0.0; 2] };
        }
        for i in 0..256 {
            n.order.swap(i, (rand() & 255) as usize);
        }
        n
    }

    /// −1…1.
    pub fn at(&self, p: [f32; 2]) -> f32 {
        let p = p.map(|v| v + 4096.0);
        let cell = p.map(|v| v.floor());
        let [u, v] = [p[0] - cell[0], p[1] - cell[1]];
        let [x, y] = cell.map(|v| v as i64 as usize);
        let dot = |dx: usize, dy: usize| {
            let i = usize::from(self.order[(x + dx) & 255]) + ((y + dy) & 255);
            let s = self.slopes[usize::from(self.order[i & 255])];
            s[0] * (u - dx as f32) + s[1] * (v - dy as f32)
        };
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        mix(mix(dot(0, 0), dot(1, 0), ease(u)), mix(dot(0, 1), dot(1, 1), ease(u)), ease(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_of_a_quadrant() {
        let mut q = Quad { base: 0, layers: Vec::new() };
        q.add(5, 3, 0.4);
        assert_eq!(q.layers, [(5, { let mut v = vec![0; QUAD]; v[3] = 102; v })]);
        // The first texture becomes the base: there is nothing of the default one left.
        q.settle(5);
        assert_eq!((q.base, q.layers.len()), (5, 0));
        q.add(6, 3, 0.8);
        q.settle(6);
        assert_eq!((q.base, q.layers[0].1[3]), (5, 204));
        // More than the whole is brought to the whole.
        q.add(7, 3, 0.8);
        assert_eq!((q.layers[0].1[3], q.layers[1].1[3]), (127, 127));
        // The base pushes the others away.
        q.add(5, 3, 0.25);
        assert_eq!((q.layers[0].1[3], q.layers[1].1[3]), (63, 63));
        let mut out = Vec::new();
        q.write(2, &mut out);
        assert_eq!(out.len(), 3);
        assert_eq!(Quad::read(&out, 2), q);
        assert_eq!(Quad::read(&out, 1), Quad { base: 0, layers: Vec::new() });
        for t in 10..20 {
            q.add(t, 0, 0.1);
        }
        assert_eq!(q.layers.len(), LAYERS);
    }

    #[test]
    fn noise() {
        let n = Noise::new(0x812);
        let all: Vec<f32> = (0..400).map(|i| n.at([i as f32 * 0.37 - 40.0, i as f32 * 0.11])).collect();
        assert!(all.iter().all(|v| (-1.0..=1.0).contains(v)));
        assert!(all.iter().any(|v| *v > 0.2) && all.iter().any(|v| *v < -0.2));
        assert_eq!(n.at([3.0, -7.0]), 0.0, "nothing at the nodes");
        assert_eq!(n.at([0.3, 0.6]), Noise::new(0x812).at([0.3, 0.6]));
        assert_ne!(n.at([0.3, 0.6]), Noise::new(0x813).at([0.3, 0.6]));
        assert!((n.at([1.999_9, 0.5]) - n.at([2.000_1, 0.5])).abs() < 0.01, "no seams");
    }
}
