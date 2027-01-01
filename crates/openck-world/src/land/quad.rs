//! The textures of a quadrant the way the CK keeps them while it paints. The opacities of a point are shares: together they
//! are not more than the whole, and the base is what is left.

use crate::land::format::{AlphaPoint, Layer, LayerHeader, QUAD_SIDE};

/// Points of a quadrant.
pub const QUAD: usize = QUAD_SIDE * QUAD_SIDE;
/// The most layers over the base that the CK paints with; its landscape has room for one more.
pub const LAYERS: usize = 5;

/// The base texture of a quadrant and the layers over it, in the opacities of the CK: 0…255.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    pub base: u32,
    pub layers: Vec<(u32, Vec<u8>)>,
}

impl Quad {
    pub fn read(layers: &[Layer], q: u8) -> Quad {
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

    pub fn write(&self, q: u8, out: &mut Vec<Layer>) {
        let header = |texture, layer| LayerHeader { texture, quadrant: q, pad: 0, layer };
        if self.base != 0 {
            out.push(Layer::Base(header(self.base, -1)));
        }
        for (n, (texture, v)) in self.layers.iter().filter(|l| l.1.iter().any(|a| *a > 0)).enumerate() {
            let points = v.iter().enumerate().filter(|(_, a)| **a > 0).map(|(i, a)| AlphaPoint { position: i as u16, pad: 0, opacity: f32::from(*a) / 255.0 });
            out.push(Layer::Alpha(header(*texture, n as i16), Some(points.collect())));
        }
    }

    /// The layer of a texture that is not the base, a new one if need be; `None` when there is no room.
    fn place(&mut self, texture: u32) -> Option<usize> {
        if let Some(i) = self.layers.iter().take(LAYERS).position(|l| l.0 == texture) {
            return Some(i);
        }
        if self.layers.len() >= LAYERS {
            let n = self.layers.len();
            self.layers.retain(|l| weight(&l.1) >= 1.0);
            if self.layers.len() < n {
                self.tidy();
            }
        }
        if self.layers.len() >= LAYERS {
            return None;
        }
        self.layers.push((texture, vec![0; QUAD]));
        Some(self.layers.len() - 1)
    }

    /// Add `by` of a texture at a point, as the CK does; `false` when there is nowhere to. The base has no opacity of its
    /// own: the layers over it give way.
    pub fn add(&mut self, texture: u32, at: usize, by: f32) -> bool {
        if by <= 0.0 {
            return false;
        }
        let by = by.min(1.0);
        if texture == self.base {
            self.layers.iter_mut().for_each(|l| l.1[at] = ((f32::from(l.1[at]) / 255.0 - by).max(0.0) * 255.0) as u8);
            return true;
        }
        let Some(i) = self.place(texture) else { return false };
        let a = &mut self.layers[i].1[at];
        *a = ((f32::from(*a) / 255.0 + by).min(1.0) * 255.0) as u8;
        let sum: u32 = self.layers.iter().map(|l| u32::from(l.1[at])).sum();
        if sum > 255 {
            self.layers.iter_mut().for_each(|l| l.1[at] = (u32::from(l.1[at]) * 255 / sum) as u8);
        }
        true
    }

    /// Bring a point to the texture by `by`: 1 leaves nothing else there. The same as adding until the strength of the brush
    /// is reached.
    pub fn cover(&mut self, texture: u32, at: usize, by: f32) -> bool {
        let by = by.clamp(0.0, 1.0);
        let mine = if texture == self.base { None } else { Some(self.place(texture)) };
        if by == 0.0 || mine == Some(None) {
            return false;
        }
        for (_, l) in self.layers.iter_mut().enumerate().filter(|(i, _)| mine != Some(Some(*i))) {
            l.1[at] = (f32::from(l.1[at]) * (1.0 - by)) as u8;
        }
        if let Some(Some(i)) = mine {
            let rest: u32 = self.layers.iter().enumerate().filter(|(n, _)| *n != i).map(|(_, l)| u32::from(l.1[at])).sum();
            let a = f32::from(self.layers[i].1[at]);
            self.layers[i].1[at] = ((a + (255.0 - a) * by).round() as u32).min(255_u32.saturating_sub(rest)) as u8;
        }
        true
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

    /// What the CK does before it writes a landscape: layers that are hardly there go away, and the texture there is most
    /// of becomes the base.
    pub fn tidy(&mut self) {
        self.layers.retain(|l| weight(&l.1) / QUAD as f32 >= 0.001);
        // Summed like this, in f32, the last steps come out the same as in the CK.
        let bare: Vec<f32> = (0..QUAD).map(|i| (1.0 - self.layers.iter().map(|l| f32::from(l.1[i]) / 255.0).sum::<f32>()).max(0.0)).collect();
        let (mut best, mut most) = (None, bare.iter().sum::<f32>());
        for (i, l) in self.layers.iter().enumerate() {
            let w = weight(&l.1);
            if w > most {
                (best, most) = (Some(i), w);
            }
        }
        if let Some(i) = best {
            let l = &mut self.layers[i];
            std::mem::swap(&mut l.0, &mut self.base);
            l.1 = bare.iter().map(|v| (v * 255.0) as u8).collect();
        }
    }
}

fn weight(v: &[u8]) -> f32 {
    v.iter().map(|a| f32::from(*a) / 255.0).sum()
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
        // Layers that are less than one whole point make room for a new one; the others do not.
        for t in 10..20 {
            q.add(t, 0, 0.1);
        }
        assert!(q.layers.len() < LAYERS);
        let mut q = Quad { base: 1, layers: Vec::new() };
        for t in 10..20 {
            (0..QUAD).for_each(|i| { q.add(t, i, 0.1); });
        }
        assert_eq!((q.layers.len(), q.layers[4].0), (LAYERS, 14));
    }

    #[test]
    fn cover() {
        let mut q = Quad { base: 1, layers: Vec::new() };
        assert!(q.cover(2, 5, 0.5) && q.cover(3, 5, 0.5));
        assert_eq!((q.layers[0].1[5], q.layers[1].1[5]), (64, 128));
        // Fully: nothing else is left at the point, under it either.
        assert!(q.cover(2, 5, 1.0));
        assert_eq!((q.layers[0].1[5], q.layers[1].1[5]), (255, 0));
        assert!(q.cover(1, 5, 1.0));
        assert_eq!((q.layers[0].1[5], q.layers[1].1[5]), (0, 0));
        assert!(!q.cover(4, 5, 0.0));
    }

    #[test]
    fn tidy() {
        let mut q = Quad { base: 1, layers: vec![(2, vec![0; QUAD]), (3, vec![51; QUAD])] };
        q.layers[0].1[7] = 60;
        q.tidy();
        assert_eq!((q.base, q.layers.len()), (1, 1), "hardly there");
        q.layers.push((4, vec![153; QUAD]));
        q.tidy();
        // 4 is the most of it: the old base takes its place with what was left of it.
        assert_eq!((q.base, q.layers[0].0, q.layers[1].0, q.layers[1].1[0]), (4, 3, 1, 50));
    }
}
