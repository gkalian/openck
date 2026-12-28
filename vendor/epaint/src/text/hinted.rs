//! OpenCK: glyphs fitted to the pixels by the TrueType instructions of the font, then smoothed: the stems are whole pixels
//! wide, as in the dialogs of Windows. epaint itself draws the bare outlines, which are blurred at the sizes of an interface.

use std::sync::Arc;

use ab_glyph_rasterizer::{Point, Rasterizer, point};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, Target};
use skrifa::{FontRef, GlyphId, MetadataProvider as _};

use super::FontData;

pub struct Hinted {
    data: Arc<FontData>,
    instance: HintingInstance,
    ppem: f32,
}

/// Coverage row by row; the place is in pixels from the origin on the baseline, y down.
pub struct Glyph {
    pub left: i32,
    pub top: i32,
    pub size: (usize, usize),
    pub coverage: Vec<f32>,
    pub advance: f32,
}

#[derive(Clone, Copy)]
enum Line {
    To(Point, Point),
    Quad(Point, Point, Point),
    Cubic(Point, Point, Point, Point),
}

#[derive(Default)]
struct Pen {
    lines: Vec<Line>,
    start: Point,
    at: Point,
    /// left, top, right, bottom
    bounds: Option<[f32; 4]>,
}

impl Pen {
    fn point(&mut self, x: f32, y: f32) -> Point {
        let b = self.bounds.get_or_insert([x, -y, x, -y]);
        *b = [b[0].min(x), b[1].min(-y), b[2].max(x), b[3].max(-y)];
        point(x, -y)
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.point(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.lines.push(Line::To(self.at, p));
        self.at = p;
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (c, p) = (self.point(cx, cy), self.point(x, y));
        self.lines.push(Line::Quad(self.at, c, p));
        self.at = p;
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b, p) = (self.point(ax, ay), self.point(bx, by), self.point(x, y));
        self.lines.push(Line::Cubic(self.at, a, b, p));
        self.at = p;
    }

    fn close(&mut self) {
        if self.at != self.start {
            self.lines.push(Line::To(self.at, self.start));
            self.at = self.start;
        }
    }
}

impl Hinted {
    /// `None` if the font has no instructions or they fail: it is drawn as other fonts then.
    pub fn new(data: Arc<FontData>, ppem: f32) -> Option<Self> {
        let font = FontRef::from_index(&data.font, data.index).ok()?;
        // The full fitting, sideways too: with that of smoothed text only the horizontal strokes are sharp.
        let options = HintingOptions { engine: Engine::Interpreter, target: Target::Mono };
        let instance = HintingInstance::new(&font.outline_glyphs(), Size::new(ppem), LocationRef::default(), options).ok()?;
        Some(Self { data, instance, ppem })
    }

    pub fn glyph(&self, id: u16) -> Option<Glyph> {
        let font = FontRef::from_index(&self.data.font, self.data.index).ok()?;
        let id = GlyphId::from(id);
        let mut pen = Pen::default();
        let metrics = font.outline_glyphs().get(id)?.draw(DrawSettings::hinted(&self.instance, false), &mut pen).ok()?;
        let plain = || font.glyph_metrics(Size::new(self.ppem), LocationRef::default()).advance_width(id);
        let advance = metrics.advance_width.or_else(plain)?.round();
        let [l, t, r, b] = pen.bounds.unwrap_or_default();
        let (left, top) = (l.floor(), t.floor());
        let size = ((r.ceil() - left) as usize, (b.ceil() - top) as usize);
        let mut coverage = vec![0.0; size.0 * size.1];
        if !coverage.is_empty() {
            let mut to = Rasterizer::new(size.0, size.1);
            let m = |p: Point| point(p.x - left, p.y - top);
            for line in &pen.lines {
                match *line {
                    Line::To(a, b) => to.draw_line(m(a), m(b)),
                    Line::Quad(a, b, c) => to.draw_quad(m(a), m(b), m(c)),
                    Line::Cubic(a, b, c, d) => to.draw_cubic(m(a), m(b), m(c), m(d)),
                }
            }
            to.for_each_pixel(|i, v| {
                if let Some(x) = coverage.get_mut(i) {
                    *x = v.clamp(0.0, 1.0);
                }
            });
        }
        Some(Glyph { left: left as i32, top: top as i32, size, coverage, advance })
    }
}
