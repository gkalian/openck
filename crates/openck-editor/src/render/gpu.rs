//! OpenGL objects: programs, vertex buffers, textures, the picture's framebuffer.

use std::collections::HashMap;

use eframe::glow::{self, HasContext, PixelPackData, PixelUnpackData};
use glam::{Mat4, Vec3};
use openck_lang::{pick, tr};
use openck_mesh::dds::Format;

use super::{Face, Line, TextureId};
use super::rig::Rig;
use openck_mesh::nif::play::Frame;
use super::memory::{Eye, Memory};
use super::load::{Cloud, Look, ModelData, Pixels, Played, STRIDE, TextureData, Vertex, bands, matrix, squares, stones};
use super::pick::Shape;

// GL_EXT_texture_compression_s3tc and GL_EXT_texture_filter_anisotropic.
const DXT1: u32 = 0x83F1;
const DXT3: u32 = 0x83F2;
const DXT5: u32 = 0x83F3;
const MAX_ANISOTROPY: u32 = 0x84FE;

pub struct Program {
    pub id: glow::Program,
    uniforms: HashMap<String, glow::UniformLocation>,
}

impl Program {
    pub fn new(gl: &glow::Context, vert: &str, frag: &str) -> Result<Program, String> {
        // SAFETY: GL calls on the current context; the objects are made here.
        unsafe {
            let id = gl.create_program()?;
            for (kind, text) in [(glow::VERTEX_SHADER, vert), (glow::FRAGMENT_SHADER, frag)] {
                let s = gl.create_shader(kind)?;
                gl.shader_source(s, text);
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    return Err(tr!("shader: {}", "шейдер: {}", gl.get_shader_info_log(s)));
                }
                gl.attach_shader(id, s);
                // Freed together with the program.
                gl.delete_shader(s);
            }
            gl.link_program(id);
            if !gl.get_program_link_status(id) {
                return Err(tr!("shader: {}", "шейдер: {}", gl.get_program_info_log(id)));
            }
            let mut uniforms = HashMap::new();
            for i in 0..gl.get_active_uniforms(id) {
                if let Some(u) = gl.get_active_uniform(id, i)
                    && let Some(at) = gl.get_uniform_location(id, &u.name)
                {
                    uniforms.insert(u.name, at);
                }
            }
            // Texture slot N is always on unit N.
            gl.use_program(Some(id));
            for n in 0..8 {
                gl.uniform_1_i32(uniforms.get(&format!("u_tex{n}")), n);
            }
            gl.use_program(None);
            Ok(Program { id, uniforms })
        }
    }

    /// `None` (then GL ignores the value) for a uniform this program does not have.
    pub fn at(&self, name: &str) -> Option<&glow::UniformLocation> {
        self.uniforms.get(name)
    }
}

pub struct GpuMesh {
    pub world: Mat4,
    pub center: Vec3,
    pub radius: f32,
    pub look: Look,
    pub textures: [Option<TextureId>; 8],
    /// Index count, the byte offset of the first index, the first vertex.
    pub count: i32,
    pub first: i32,
    pub base: i32,
    pub hidden: bool,
}

/// All meshes of a model in one vertex and one index buffer.
pub struct GpuModel {
    pub array: glow::VertexArray,
    buffers: [glow::Buffer; 2],
    pub meshes: Vec<GpuMesh>,
    pub triangles: usize,
    pub bounds: Option<(Vec3, Vec3)>,
    /// Names, as in [`ModelData`].
    pub names: Vec<String>,
    pub shape: Shape,
    pub bytes: usize,
    rigs: Vec<Rig>,
    /// With the look each has in the file.
    played: Vec<(Played, Look)>,
    /// The meshes that are particles, and how many vertices and indices there is room for in the mesh of each.
    stones: Vec<(Vec<Vertex>, usize, usize)>,
}

fn vertex_bytes(out: &mut Vec<u8>, v: &Vertex) {
    out.extend(v.position.iter().chain(&v.uv).flat_map(|f| f.to_le_bytes()));
    out.extend(v.normal.iter().chain(&v.along_u).chain(&v.along_v).map(|&b| b as u8));
    out.extend(v.color);
}

