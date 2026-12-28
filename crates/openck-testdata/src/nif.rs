//! A model made in memory, for tests that must pass without the game.

const NONE: i32 = -1;

#[derive(Default)]
struct Made {
    strings: Vec<&'static str>,
    blocks: Vec<(&'static str, Vec<u8>)>,
}

/// The bytes of a block.
#[derive(Default)]
struct B(Vec<u8>);

impl B {
    fn i(mut self, all: &[i32]) -> B {
        all.iter().for_each(|x| self.0.extend(x.to_le_bytes()));
        self
    }
    fn f(mut self, all: &[f32]) -> B {
        all.iter().for_each(|x| self.0.extend(x.to_le_bytes()));
        self
    }
    fn h(mut self, all: &[u16]) -> B {
        all.iter().for_each(|x| self.0.extend(x.to_le_bytes()));
        self
    }
    fn b(mut self, all: &[u8]) -> B {
        self.0.extend(all);
        self
    }
}

impl Made {
    fn name(&mut self, s: &'static str) -> i32 {
        let at = self.strings.iter().position(|x| *x == s).unwrap_or_else(|| {
            self.strings.push(s);
            self.strings.len() - 1
        });
        at as i32
    }

    fn add(&mut self, kind: &'static str, b: B) {
        self.blocks.push((kind, b.0));
    }

    /// The common part of nodes and meshes: a name, a controller, flags and a place without a turn.
    fn object(&mut self, name: &'static str, controller: i32, flags: i32, at: [f32; 3]) -> B {
        let name = self.name(name);
        B::default().i(&[name, 0, controller, flags]).f(&at).f(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0]).i(&[NONE])
    }

    fn node(&mut self, name: &'static str, controller: i32, flags: i32, at: [f32; 3], children: &[i32]) {
        let b = self.object(name, controller, flags, at).i(&[children.len() as i32]).i(children).i(&[0]);
        self.add("NiNode", b);
    }

    /// A triangle 20 units long and high.
    fn mesh(&mut self, name: &'static str, shader: i32) {
        let corner = |x: f32, z: f32| B::default().f(&[x, 0.0, z, 0.0]).0;
        // Four words of a vertex: the place only.
        let desc = 4u64 | 1 << 44;
        let b = self.object(name, NONE, 0, [0.0; 3]).f(&[10.0, 0.0, 10.0, 15.0]).i(&[NONE, shader, NONE]).b(&desc.to_le_bytes());
        let b = b.h(&[1, 3]).i(&[3 * 16 + 6]).b(&corner(0.0, 0.0)).b(&corner(20.0, 0.0)).b(&corner(0.0, 20.0)).h(&[0, 1, 2]).i(&[0]);
        self.add("BSTriShape", b);
    }

    fn shader(&mut self, controller: i32) {
        let b = B::default().i(&[NONE, 0, controller]).b(&0x8000_0000u32.to_le_bytes()).i(&[1]).f(&[0.0, 0.0, 1.0, 1.0]).i(&[0]).b(&[3, 0, 0, 0]);
        self.add("BSEffectShaderProperty", b.f(&[0.0, 0.0, 1.0, 1.0]).f(&[1.0; 4]).f(&[1.0, 0.0]).i(&[0]));
    }

    fn controller(next: i32, stop: f32, target: i32) -> B {
        B::default().i(&[next]).h(&[12]).f(&[1.0, 0.0, 0.0, stop]).i(&[target])
    }

    /// `tracks`: the interpolator, the controller, the node, the kinds of the property and of the controller.
    fn sequence(&mut self, name: &'static str, cycle: i32, stop: f32, keys: i32, manager: i32, tracks: &[(i32, i32, &'static str, &'static str, &'static str)]) {
        let mut b = B::default().i(&[self.name(name), tracks.len() as i32, 1]);
        for (interpolator, controller, node, property, kind) in tracks {
            b = b.i(&[*interpolator, *controller]).b(&[0]).i(&[self.name(node), self.name(property), self.name(kind), NONE, NONE]);
        }
        let root = self.name("Door");
        self.add("NiControllerSequence", b.f(&[1.0]).i(&[keys, cycle]).f(&[1.0, 0.0, stop]).i(&[manager, root]).h(&[0]));
    }

    fn bytes(&self) -> Vec<u8> {
        let mut kinds: Vec<&str> = Vec::new();
        let mut of: Vec<u16> = Vec::new();
        for (k, _) in &self.blocks {
            let at = kinds.iter().position(|x| x == k).unwrap_or_else(|| {
                kinds.push(k);
                kinds.len() - 1
            });
            of.push(at as u16);
        }
        let sized = |b: B, s: &str| b.i(&[s.len() as i32]).b(s.as_bytes());
        let mut b = B::default().b(b"Gamebryo File Format, Version 20.2.0.7\n").i(&[0x1402_0007]).b(&[1]).i(&[12, self.blocks.len() as i32, 100]);
        b = b.b(&[1, 0, 1, 0, 1, 0]).h(&[kinds.len() as u16]);
        b = kinds.iter().fold(b, |b, k| sized(b, k)).h(&of);
        b = self.blocks.iter().fold(b, |b, x| b.i(&[x.1.len() as i32]));
        b = b.i(&[self.strings.len() as i32, self.strings.iter().map(|s| s.len()).max().unwrap_or(0) as i32]);
        b = self.strings.iter().fold(b, |b, s| sized(b, s)).i(&[0]);
        self.blocks.iter().fold(b, |b, x| b.b(&x.1)).i(&[1, 0]).0
    }
}

