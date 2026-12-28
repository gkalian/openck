//! The sky behind the scene (docs/ck/sky.md): the dome, the stars, the sun and the clouds of the game's own models, which
//! stand still round the camera.

use eframe::glow::{self, HasContext};
use glam::{Mat4, Vec3, Vec4};
use openck_session::ModelRef;

use super::load::{Job, Look, MeshData, ModelData, Vertex};
use super::{ModelId, Renderer, State, TextureId, View};

/// The radius of the game's dome, about.
const FAR: f32 = 480.0;

/// A layer of clouds at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Cloud {
    /// The number of the mesh in `clouds.nif`.
    pub layer: usize,
    pub texture: String,
    pub color: [f32; 3],
    pub alpha: f32,
    /// How far the wind has moved the texture.
    pub shift: [f32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sun {
    /// Towards it.
    pub at: Vec3,
    pub texture: String,
    pub color: [f32; 3],
    pub glare: String,
    pub glare_color: [f32; 3],
    /// How much of it there is.
    pub alpha: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    pub upper: [f32; 3],
    pub lower: [f32; 3],
    pub horizon: [f32; 3],
    /// The colour of the stars and how much they are seen.
    pub stars: ([f32; 3], f32),
    pub sun: Option<Sun>,
    pub clouds: Vec<Cloud>,
}

/// What the sky is drawn with.
#[derive(Clone, Copy)]
pub(super) struct Models {
    dome: ModelId,
    stars: ModelId,
    clouds: ModelId,
    /// A square from −1 to 1 across Y.
    square: ModelId,
}

fn square() -> ModelData {
    let at = |x: f32, z: f32| Vertex { position: [x, 0.0, z], uv: [(x + 1.0) * 0.5, (1.0 - z) * 0.5], color: [255; 4], ..Default::default() };
    let mut m = ModelData::default();
    m.push(MeshData {
        name: "Sun".into(),
        world: Mat4::IDENTITY,
        vertices: vec![at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)],
        indices: vec![[0, 1, 2], [0, 2, 3]],
        center: Vec3::ZERO,
        radius: 0.0,
        look: Look::default(),
    });
    m
}

/// The square turned to the camera in the direction `to`, `half` in size at the distance [`FAR`].
fn facing(to: Vec3, half: f32) -> Mat4 {
    let y = to.normalize_or(Vec3::Z);
    let x = y.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
    let z = x.cross(y);
    let axis = |v: Vec3, k: f32| (v * k).extend(0.0);
    Mat4::from_cols(axis(x, half), axis(y, 1.0), axis(z, half), (y * FAR).extend(1.0))
}

impl Renderer {
    /// Ask for the models and the textures of a sky.
    pub(super) fn want_sky(&mut self, s: &Sky) -> Result<(), String> {
        let m = match self.sky {
            Some(m) => m,
            None => {
                let [dome, stars, clouds] = ["sky/atmosphere.nif", "sky/stars.nif", "sky/clouds.nif"].map(|p| self.model(&ModelRef::file(p)));
                let m = Models { dome, stars, clouds, square: self.make(&square())? };
                self.sky = Some(m);
                m
            }
        };
        for id in [m.dome, m.stars, m.clouds] {
            self.want(id);
        }
        let sun = s.sun.iter().flat_map(|s| [&s.texture, &s.glare]);
        for path in s.clouds.iter().map(|c| &c.texture).chain(sun) {
            self.want_texture(path);
        }
        Ok(())
    }

    pub(super) fn want_texture(&mut self, path: &str) -> TextureId {
        let id = self.texture(path);
        let slot = &mut self.textures[id.0 as usize];
        slot.used = self.frame;
        if matches!(slot.state, State::Idle)
            && let Some(l) = &self.loader
        {
            slot.state = State::Loading;
            l.push(Job::Texture(id.0, slot.key.clone()));
            self.waiting += 1;
        }
        id
    }

    pub(super) fn sky_texture(&self, id: Option<TextureId>) -> Option<glow::Texture> {
        match &self.textures[id?.0 as usize].state {
            State::Ready(t) if !t.cube => Some(t.id),
            _ => None,
        }
    }