/// Put other vertices into a buffer from vertex `base` on; it has room for them.
fn write(gl: &glow::Context, to: glow::Buffer, base: i32, vertices: &[Vertex]) {
    let mut b = Vec::with_capacity(vertices.len() * STRIDE);
    vertices.iter().for_each(|v| vertex_bytes(&mut b, v));
    // SAFETY: a buffer of the current context; GL refuses what goes past its end.
    unsafe {
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(to));
        gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, base * STRIDE as i32, &b);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
    }
}

impl GpuModel {
    pub fn new(gl: &glow::Context, d: &ModelData) -> Result<GpuModel, String> {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        let mut meshes = Vec::with_capacity(d.meshes.len());
        for m in &d.meshes {
            meshes.push(GpuMesh {
                world: m.world,
                center: m.center,
                radius: m.radius,
                look: m.look.clone(),
                textures: [None; 8],
                count: m.indices.len() as i32 * 3,
                first: indices.len() as i32,
                base: (vertices.len() / STRIDE) as i32,
                hidden: false,
            });
            for v in &m.vertices {
                vertex_bytes(&mut vertices, v);
            }
            indices.extend(m.indices.iter().flatten().flat_map(|i| i.to_le_bytes()));
        }
        // SAFETY: GL calls on the current context; the attribute layout matches `vertex_bytes`.
        unsafe {
            let array = gl.create_vertex_array()?;
            let buffers = [gl.create_buffer()?, gl.create_buffer()?];
            gl.bind_vertex_array(Some(array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffers[0]));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &vertices, glow::STATIC_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(buffers[1]));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &indices, glow::STATIC_DRAW);
            for (at, size, ty, norm, offset) in [
                (0, 3, glow::FLOAT, false, 0),
                (1, 2, glow::FLOAT, false, 12),
                (2, 3, glow::BYTE, true, 20),
                (3, 3, glow::BYTE, true, 24),
                (4, 3, glow::BYTE, true, 28),
                (5, 4, glow::UNSIGNED_BYTE, true, 32),
            ] {
                gl.enable_vertex_attrib_array(at);
                gl.vertex_attrib_pointer_f32(at, size, ty, norm, STRIDE as i32, offset);
            }
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
            let shape = Shape::new(d);
            let bytes = vertices.len() + indices.len() + shape.bytes;
            let room = |i: usize| d.played.iter().find(|p| p.cloud == Cloud::Stones(i)).map_or((0, 0), |p| (d.meshes[p.mesh].vertices.len(), d.meshes[p.mesh].indices.len() * 3));
            let stones = d.stones.iter().enumerate().map(|(i, v)| (v.clone(), room(i).0, room(i).1)).collect();
            let played = d.played.iter().map(|p| (*p, d.meshes[p.mesh].look.clone())).collect();
            d.played.iter().for_each(|p| meshes[p.mesh].hidden = p.hidden);
            Ok(GpuModel { array, buffers, meshes, triangles: d.triangles, bounds: d.bounds, names: d.shapes.clone(), shape, bytes, rigs: d.rigs.clone(), played, stones })
        }
    }

    pub fn pose(&mut self, gl: &glow::Context, bones: &super::rig::Bones, moved: &super::rig::Moved) {
        for r in &self.rigs {
            let Some((world, vertices)) = r.posed(bones, moved) else { continue };
            let m = &mut self.meshes[r.mesh];
            m.world = world;
            let Some(vertices) = vertices else { continue };
            // The bones may have taken it far from where the file has it.
            let (lo, hi) = vertices.iter().map(|v| Vec3::from(v.position)).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
            if lo.x <= hi.x {
                (m.center, m.radius) = ((lo + hi) * 0.5, (hi - lo).length() * 0.5);
            }
            write(gl, self.buffers[0], m.base, &vertices);
        }
    }

    /// Put the meshes as they are at a moment of a sequence; the particles look at the eye.
    pub fn play(&mut self, gl: &glow::Context, f: &Frame, [right, up]: [Vec3; 2]) {
        for (p, look) in &self.played {
            let m = &mut self.meshes[p.mesh];
            m.hidden = f.hidden.contains(&p.block);
            m.look.clone_from(look);
            f.knobs.iter().filter(|k| k.0 == p.block).for_each(|k| m.look.change(k.1, k.2));
            if p.cloud != Cloud::No {
                let dots = f.dots.iter().find(|d| d.0 == p.block).map_or(&[][..], |d| &d.1);
                let (made, count) = match p.cloud {
                    Cloud::Stones(i) => {
                        let (one, room, indices) = &self.stones[i];
                        let made = stones(dots, one, *room);
                        let count = indices * made.0.len() / (*room).max(1);
                        (made, count)
                    }
                    Cloud::Ribbons => {
                        let made = bands(f.ribbons.iter().find(|r| r.0 == p.block).map_or(&[][..], |r| &r.1), false);
                        let count = made.0.len() / 4 * 6;
                        (made, count)
                    }
                    Cloud::Lightning => {
                        let made = bands(f.bolts.iter().find(|r| r.0 == p.block).map_or(&[][..], |r| &r.1), true);
                        let count = made.0.len() / 4 * 6;
                        (made, count)
                    }
                    _ => {
                        let made = squares(dots, right, up);
                        let count = made.0.len() / 4 * 6;
                        (made, count)
                    }
                };
                let (vertices, center, radius) = made;
                (m.center, m.radius, m.count) = (center, radius, count as i32);
                m.hidden |= vertices.is_empty();
                write(gl, self.buffers[0], m.base, &vertices);
                continue;
            }
            // Skinned ones go with their bones.
            if let Some(t) = f.places.get(&p.block).filter(|_| !self.rigs.iter().any(|r| r.mesh == p.mesh)) {
                m.world = matrix(t);
            }
        }
        if !self.rigs.is_empty() {
            let bones = f.names.iter().map(|(n, t)| (n.clone(), matrix(t))).collect();
            self.pose(gl, &bones, &Default::default());
        }
    }

    pub fn delete(&self, gl: &glow::Context) {
        // SAFETY: the objects were made by this context and are not used after this.
        unsafe {
            gl.delete_vertex_array(self.array);
            for b in self.buffers {
                gl.delete_buffer(b);
            }
        }
    }
}