/// A door as the game has them. Blocks: 0 is the root `Door`, 1 the node `Leaf` at x = 10, 2 its mesh `Leaf:0`, 3 the
/// hidden node `Lamp`, 4 its mesh `Lamp:0`.
///
/// Sequences: `Open` goes once for 2 seconds, turns the leaf a quarter to the left, fades the mesh out and has a track
/// of particles; `Blink` goes round for a second and shows the lamp in its first half.
pub fn door() -> Vec<u8> {
    let mut m = Made::default();
    m.node("Door", 7, 0, [0.0; 3], &[1, 3]);
    m.node("Leaf", NONE, 0, [10.0, 0.0, 0.0], &[2]);
    m.mesh("Leaf:0", 5);
    m.node("Lamp", NONE, 1, [0.0, 0.0, 50.0], &[4]);
    m.mesh("Lamp:0", 6);
    m.shader(14);
    m.shader(NONE);
    m.add("NiControllerManager", Made::controller(NONE, 2.0, 0).b(&[0]).i(&[2, 8, 9, NONE]));
    let effect = ("Leaf:0", "BSEffectShaderProperty", "BSEffectShaderPropertyFloatController");
    let tracks = [(11, NONE, "Leaf", "", "NiTransformController"), (13, 14, effect.0, effect.1, effect.2), (13, NONE, "Smoke", "", "NiPSysEmitterCtlr")];
    m.sequence("Open", 2, 2.0, 10, 7, &tracks);
    m.sequence("Blink", 0, 1.0, NONE, 7, &[(15, NONE, "Lamp", "", "NiVisController")]);
    let (start, creak, end) = (m.name("start"), m.name("Sound: Creak\r\n"), m.name("end"));
    m.add("NiTextKeyExtraData", B::default().i(&[NONE, 3]).f(&[0.0]).i(&[start]).f(&[1.5]).i(&[creak]).f(&[2.0]).i(&[end]));
    // The value itself is "none", all is in the keys.
    m.add("NiTransformInterpolator", B::default().f(&[-f32::MAX; 8]).i(&[12]));
    let half = std::f32::consts::FRAC_1_SQRT_2;
    m.add("NiTransformData", B::default().i(&[2, 1]).f(&[0.0, 1.0, 0.0, 0.0, 0.0]).f(&[2.0, half, 0.0, 0.0, half]).i(&[0, 0]));
    m.add("NiFloatInterpolator", B::default().f(&[-f32::MAX]).i(&[16]));
    m.add("BSEffectShaderPropertyFloatController", Made::controller(NONE, 2.0, 5).i(&[NONE, 5]));
    m.add("NiBoolInterpolator", B::default().b(&[2]).i(&[17]));
    m.add("NiFloatData", B::default().i(&[2, 1]).f(&[0.0, 1.0, 2.0, 0.0]));
    m.add("NiBoolData", B::default().i(&[2, 5]).f(&[0.0]).b(&[1]).f(&[0.5]).b(&[0]));
    m.bytes()
}

/// A weapon that hangs on the bone `WeaponBack`: a node with a mesh.
pub fn blade() -> Vec<u8> {
    let mut m = Made::default();
    m.node("Blade", NONE, 0, [0.0; 3], &[1]);
    m.mesh("Blade:0", 2);
    m.shader(NONE);
    // A text that is not of the bone goes first.
    for (name, text) in [("BSX", "WeaponBow"), ("Prn", "WeaponBack")] {
        let b = B::default().i(&[m.name(name), m.name(text)]);
        m.add("NiStringExtraData", b);
    }
    m.bytes()
}

