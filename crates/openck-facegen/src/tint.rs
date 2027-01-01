//! FaceTint: NPC and race tint layers, baking into an image, writing DDS, comparing with a finished file
//! (docs/formats/facegen.md#facetint).

use std::collections::HashMap;
use std::sync::Arc;

use openck_data::DataFs;
use openck_lang::tr;
use openck_mesh::dds::{Dds, Format, Image};
use openck_esp::{Field, Record};
use openck_plugins::{GlobalId, PluginSet};

use crate::check::{File, path_of};
use crate::head::{find, form, text, u32_at};

/// Image side: 512, as in the CK.
pub const SIZE: u32 = 512;

/// The color before the first layer is gray 0.5 (docs/formats/facegen.md#facetint).
const BASE: f64 = 127.5;

/// How much the average color of a 4 × 4 block may differ from the finished file. BC3 losses in game files are
/// up to 16.
pub const BLOCK_TOLERANCE: f32 = 24.0;

#[derive(Debug, thiserror::Error)]
pub enum TintError {
    #[error("{}", tr!("form {_0} is not in the loaded plugins or is not an NPC_", "формы {_0} нет в наборе или это не NPC_"))]
    NotNpc(GlobalId),
    #[error("{}", tr!("NPC {_0} has no race", "у NPC {_0} нет расы"))]
    NoRace(GlobalId),
    #[error("{}", tr!("no mask {_0}", "маски {_0} нет"))]
    MaskMissing(String),
    #[error("{}", tr!("mask {path}: {source}", "маска {path}: {source}"))]
    Mask {
        path: String,
        source: openck_mesh::dds::Error,
    },
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Data(#[from] openck_data::Error),
    #[error("{}", tr!("image size {_0} × {_1} does not fit", "размер картинки {_0} × {_1} не подходит"))]
    Size(u32, u32),
}

/// A race tint layer.
#[derive(Clone, Debug, PartialEq)]
pub struct RaceLayer {
    /// Layer number (TINI); the NPC finds the layer by it.
    pub index: u16,
    /// Mask, path from `textures`.
    pub mask: String,
    /// Mask kind (TINP): 6 is skin tone.
    pub kind: Option<u16>,
    /// Default color (TIND).
    pub default: Option<GlobalId>,
    /// Variants: color and opacity.
    pub presets: Vec<(GlobalId, f32)>,
}

/// Race layers for a sex, in record order.
pub fn race_layers(
    set: &PluginSet,
    p: usize,
    rec: &Record,
    female: bool,
) -> openck_esp::Result<Vec<RaceLayer>> {
    let mut out: Vec<RaceLayer> = Vec::new();
    // MNAM and FNAM appear elsewhere in RACE too; the head data starts at NAM0.
    let mut head = false;
    let mut mine = !female;
    for f in &rec.fields()? {
        let b = &f.data[..];
        let u16_at = || Some(u16::from_le_bytes(b.get(..2)?.try_into().unwrap()));
        match &f.sig.0 {
            b"NAM0" => head = true,
            b"MNAM" if head => mine = !female,
            b"FNAM" if head => mine = female,
            _ if !head || !mine => {}
            b"TINI" => out.extend(u16_at().map(|index| RaceLayer {
                index,
                mask: String::new(),
                kind: None,
                default: None,
                presets: Vec::new(),
            })),
            sig => {
                let Some(l) = out.last_mut() else {
                    continue;
                };
                match sig {
                    b"TINT" => l.mask = text(b),
                    b"TINP" => l.kind = u16_at(),
                    b"TIND" => l.default = form(set, p, b),
                    b"TINC" => l.presets.extend(form(set, p, b).map(|c| (c, 0.0))),
                    b"TINV" => {
                        if let (Some(x), Some(v)) = (l.presets.last_mut(), u32_at(b, 0)) {
                            x.1 = f32::from_bits(v);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(out)
}

/// A layer that goes onto the face.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub index: u16,
    pub mask: String,
    pub color: [u8; 3],
    /// 0…1.
    pub opacity: f32,
    /// The NPC has no such layer; the race default color is used.
    pub from_race: bool,
}

/// CLFM color.
fn color_form(set: &PluginSet, id: GlobalId) -> Option<[u8; 3]> {
    let (_, r) = set.winner(id).filter(|(_, r)| r.sig().0 == *b"CLFM")?;
    find(&r.fields().ok()?, b"CNAM")?.get(..3)?.try_into().ok()
}

/// Colors and opacity of NPC layers by layer number.
fn npc_layers(f: &[Field]) -> HashMap<u16, ([u8; 3], f32)> {
    let mut out = HashMap::new();
    let mut index = None;
    let mut color = [0; 3];
    for x in f {
        match &x.sig.0 {
            b"TINI" => {
                index = x.data.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]));
                color = [0; 3];
            }
            b"TINC" => {
                if let Some(c) = x.data.get(..3) {
                    color = c.try_into().unwrap();
                }
            }
            b"TINV" => {
                if let (Some(i), Some(v)) = (index, u32_at(&x.data, 0)) {
                    out.insert(i, (color, v as f32 / 100.0));
                }
            }
            _ => {}
        }
    }
    out
}

/// NPC layers in blending order (race order). A layer without an NPC entry takes the race default color and
/// the opacity of the variant with that color. Invisible layers are skipped.
pub fn layers(set: &PluginSet, id: GlobalId) -> Result<Vec<Layer>, TintError> {
    let mut all = every_layer(set, id)?;
    all.retain(|(_, l)| l.opacity > 0.0 && l.opacity.is_finite() && !l.mask.is_empty());
    Ok(all.into_iter().map(|(_, l)| Layer { opacity: l.opacity.min(1.0), ..l }).collect())
}

/// The mask kind of skin tone.
const SKIN_TONE: u16 = 6;

/// The colour of the body (`QNAM`): the layer of skin tone over grey, in whole 255ths (from the CK code, «Update NPC Body
/// Tint Colors»). Grey if there is no such layer.
pub fn body_tint(set: &PluginSet, id: GlobalId) -> Result<[f32; 3], TintError> {
    let all = every_layer(set, id)?;
    let Some((_, l)) = all.iter().find(|(kind, _)| *kind == Some(SKIN_TONE)) else { return Ok([128.0 / 255.0; 3]) };
    let rest = (1.0 - l.opacity.max(0.0)) * 0.5;
    Ok(l.color.map(|c| ((f32::from(c) / 255.0 * l.opacity + rest) * 255.0).trunc().clamp(0.0, 255.0) / 255.0))
}

/// All the layers of the race with the mask kinds, invisible ones too.
fn every_layer(set: &PluginSet, id: GlobalId) -> Result<Vec<(Option<u16>, Layer)>, TintError> {
    let (p, rec) = set
        .winner(id)
        .filter(|(_, r)| r.sig().0 == *b"NPC_")
        .ok_or(TintError::NotNpc(id))?;
    let f = rec.fields()?;
    let female = find(&f, b"ACBS")
        .and_then(|b| u32_at(b, 0))
        .is_some_and(|x| x & 1 != 0);
    let (rp, race) = find(&f, b"RNAM")
        .and_then(|b| form(set, p, b))
        .and_then(|r| set.winner(r))
        .filter(|(_, r)| r.sig().0 == *b"RACE")
        .ok_or(TintError::NoRace(id))?;
    let own = npc_layers(&f);
    let mut out = Vec::new();
    for l in race_layers(set, rp, race, female)? {
        let (color, opacity) = match own.get(&l.index) {
            Some(x) => *x,
            None => {
                let default = l.default.and_then(|d| {
                    let v = l.presets.iter().find(|x| x.0 == d)?.1;
                    Some((color_form(set, d)?, v))
                });
                let Some(x) = default else {
                    continue;
                };
                x
            }
        };
        out.push((l.kind, Layer { index: l.index, mask: l.mask, color, opacity, from_race: !own.contains_key(&l.index) }));
    }
    Ok(out)
}

/// Mask: red channel, 0…1, row by row.
type Mask = Arc<Vec<f32>>;

/// Bakes FaceTint; masks are cached.
pub struct Baker<'a> {
    set: &'a PluginSet,
    fs: &'a DataFs,
    masks: HashMap<String, Mask>,
}

/// The image's red channel at size `SIZE`: its own size as is, another size bilinearly.
fn red(img: &Image) -> Vec<f32> {
    let (w, h) = (img.width, img.height);
    let at = |x: u32, y: u32| img.rgba[((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize] as f32;
    let mut v = Vec::with_capacity((SIZE * SIZE) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let value = if (w, h) == (SIZE, SIZE) {
                at(x, y)
            } else {
                let sx = ((x as f32 + 0.5) * w as f32 / SIZE as f32 - 0.5).max(0.0);
                let sy = ((y as f32 + 0.5) * h as f32 / SIZE as f32 - 0.5).max(0.0);
                let (x0, y0) = (sx as u32, sy as u32);
                let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
                let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1, y0) * fx;
                let bottom = at(x0, y0 + 1) * (1.0 - fx) + at(x0 + 1, y0 + 1) * fx;
                top * (1.0 - fy) + bottom * fy
            };
            v.push(value / 255.0);
        }
    }
    v
}

impl<'a> Baker<'a> {
    pub fn new(set: &'a PluginSet, fs: &'a DataFs) -> Self {
        Baker {
            set,
            fs,
            masks: HashMap::new(),
        }
    }

    fn mask(&mut self, path: &str) -> Result<Mask, TintError> {
        let key = path.to_lowercase();
        if let Some(m) = self.masks.get(&key) {
            return Ok(m.clone());
        }
        let b = self.fs.read(&format!("textures/{path}"))?;
        let b = b.ok_or_else(|| TintError::MaskMissing(path.to_string()))?;
        let img = Dds::parse(&b)
            .and_then(|d| d.decode(&b, 0, 0))
            .map_err(|source| TintError::Mask {
                path: path.to_string(),
                source,
            })?;
        let m = Arc::new(red(&img));
        self.masks.insert(key, m.clone());
        Ok(m)
    }

    /// FaceTint image of an NPC from the winning record.
    pub fn bake(&mut self, id: GlobalId) -> Result<Image, TintError> {
        let layers = layers(self.set, id)?;
        let masks = layers
            .iter()
            .map(|l| Ok((self.mask(&l.mask)?, l.color, l.opacity)))
            .collect::<Result<Vec<_>, TintError>>()?;
        Ok(blend(&masks))
    }

    /// The finished FaceTint does not match the record: the largest difference of a 4 × 4 block average color.
    /// `None` means the difference is at most [`BLOCK_TOLERANCE`] or there is no file.
    pub fn mismatch(&mut self, id: GlobalId) -> Result<Option<f32>, TintError> {
        let Some(path) = path_of(self.set, id, File::Tint) else {
            return Ok(None);
        };
        let Some(b) = self.fs.read(&path)? else {
            return Ok(None);
        };
        let file = Dds::parse(&b)
            .and_then(|d| d.decode(&b, 0, 0))
            .map_err(|source| TintError::Mask { path, source })?;
        let d = difference(&self.bake(id)?, &file)?;
        Ok((d > BLOCK_TOLERANCE).then_some(d))
    }
}

/// The color as the CK writes it: cut down to a 4096th, then rounded (docs/formats/facegen.md#facetint).
fn byte(x: f64) -> u8 {
    // The sum may be slightly less than a whole number of steps.
    let steps = (x * 4096.0 / 255.0 + 1e-6).floor();
    (steps * 255.0 / 4096.0 + 0.5) as u8
}

/// Blend layers in order.
pub(crate) fn blend(layers: &[(Mask, [u8; 3], f32)]) -> Image {
    let n = (SIZE * SIZE) as usize;
    let mut rgba = Vec::with_capacity(n * 4);
    for i in 0..n {
        let mut p = [BASE; 3];
        for (mask, color, opacity) in layers {
            let w = f64::from(mask[i]) * f64::from(*opacity);
            if w > 0.0 {
                for (p, c) in p.iter_mut().zip(color) {
                    *p = *p * (1.0 - w) + f64::from(*c) * w;
                }
            }
        }
        rgba.extend(p.map(byte));
        rgba.push(255);
    }
    Image {
        width: SIZE,
        height: SIZE,
        rgba,
    }
}

/// The largest difference of 4 × 4 block average colors of our image. An image of another size (an optimizer
/// may have upscaled it) is compared by the same fractions.
pub fn difference(ours: &Image, file: &Image) -> Result<f32, TintError> {
    let cells = ours.width / 4;
    let ok = |i: &Image| i.width == i.height && i.width >= cells && i.width.is_multiple_of(cells);
    if !ok(ours) || !ok(file) {
        return Err(TintError::Size(file.width, file.height));
    }
    let means = |img: &Image| -> Vec<[f32; 3]> {
        let k = img.width / cells;
        let mut v = vec![[0f32; 3]; (cells * cells) as usize];
        for y in 0..img.height {
            for x in 0..img.width {
                let p = img.pixel(x, y);
                let cell = &mut v[(y / k * cells + x / k) as usize];
                for (c, x) in cell.iter_mut().zip(p) {
                    *c += x as f32;
                }
            }
        }
        let n = (k * k) as f32;
        v.into_iter().map(|c| c.map(|x| x / n)).collect()
    };
    let (a, b) = (means(ours), means(file));
    let pairs = a.iter().flatten().zip(b.iter().flatten());
    Ok(pairs.fold(0.0, |m, (x, y)| m.max((x - y).abs())))
}

/// Uncompressed DDS (RGBA, one mip) with the same header as a FaceTint from the CK.
pub fn to_dds(img: &Image) -> Vec<u8> {
    let mut h = [0u32; 31];
    h[0] = 124;
    h[1] = 0x2_100F; // dimensions, format, mip count, row pitch
    h[2] = img.height;
    h[3] = img.width;
    h[4] = img.width * 4;
    h[5] = 1;
    h[6] = 1;
    h[18] = 32;
    h[19] = 0x41; // RGB with alpha
    h[21] = 32;
    h[22] = 0xFF;
    h[23] = 0xFF00;
    h[24] = 0xFF_0000;
    h[25] = 0xFF00_0000;
    h[26] = 0x1000;
    let mut b = b"DDS ".to_vec();
    for x in h {
        b.extend(x.to_le_bytes());
    }
    b.extend(&img.rgba);
    b
}

/// Whether this is uncompressed RGBA8 as the CK writes it (other formats come from optimizers and the archiver).
pub fn is_raw(d: &Dds) -> bool {
    matches!(d.format, Format::Uncompressed { bits: 32 })
}