/// Places of one model drawn many times at once.
pub struct GpuCrowd {
    buffer: glow::Buffer,
    pub count: i32,
    pub bytes: usize,
}

impl GpuCrowd {
    /// `places` are matrices by columns; the last part of the first one is the shade.
    pub fn new(gl: &glow::Context, places: &[[f32; 16]]) -> Result<GpuCrowd, String> {
        let bytes: Vec<u8> = places.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
        // SAFETY: a new buffer of the current context.
        unsafe {
            let buffer = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            Ok(GpuCrowd { buffer, count: places.len() as i32, bytes: bytes.len() })
        }
    }

    /// Give the places to the bound vertex array, or take them away.
    ///
    /// SAFETY: the context is current, the array of a model is bound.
    pub unsafe fn bind(&self, gl: &glow::Context, on: bool) {
        unsafe {
            if on {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.buffer));
            }
            for column in 0..4 {
                let at = 6 + column;
                if on {
                    gl.enable_vertex_attrib_array(at);
                    gl.vertex_attrib_pointer_f32(at, 4, glow::FLOAT, false, 64, 16 * column as i32);
                    gl.vertex_attrib_divisor(at, 1);
                } else {
                    gl.disable_vertex_attrib_array(at);
                }
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
        }
    }

    pub fn delete(&self, gl: &glow::Context) {
        // SAFETY: the buffer was made by this context and is not used after this.
        unsafe { gl.delete_buffer(self.buffer) };
    }
}

/// A buffer of lines filled anew for every picture.
pub struct GpuLines {
    array: glow::VertexArray,
    buffer: glow::Buffer,
}

impl GpuLines {
    pub fn new(gl: &glow::Context) -> Result<GpuLines, String> {
        // SAFETY: GL calls on the current context; the layout matches `draw`.
        unsafe {
            let (array, buffer) = (gl.create_vertex_array()?, gl.create_buffer()?);
            gl.bind_vertex_array(Some(array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 16, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 4, glow::UNSIGNED_BYTE, true, 16, 12);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            Ok(GpuLines { array, buffer })
        }
    }

    /// SAFETY: the context is current, the program of the lines is in use.
    pub unsafe fn draw(&self, gl: &glow::Context, lines: &[Line]) {
        unsafe { self.draw_as(gl, glow::LINES, lines.iter().map(|l| ([l.a, l.b], l.color))) }
    }

    /// SAFETY: as for `draw`.
    pub unsafe fn draw_faces(&self, gl: &glow::Context, faces: &[Face]) {
        unsafe { self.draw_as(gl, glow::TRIANGLES, faces.iter().map(|f| (f.points, f.color))) }
    }

    /// SAFETY: as for `draw`.
    unsafe fn draw_as<const N: usize>(&self, gl: &glow::Context, mode: u32, all: impl Iterator<Item = ([Vec3; N], [u8; 4])>) {
        let mut b = Vec::new();
        for (points, color) in all {
            for p in points {
                b.extend(p.to_array().iter().flat_map(|f| f.to_le_bytes()));
                b.extend(color);
            }
        }
        unsafe {
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.buffer));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &b, glow::STREAM_DRAW);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.draw_arrays(mode, 0, (b.len() / 16) as i32);
        }
    }
}