/// A piece of furniture with two markers: one sits from the front, one leans from behind.
pub fn bench() -> Vec<u8> {
    let mut m = Made::default();
    m.node("Bench", NONE, 0, [0.0; 3], &[1]);
    m.mesh("Bench:0", 2);
    m.shader(NONE);
    let name = m.name("FRN");
    let marker = |b: B, x: f32, kind: i32, entries: i32| b.f(&[x, 0.0, 34.0, 0.0]).i(&[entries << 16 | kind]);
    m.add("BSFurnitureMarkerNode", marker(marker(B::default().i(&[name, 2]), 0.0, 1, 1), 50.0, 4, 2));
    m.bytes()
}

/// Smoke without a sequence. Blocks: 0 is the root, 1 the node `Chimney` 10 units up, 2 the particle system `Smoke`, whose
/// particles live in the world.
///
/// The box 2 by 2 on the chimney gives 10 particles a second that go straight up at 5 units a second and live for 2
/// seconds; the gravity of strength 1 pulls them down, they fade to nothing and grow from 1 to 3.
pub fn smoke() -> Vec<u8> {
    puffs(Puff::Square)
}

/// [`smoke`] whose particles leave ribbons of 30 points.
pub fn comets() -> Vec<u8> {
    puffs(Puff::Ribbon)
}

/// [`smoke`] whose particles are the mesh `Stone:0` of the node 14 `Stone`, which is not in the tree.
pub fn stones() -> Vec<u8> {
    puffs(Puff::Mesh)
}

#[derive(PartialEq)]
enum Puff {
    Square,
    Ribbon,
    Mesh,
}

fn puffs(what: Puff) -> Vec<u8> {
    let mut m = Made::default();
    m.node("Fire", NONE, 0, [0.0; 3], &[1, 2]);
    m.node("Chimney", NONE, 0, [0.0, 0.0, 10.0], &[]);
    let modifiers = [6, 7, 8, 9, 10, 11];
    let b = m.object("Smoke", 5, 0, [0.0; 3]).f(&[0.0; 4]).i(&[NONE, 3, NONE, 0, 0]).h(&[0; 4]).i(&[4]).b(&[1]).i(&[modifiers.len() as i32]).i(&modifiers);
    let (system, data) = match what {
        Puff::Square => ("NiParticleSystem", "NiPSysData"),
        Puff::Ribbon => ("BSStripParticleSystem", "BSStripPSysData"),
        Puff::Mesh => ("NiMeshParticleSystem", "NiMeshPSysData"),
    };
    m.add(system, b);
    m.shader(NONE);
    let b = B::default().i(&[0]).h(&[100]).b(&[0; 41]).i(&[1]).f(&[0.0, 0.5, 0.5, 0.5, 1.0]).h(&[0]).f(&[0.0; 3]).b(&[0]);
    m.add(data, match what {
        Puff::Square => b,
        Puff::Ribbon => b.h(&[30]).f(&[0.0; 2]).b(&[0]),
        Puff::Mesh => b.i(&[100]).b(&[1]).i(&[1, 100, 14]),
    });
    let emitter = m.name("Emitter");
    m.add("NiPSysEmitterCtlr", Made::controller(NONE, 1.0, 2).i(&[12, emitter, 13]));
    let mut modifier = |name: &'static str, order: i32| B::default().i(&[m.name(name), order, 2]).b(&[1]);
    let all = [
        ("NiPSysAgeDeathModifier", modifier("Age", 0).b(&[0]).i(&[NONE])),
        ("NiPSysBoxEmitter", modifier("Emitter", 1000).f(&[5.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 2.0, 0.0]).i(&[1]).f(&[2.0, 2.0, 0.0])),
        ("NiPSysGravityModifier", modifier("Gravity", 4000).i(&[1]).f(&[0.0, 0.0, -1.0, 0.0, 1.0]).i(&[0]).f(&[0.0, 1.0]).b(&[0])),
        ("NiPSysPositionModifier", modifier("Position", 6000)),
        ("BSPSysSimpleColorModifier", modifier("Color", 7000).f(&[0.0, 0.01]).f(&[0.0, 0.0, 1.0, 1.0]).f(&[1.0; 8]).f(&[1.0, 1.0, 1.0, 0.0])),
        ("BSPSysScaleModifier", modifier("Scale", 7001).i(&[2]).f(&[1.0, 3.0])),
    ];
    for (kind, b) in all {
        m.add(kind, b);
    }
    m.add("NiFloatInterpolator", B::default().f(&[10.0]).i(&[NONE]));
    m.add("NiBoolInterpolator", B::default().b(&[1]).i(&[NONE]));
    if what == Puff::Mesh {
        m.node("Stone", NONE, 0, [5.0, 0.0, 0.0], &[15]);
        m.mesh("Stone:0", 16);
        m.shader(NONE);
    }
    m.bytes()
}