    /// SAFETY: the context is current, the target is bound and cleared. Leaves the depth test and the blending as it needs
    /// them: every mesh sets its own.
    pub(super) unsafe fn draw_sky(&self, s: &Sky, v: &View) {
        // Without perspective the camera stands nowhere.
        let Some(m) = self.sky.filter(|_| v.projection.w_axis.w == 0.0) else { return };
        let (gl, p) = (&self.gl, &self.dome);
        let mut view = v.view;
        view.w_axis = Vec4::W;
        unsafe {
            gl.use_program(Some(p.id));
            gl.uniform_matrix_4_f32_slice(p.at("u_view_projection"), false, &(v.projection * view).to_cols_array());
            for (name, c) in [("u_upper", s.upper), ("u_lower", s.lower), ("u_horizon", s.horizon)] {
                gl.uniform_3_f32_slice(p.at(name), &c);
            }
            for cap in [glow::DEPTH_TEST, glow::CULL_FACE, glow::POLYGON_OFFSET_FILL] {
                gl.disable(cap);
            }
            gl.depth_mask(false);
            gl.enable(glow::BLEND);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_sampler(0, Some(self.samplers[3]));
            let draw = |id: ModelId, only: Option<usize>, world: Option<Mat4>, texture: Option<Option<TextureId>>, mode: i32, uv: [f32; 2], color: [f32; 4], add: bool| {
                let State::Ready(m) = &self.models[id.0 as usize].state else { return };
                gl.blend_func(glow::SRC_ALPHA, if add { glow::ONE } else { glow::ONE_MINUS_SRC_ALPHA });
                gl.uniform_1_i32(p.at("u_mode"), mode);
                gl.uniform_4_f32_slice(p.at("u_color"), &color);
                gl.bind_vertex_array(Some(m.array));
                for (i, mesh) in m.meshes.iter().enumerate().filter(|(i, _)| only.is_none_or(|o| o == *i)) {
                    debug_assert!(i < 64);
                    if mode != 0 {
                        // Nothing until the texture is there: a grey patch in the sky is worse.
                        let Some(t) = self.sky_texture(texture.unwrap_or(mesh.textures[0])) else { continue };
                        gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    }
                    let [u, v, su, sv] = mesh.look.uv;
                    gl.uniform_4_f32(p.at("u_uv"), u + uv[0], v + uv[1], su, sv);
                    gl.uniform_matrix_4_f32_slice(p.at("u_world"), false, &world.unwrap_or(mesh.world).to_cols_array());
                    gl.draw_elements_base_vertex(glow::TRIANGLES, mesh.count, glow::UNSIGNED_SHORT, mesh.first, mesh.base);
                }
            };
            let none = [0.0; 2];
            draw(m.dome, None, None, None, 0, none, [1.0; 4], false);
            let ([r, g, b], seen) = s.stars;
            if seen > 0.0 {
                // The model is a small ball: the same however big it is.
                draw(m.stars, None, None, None, 2, none, [r, g, b, seen], true);
            }
            if let Some(sun) = s.sun.as_ref().filter(|s| s.alpha > 0.0) {
                gl.bind_sampler(0, Some(self.samplers[0]));
                // ⚠ The sizes are by eye after fSunBaseSize 425 and fSunGlareSize 600 of the CK.
                for (path, c, half) in [(&sun.glare, sun.glare_color, 150.0), (&sun.texture, sun.color, 60.0)] {
                    let id = self.texture_ids.get(path.as_str()).copied();
                    draw(m.square, None, Some(facing(sun.at, half)), Some(id), 1, none, [c[0], c[1], c[2], sun.alpha], true);
                }
                gl.bind_sampler(0, Some(self.samplers[3]));
            }
            for c in s.clouds.iter().filter(|c| c.alpha > 0.0) {
                let id = self.texture_ids.get(c.texture.as_str()).copied();
                let [r, g, b] = c.color;
                draw(m.clouds, Some(c.layer), None, Some(id), 2, c.shift, [r, g, b, c.alpha], false);
            }
            gl.depth_mask(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_faces_the_camera() {
        for to in [Vec3::new(400.0, 25.0, 0.0), Vec3::Z, Vec3::new(-1.0, 0.0, 1.0)] {
            let m = facing(to, 10.0);
            assert!((m.transform_point3(Vec3::ZERO) - to.normalize() * FAR).length() < 1e-2);
            let side = m.transform_vector3(Vec3::X);
            assert!(side.dot(to).abs() < 1e-2 && (side.length() - 10.0).abs() < 1e-3);
        }
        assert_eq!(square().meshes[0].indices.len(), 2);
    }
}