/// The scene seen from the sun: only how far everything is.
pub struct Shade {
    frame: glow::Framebuffer,
    pub texture: glow::Texture,
}

impl Shade {
    /// Points on a side.
    const SIDE: i32 = 2048;

    pub fn new(gl: &glow::Context) -> Result<Shade, String> {
        // SAFETY: GL calls on the current context; the objects are made here.
        unsafe {
            let (frame, texture) = (gl.create_framebuffer()?, gl.create_texture()?);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, DEPTH as i32, Self::SIDE, Self::SIDE, 0, glow::DEPTH_COMPONENT, glow::FLOAT, PixelUnpackData::Slice(None));
            for (k, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_COMPARE_MODE, glow::COMPARE_REF_TO_TEXTURE),
                (glow::TEXTURE_COMPARE_FUNC, glow::LEQUAL),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::TEXTURE_2D, Some(texture), 0);
            gl.draw_buffer(glow::NONE);
            gl.read_buffer(glow::NONE);
            let ok = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if ok != glow::FRAMEBUFFER_COMPLETE {
                return Err(tr!("the shadow frame was not created: {ok:#x}", "кадр теней не создан: {ok:#x}"));
            }
            Ok(Shade { frame, texture })
        }
    }

    /// Take the meshes that throw shadows.
    ///
    /// SAFETY: the context is current.
    pub unsafe fn begin(&self, gl: &glow::Context) {
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.frame));
            gl.viewport(0, 0, Self::SIDE, Self::SIDE);
            for cap in [glow::SCISSOR_TEST, glow::STENCIL_TEST, glow::BLEND] {
                gl.disable(cap);
            }
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            gl.depth_func(glow::LEQUAL);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.enable(glow::POLYGON_OFFSET_FILL);
            gl.polygon_offset(1.5, 4.0);
        }
    }
}

pub struct GpuTexture {
    pub id: glow::Texture,
    pub cube: bool,
    /// BC5: only X and Y of a normal.
    pub two_channels: bool,
    pub bytes: usize,
}

impl GpuTexture {
    pub fn new(gl: &glow::Context, d: &TextureData) -> Result<GpuTexture, String> {
        let cube = d.faces == 6;
        let bind = if cube { glow::TEXTURE_CUBE_MAP } else { glow::TEXTURE_2D };
        let block = match d.pixels {
            Pixels::Rgba => None,
            Pixels::Block(f) => Some(match f {
                Format::Bc1 => DXT1,
                Format::Bc2 => DXT3,
                Format::Bc3 => DXT5,
                Format::Bc4 => glow::COMPRESSED_RED_RGTC1,
                Format::Bc5 => glow::COMPRESSED_RG_RGTC2,
                Format::Bc7 => glow::COMPRESSED_RGBA_BPTC_UNORM,
                Format::Bc6h | Format::Uncompressed { .. } => return Err(pick("the format is not for a graphics card",
                    "формат не для видеокарты").into()),
            }),
        };
        // SAFETY: GL calls on the current context; the loader gives every level at its full size
        // (`Format::level_size`, the decoded image).
        unsafe {
            let id = gl.create_texture()?;
            gl.bind_texture(bind, Some(id));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            for (i, data) in d.levels.iter().enumerate() {
                let (face, mip) = (i / d.mips(), i % d.mips());
                let to = if cube { glow::TEXTURE_CUBE_MAP_POSITIVE_X + face as u32 } else { glow::TEXTURE_2D };
                let (w, h) = ((d.width >> mip).max(1) as i32, (d.height >> mip).max(1) as i32);
                let level = mip as i32;
                match block {
                    Some(f) => gl.compressed_tex_image_2d(to, level, f as i32, w, h, 0, data.len() as i32, data),
                    None => {
                        let px = PixelUnpackData::Slice(Some(data));
                        gl.tex_image_2d(to, level, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, px);
                    }
                }
            }
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.tex_parameter_i32(bind, glow::TEXTURE_MAX_LEVEL, d.mips() as i32 - 1);
            if matches!(d.pixels, Pixels::Block(Format::Bc4)) {
                for c in [glow::TEXTURE_SWIZZLE_G, glow::TEXTURE_SWIZZLE_B] {
                    gl.tex_parameter_i32(bind, c, glow::RED as i32);
                }
            }
            gl.bind_texture(bind, None);
            Ok(GpuTexture { id, cube, two_channels: matches!(d.pixels, Pixels::Block(Format::Bc5)), bytes: d.bytes })
        }
    }