/// Lightning. Blocks: 0 is the root, 1 the node `Bolt` 10 units up with the mesh 2 that lends its shader 3, 4 the controller of
/// the lightning: 100 units long, 4 wide, in 8 pieces, with one branch half as wide.
///
/// `Strike` goes round for 2 seconds: the bolt is there for 1.5, is bent anew at 0.5 and goes aside by 10 units at first and
/// by 20 at the end.
pub fn bolt() -> Vec<u8> {
    let mut m = Made::default();
    m.node("Storm", 5, 0, [0.0; 3], &[1]);
    m.node("Bolt", 4, 0, [0.0, 0.0, 10.0], &[2]);
    m.mesh("Bolt:0", 3);
    m.shader(NONE);
    let b = Made::controller(NONE, 2.0, 1).i(&[NONE; 9]).h(&[3, 1, 0]).f(&[100.0, 0.0, 4.0, 0.5, 10.0]).b(&[1, 1, 1]).i(&[NONE]);
    m.add("BSProceduralLightningController", b);
    m.add("NiControllerManager", Made::controller(NONE, 2.0, 0).b(&[0]).i(&[1, 6, NONE]));
    let mut b = B::default().i(&[m.name("Strike"), 3, 1]);
    for (interpolator, what) in [(7, "Generation"), (8, "Mutation"), (9, "ArcOffset")] {
        let names = [m.name("Bolt"), m.name(""), m.name("BSProceduralLightningController"), m.name("ProcLightningController"), m.name(what)];
        b = b.i(&[interpolator, 4]).b(&[0]).i(&names);
    }
    m.add("NiControllerSequence", b.f(&[1.0]).i(&[NONE, 0]).f(&[1.0, 0.0, 2.0]).i(&[5, 0]).h(&[0]));
    m.add("NiBoolTimelineInterpolator", B::default().b(&[2]).i(&[10]));
    m.add("NiBoolTimelineInterpolator", B::default().b(&[2]).i(&[11]));
    m.add("NiFloatInterpolator", B::default().f(&[-f32::MAX]).i(&[12]));
    m.add("NiBoolData", B::default().i(&[2, 5]).f(&[0.0]).b(&[1]).f(&[1.5]).b(&[0]));
    m.add("NiBoolData", B::default().i(&[2, 5]).f(&[0.0]).b(&[0]).f(&[0.5]).b(&[1]));
    m.add("NiFloatData", B::default().i(&[2, 1]).f(&[0.0, 10.0, 2.0, 20.0]));
    m.bytes()
}

/// A lever moved by a behavior alone, `Levers\\Lever.hkx`. Blocks: 0 is the root, 1 the node `Handle` at x = 3, 2 its mesh.
pub fn lever() -> Vec<u8> {
    let mut m = Made::default();
    m.node("Lever", NONE, 0, [0.0; 3], &[1]);
    m.node("Handle", NONE, 0, [3.0, 0.0, 0.0], &[2]);
    m.mesh("Handle:0", 3);
    m.shader(NONE);
    let b = B::default().i(&[m.name("BGED"), m.name("Levers\\Lever.hkx")]).b(&[0]);
    m.add("BSBehaviorGraphExtraData", b);
    m.bytes()
}

/// A bird without a sequence. Blocks: 0 is the root, 1 the node `Bird`, 2 its mesh. In 4 seconds it goes along an angle, 10
/// units along X and then 30 along Y, at an even speed, and looks where it goes.
pub fn bird() -> Vec<u8> {
    let mut m = Made::default();
    m.node("Sky", NONE, 0, [0.0; 3], &[1]);
    m.node("Bird", 4, 0, [0.0; 3], &[2]);
    m.mesh("Bird:0", 3);
    m.shader(NONE);
    // Round and round.
    m.add("NiTransformController", B::default().i(&[NONE]).h(&[8]).f(&[1.0, 0.0, 0.0, 4.0]).i(&[1, 5]));
    m.add("NiPathInterpolator", B::default().h(&[0x32]).i(&[1]).f(&[0.0, 0.0]).h(&[0]).i(&[6, 7]));
    m.add("NiPosData", B::default().i(&[3, 1]).f(&[0.0, 0.0, 0.0, 0.0]).f(&[0.5, 10.0, 0.0, 0.0]).f(&[1.0, 10.0, 30.0, 0.0]));
    m.add("NiFloatData", B::default().i(&[2, 1]).f(&[0.0, 0.0, 4.0, 1.0]));
    m.bytes()
}