    pub fn delete(&self, gl: &glow::Context) {
        // SAFETY: the texture was made by this context and is not used after this.
        unsafe { gl.delete_texture(self.id) }
    }
}

/// A 1×1 texture.
pub fn solid(gl: &glow::Context, rgba: [u8; 4]) -> Result<glow::Texture, String> {
    let d = TextureData { width: 1, height: 1, pixels: Pixels::Rgba, faces: 1, levels: vec![rgba.to_vec()], bytes: 4 };
    Ok(GpuTexture::new(gl, &d)?.id)
}

/// Samplers by texture clamp mode: 0 clamps S and T, 1 S only, 2 T only, 3 none.
pub fn samplers(gl: &glow::Context) -> Result<[glow::Sampler; 4], String> {
    let sharp = ["GL_EXT_texture_filter_anisotropic", "GL_ARB_texture_filter_anisotropic"];
    let sharp = sharp.iter().any(|e| gl.supported_extensions().contains(*e));
    // SAFETY: GL calls on the current context.
    let one = |s: u32, t: u32| unsafe {
        let id = gl.create_sampler()?;
        gl.sampler_parameter_i32(id, glow::TEXTURE_WRAP_S, s as i32);
        gl.sampler_parameter_i32(id, glow::TEXTURE_WRAP_T, t as i32);
        gl.sampler_parameter_i32(id, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
        gl.sampler_parameter_i32(id, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        if sharp {
            gl.sampler_parameter_f32(id, MAX_ANISOTROPY, 8.0);
        }
        Ok::<_, String>(id)
    };
    let (c, r) = (glow::CLAMP_TO_EDGE, glow::REPEAT);
    Ok([one(c, c)?, one(c, r)?, one(r, c)?, one(r, r)?])
}

/// NiAlphaProperty blend mode (the low 4 bits).
pub fn blend_factor(mode: u16) -> u32 {
    match mode & 15 {
        1 => glow::ZERO,
        2 => glow::SRC_COLOR,
        3 => glow::ONE_MINUS_SRC_COLOR,
        4 => glow::DST_COLOR,
        5 => glow::ONE_MINUS_DST_COLOR,
        6 => glow::SRC_ALPHA,
        7 => glow::ONE_MINUS_SRC_ALPHA,
        8 => glow::DST_ALPHA,
        9 => glow::ONE_MINUS_DST_ALPHA,
        10 => glow::SRC_ALPHA_SATURATE,
        _ => glow::ONE,
    }
}

/// The finished picture's format. Colours are kept as they are shown (FRAMEBUFFER_SRGB is off); the format is sRGB
/// because egui turns what it samples from textures back from linear.
const PICTURE: u32 = glow::SRGB8_ALPHA8;
/// The scene's: a sunlit place may be brighter than white.
const SCENE: u32 = glow::RGBA16F;
const DEPTH: u32 = glow::DEPTH_COMPONENT32F;
/// How many times smaller the picture of the bloom is, as a level of the scene's texture.
const BLOOM_LEVEL: i32 = 2;

/// A window's picture: a multisampled framebuffer and the texture it is resolved into.
pub struct Target {
    size: [u32; 2],
    samples: i32,
    /// Drawn into, then the one holding `texture`.
    frames: [glow::Framebuffer; 2],
    /// Colour and depth.
    buffers: [glow::Renderbuffer; 2],
    /// The same object for the target's whole life: egui knows it by id.
    pub texture: glow::Texture,
    /// The scene resolved, with all its levels: the last one is its mean colour. Its framebuffer has the depth too.
    plain: glow::Texture,
    depth: glow::Texture,
    resolved: glow::Framebuffer,
    /// Where the haze moves the picture, drawn over the depth of the scene, and the scene moved.
    haze: [(glow::Texture, glow::Framebuffer); 2],
    /// What shines, blurred along one axis and then along the other.
    bloom: [(glow::Texture, glow::Framebuffer); 2],
    /// A draw without vertices needs one too.
    empty: glow::VertexArray,
    pub memory: Memory,
}

impl Target {
    pub fn new(gl: &glow::Context) -> Result<Target, String> {
        // SAFETY: GL calls on the current context.
        unsafe {
            Ok(Target {
                size: [0, 0],
                samples: gl.get_parameter_i32(glow::MAX_SAMPLES).clamp(0, 4),
                frames: [gl.create_framebuffer()?, gl.create_framebuffer()?],
                buffers: [gl.create_renderbuffer()?, gl.create_renderbuffer()?],
                texture: gl.create_texture()?,
                plain: gl.create_texture()?,
                depth: gl.create_texture()?,
                resolved: gl.create_framebuffer()?,
                haze: [(gl.create_texture()?, gl.create_framebuffer()?), (gl.create_texture()?, gl.create_framebuffer()?)],
                bloom: [(gl.create_texture()?, gl.create_framebuffer()?), (gl.create_texture()?, gl.create_framebuffer()?)],
                empty: gl.create_vertex_array()?,
                memory: Memory::default(),
            })
        }
    }

    pub fn resize(&mut self, gl: &glow::Context, size: [u32; 2]) -> Result<(), String> {
        let size = size.map(|s| s.clamp(1, 8192));
        if size == self.size {
            return Ok(());
        }
        let [w, h] = size.map(|s| s as i32);
        // SAFETY: GL calls on the current context with this target's objects.
        unsafe {
            let [bw, bh] = [w, h].map(|x| (x >> BLOOM_LEVEL).max(1));
            let mut all = vec![
                (self.texture, PICTURE, glow::RGBA, glow::UNSIGNED_BYTE, glow::LINEAR, [w, h]),
                (self.plain, SCENE, glow::RGBA, glow::HALF_FLOAT, glow::LINEAR_MIPMAP_LINEAR, [w, h]),
                (self.depth, DEPTH, glow::DEPTH_COMPONENT, glow::FLOAT, glow::NEAREST, [w, h]),
                (self.haze[0].0, glow::RGBA16, glow::RGBA, glow::UNSIGNED_SHORT, glow::LINEAR, [w, h]),
                (self.haze[1].0, SCENE, glow::RGBA, glow::HALF_FLOAT, glow::LINEAR, [w, h]),
            ];
            all.extend(self.bloom.iter().map(|b| (b.0, SCENE, glow::RGBA, glow::HALF_FLOAT, glow::LINEAR, [bw, bh])));
            for (t, inner, format, kind, min, [w, h]) in all {
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, inner as i32, w, h, 0, format, kind, PixelUnpackData::Slice(None));
                for (k, v) in [
                    (glow::TEXTURE_MIN_FILTER, min),
                    (glow::TEXTURE_MAG_FILTER, if min == glow::NEAREST { min } else { glow::LINEAR }),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
                }
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            for (b, f) in self.buffers.iter().zip([SCENE, DEPTH]) {
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(*b));
                gl.renderbuffer_storage_multisample(glow::RENDERBUFFER, self.samples, f, w, h);
            }
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.frames[0]));
            for (b, at) in self.buffers.iter().zip([glow::COLOR_ATTACHMENT0, glow::DEPTH_ATTACHMENT]) {
                gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, at, glow::RENDERBUFFER, Some(*b));
            }
            let mut ok = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            let mut frames = vec![(self.frames[1], self.texture, None), (self.resolved, self.plain, Some(self.depth)), (self.haze[0].1, self.haze[0].0, Some(self.depth))];
            frames.extend([self.haze[1], self.bloom[0], self.bloom[1]].map(|(t, f)| (f, t, None)));
            for (frame, color, depth) in frames {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(color), 0);
                if depth.is_some() {
                    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::TEXTURE_2D, depth, 0);
                }
                if ok == glow::FRAMEBUFFER_COMPLETE {
                    ok = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                }
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if ok != glow::FRAMEBUFFER_COMPLETE {
                return Err(tr!("the frame {w}×{h} was not created: {ok:#x}", "кадр {w}×{h} не создан: {ok:#x}"));
            }
        }
        self.size = size;
        Ok(())
    }

    /// Bind and clear. The alpha stays 1 while drawing: egui shows the picture as an opaque image.
    ///
    /// SAFETY: the context is current and `resize` succeeded.
    pub unsafe fn begin(&self, gl: &glow::Context, background: [f32; 3]) {
        let [r, g, b] = background;
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.frames[0]));
            gl.viewport(0, 0, self.size[0] as i32, self.size[1] as i32);
            for cap in [glow::SCISSOR_TEST, glow::STENCIL_TEST, glow::BLEND, glow::FRAMEBUFFER_SRGB] {
                gl.disable(cap);
            }
            gl.enable(glow::MULTISAMPLE);
            gl.color_mask(true, true, true, true);
            gl.depth_mask(true);
            gl.clear_color(r, g, b, 1.0);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.color_mask(true, true, true, false);
            gl.depth_func(glow::LEQUAL);
            gl.blend_equation(glow::FUNC_ADD);
            gl.cull_face(glow::BACK);
            gl.front_face(glow::CCW);
            // Decals lie on the surface below them.
            gl.polygon_offset(-1.0, -4.0);
        }
    }

    /// Copy how far everything drawn so far is, for the water to know its depth.
    ///
    /// SAFETY: as [`Target::begin`], between it and [`Target::end`].
    pub unsafe fn copy_depth(&self, gl: &glow::Context) -> glow::Texture {
        let [w, h] = self.size.map(|s| s as i32);
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.frames[0]));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.resolved));
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::DEPTH_BUFFER_BIT, glow::NEAREST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.frames[0]));
        }
        self.depth
    }

    /// A draw without vertices.
    pub fn nothing(&self) -> glow::VertexArray {
        self.empty
    }

    /// Resolve the scene; [`Target::over`] makes the picture of it.
    ///
    /// SAFETY: as [`Target::begin`].
    pub unsafe fn end(&self, gl: &glow::Context) {
        let [w, h] = self.size.map(|s| s as i32);
        unsafe {
            gl.color_mask(true, true, true, true);
            for cap in [glow::DEPTH_TEST, glow::CULL_FACE, glow::BLEND] {
                gl.disable(cap);
            }
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.frames[0]));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.resolved));
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT, glow::NEAREST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
    }

    /// Take the haze meshes: they are seen against the resolved depth.
    ///
    /// SAFETY: after [`Target::end`], in the same context.
    pub unsafe fn begin_haze(&self, gl: &glow::Context) {
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.haze[0].1));
            gl.viewport(0, 0, self.size[0] as i32, self.size[1] as i32);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }

    /// Bend the resolved scene by what the haze meshes left.
    ///
    /// SAFETY: after [`Target::begin_haze`], in the same context.
    pub unsafe fn refract(&self, gl: &glow::Context, p: &Program) {
        let [w, h] = self.size.map(|s| s as i32);
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.haze[1].1));
            gl.viewport(0, 0, w, h);
            gl.bind_vertex_array(Some(self.empty));
            for (unit, t) in [(1, self.haze[0].0), (0, self.plain)] {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
            }
            // The levels are made later, of the bent scene.
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, 0);
            gl.use_program(Some(p.id));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.haze[1].1));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.resolved));
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }

    /// What shines in the scene, blurred.
    ///
    /// SAFETY: as [`Target::over`], which binds the scene's texture.
    unsafe fn shine(&self, gl: &glow::Context, p: &Program, hdr: &super::Hdr) {
        let [w, h] = self.size.map(|s| (s as i32 >> BLOOM_LEVEL).max(1));
        let [radius, threshold, scale, _] = hdr.bloom;
        unsafe {
            gl.use_program(Some(p.id));
            gl.viewport(0, 0, w, h);
            // The engine has a filter for every whole radius from 1 to 7.
            gl.uniform_1_i32(p.at("u_radius"), (radius as i32).clamp(1, 7));
            for (k, (from, step)) in [(self.plain, [1.0 / w as f32, 0.0]), (self.bloom[0].0, [0.0, 1.0 / h as f32])].into_iter().enumerate() {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.bloom[k].1));
                gl.bind_texture(glow::TEXTURE_2D, Some(from));
                gl.uniform_2_f32_slice(p.at("u_step"), &step);
                gl.uniform_2_f32(p.at("u_bright"), if k == 0 { threshold } else { 0.0 }, if k == 0 { scale } else { 1.0 });
                gl.uniform_1_f32(p.at("u_level"), if k == 0 { BLOOM_LEVEL as f32 } else { 0.0 });
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
        }
    }

    /// The mean brightness of the scene.
    ///
    /// SAFETY: the scene's texture is bound and has all its levels.
    unsafe fn mean(&self, gl: &glow::Context) -> f32 {
        let last = self.size[0].max(self.size[1]).ilog2() as i32;
        let mut raw = [0u8; 16];
        unsafe {
            gl.get_tex_image(glow::TEXTURE_2D, last, glow::RGBA, glow::FLOAT, PixelPackData::Slice(Some(&mut raw)));
        }
        let of = |i: usize| f32::from_ne_bytes([raw[4 * i], raw[4 * i + 1], raw[4 * i + 2], raw[4 * i + 3]]);
        of(0) * 0.2125 + of(1) * 0.7154 + of(2) * 0.0721
    }

    /// Make the picture of the resolved scene and give the window's framebuffer back.
    ///
    /// SAFETY: after [`Target::end`], in the same context.
    pub unsafe fn over(&mut self, gl: &glow::Context, p: &Program, bloom: &Program, v: &super::View) {
        let (e, projection) = (&v.effect.unwrap_or_default(), &v.projection);
        self.memory.changes = false;
        let double = self.memory.doubled(e.blur[1], v.step);
        // The engine blurs a quarter of the picture.
        let small = e.hdr.is_some() || e.focus.is_some() || e.blur[0] > 0.0;
        let mut eye = Eye { slow: 1.0, fast: 1.0 };
        let [w, h] = self.size.map(|s| s as i32);
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            // The shader gives the colours as they are shown.
            gl.disable(glow::FRAMEBUFFER_SRGB);
            gl.bind_vertex_array(Some(self.empty));
            gl.bind_texture(glow::TEXTURE_2D, Some(self.plain));
            // Without its levels a texture is black: they are made only when they are needed.
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, if small { 1000 } else { 0 });
            if small {
                gl.generate_mipmap(glow::TEXTURE_2D);
            }
            if let Some(hdr) = &e.hdr {
                let mean = self.mean(gl);
                eye = self.memory.look(mean, hdr.eye, v.step);
                self.shine(gl, bloom, hdr);
            } else {
                self.memory.close();
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.frames[1]));
            for (unit, t) in [(1, self.bloom[1].0), (2, self.depth), (0, self.plain)] {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
            }
            gl.viewport(0, 0, w, h);
            gl.use_program(Some(p.id));
            gl.uniform_2_f32(p.at("u_texel"), 1.0 / w as f32, 1.0 / h as f32);
            gl.uniform_3_f32_slice(p.at("u_cinematic"), &e.cinematic);
            gl.uniform_4_f32_slice(p.at("u_tint"), &e.tint);
            gl.uniform_4_f32_slice(p.at("u_fade"), &e.fade);
            gl.uniform_2_f32(p.at("u_blur"), e.blur[0], e.blur[2]);
            gl.uniform_2_f32_slice(p.at("u_double"), &double);
            gl.uniform_2_f32_slice(p.at("u_center"), &e.center);
            gl.uniform_4_f32_slice(p.at("u_ramp"), &e.ramp);
            gl.uniform_1_i32(p.at("u_hdr"), i32::from(e.hdr.is_some()));
            gl.uniform_2_f32(p.at("u_eye"), eye.slow, eye.times());
            gl.uniform_2_f32(p.at("u_film"), e.hdr.map_or(0.0, |x| x.bloom[3]), e.hdr.map_or(1.0, |x| x.curve()));
            let f = e.focus;
            gl.uniform_4_f32(p.at("u_focus"), f.map_or(0.0, |f| f.strength), f.map_or(0.0, |f| f.distance), f.map_or(1.0, |f| f.range.max(1.0)), f.map_or(0.0, |f| f.radius));
            let side = |on: fn(&openck_session::Focus) -> bool| f.is_some_and(|f| on(&f)) as i32 as f32;
            gl.uniform_3_f32(p.at("u_sides"), side(|f| f.near), side(|f| f.far), side(|f| f.sky));
            gl.uniform_2_f32(p.at("u_unproject"), projection.z_axis.z, projection.w_axis.z);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            for unit in [2, 1, 0] {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.bind_vertex_array(None);
            gl.use_program(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
    }
}
