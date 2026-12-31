//! What the CK writes to the file for a freshly created form, by type (docs/formats/forms.md, "New form").
//!
//! The rule from the CK code (2026-12-04): a new form has the initial values of its class, and on save empty
//! things (name, model, references, lists) are not written, data always is. Here: the subrecords after EDID in CK
//! write order. For types missing from the table the new form is built from the schema (required subrecords as zeros).

/// A subrecord value.
pub(crate) enum V {
    Bytes(&'static [u8]),
    /// An empty string the CK always writes: `\0`, or number 0 in a localized plugin.
    LStr,
    /// A default object (DOBJ): a FormID in Skyrim.esm. Not written without Skyrim.esm among the masters.
    Dobj(u32),
    /// The same reference four times, one for each time of day.
    Dobj4(u32),
    /// Data with a reference to a default object at an offset: without Skyrim.esm the reference is 0.
    DobjIn(&'static [u8], usize, u32),
    /// The first race by editor ID from the masters and the plugin: the ARMO edit window sets it (CK sample,
    /// 2026-12-04: AlduinRace).
    AlphaRace,
    /// The first race and class in load order: the NPC_ edit window sets them (CK sample: FoxRace,
    /// EncClassDremoraMelee,
    /// the first records of their Skyrim.esm groups).
    FirstRace,
    FirstClass,
    /// The number after the largest one of this type in the load order (ADDN, COLL).
    NextNumber,
    /// Combat style data: the default combat style's (DOBJ `CSTY`) bytes over these class defaults; without it, the
    /// defaults.
    Csty(&'static [u8]),
}

use V::{AlphaRace, Bytes as B, Csty, Dobj, Dobj4, DobjIn, FirstClass, FirstRace, LStr, NextNumber};

/// DOBJ RHEQ and EHEQ: right hand, either hand.
const ETYP_RIGHT: (&[u8; 4], V) = (b"ETYP", Dobj(0x13F42));
const ETYP_EITHER: (&[u8; 4], V) = (b"ETYP", Dobj(0x13F44));
// The magic code sets cost −1, cast type 3 and delivery 5 as "unset"; the edit window writes its own on "OK" (CK
// sample,
// 2026-12-04).
/// SPEL: all 0 (constant effect, self).
const SPEL_SPIT: (&[u8; 4], V) = (b"SPIT", B(&[0; 36]));
/// SCRL: cast type 3 (scroll), the rest 0.
const SCRL_SPIT: (&[u8; 4], V) = (
    b"SPIT",
    B(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
);
/// ENCH: kind 6 (enchantment), the rest 0.
const ENCH_ENIT: [u8; 36] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// MGEF: skill, resistance and actor values −1, casting 2 (concentration), delivery 0, dual cast scale 1.0,
/// volume 1.
const MGEF_DATA: [u8; 152] = {
    let mut d = [0u8; 152];
    let mut i = 0;
    while i < 4 {
        d[0x0C + i] = 0xFF;
        d[0x10 + i] = 0xFF;
        d[0x44 + i] = 0xFF;
        d[0x58 + i] = 0xFF;
        i += 1;
    }
    d[0x50] = 2;
    d[0x72] = 0x80;
    d[0x73] = 0x3F;
    d[0x8C] = 1;
    d
};

/// Skills 5 each, offsets 0, health, magicka, stamina 0, then FFFF, far away model distance 0, equip flag 1.
const NPC_DNAM: [u8; 52] = [
    5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0xFF, 0xFF, 0, 0, 0, 0, 1, 0, 0, 0,
];

const OBND: (&[u8; 4], V) = (b"OBND", B(&[0; 12]));
const DESC: (&[u8; 4], V) = (b"DESC", LStr);
/// RACE biped object name: an empty string.
const NAME: (&[u8; 4], V) = (b"NAME", B(&[0]));
/// Value and weight.
const DATA8: (&[u8; 4], V) = (b"DATA", B(&[0; 8]));
/// Default map color (0.8 0.3 0.2) × 255.
const PNAM: (&[u8; 4], V) = (b"PNAM", B(&[0xCC, 0x4C, 0x33, 0x00]));
const FNAM16: (&[u8; 4], V) = (b"FNAM", B(&[0, 0]));
const LEVELED: [(&[u8; 4], V); 3] = [OBND, (b"LVLD", B(&[0])), (b"LVLF", B(&[0]))];
/// The code sets color −1, the edit window writes black (CK sample, 2026-12-31).
const CNAM_BLACK: (&[u8; 4], V) = (b"CNAM", B(&[0; 4]));
/// The same with the color of a marker, except in the window of ACTI.
const PNAM_BLACK: (&[u8; 4], V) = (b"PNAM", B(&[0; 4]));

const WEAP_DNAM: [u8; 100] = [
    0, 0, 0, 0, // animation type
    0, 0, 0, 0, // speed 0
    0, 0, 0, 0, // reach 0
    0, 0, 0, 0, // flags
    0, 0, 0, 0, // sight FOV
    0, 0, 0, 0, //
    5, 0xFF, 1, 0, // VATS 5, attack animation "default", 1 projectile
    0x00, 0x00, 0xFA, 0x43, // range from 500
    0x00, 0x00, 0xFA, 0x44, // to 2000
    0, 0, 0, 0, // on hit
    0, 0, 0, 0, // flags 2
    0, 0, 0, 0, // attack animation multiplier 0
    0x00, 0x00, 0xA0, 0x40, // 5,0
    0x00, 0x00, 0x00, 0x3F, // rumble: left 0.5
    0x00, 0x00, 0x80, 0x3F, // right 1.0
    0xC3, 0xF5, 0xA8, 0x3E, // duration 0.33
    0, 0, 0, 0, // 1.0 by code, 0 after "OK" in the edit window (CK sample)
    0, 0, 0, 0, //
    0, 0, 0, 0, //
    0xFF, 0xFF, 0xFF, 0xFF, // skill: none
    0, 0, 0, 0, //
    0, 0, 0, 0, //
    0xFF, 0xFF, 0xFF, 0xFF, // resistance: none
    0, 0, 0, 0, //
    0x00, 0x00, 0x80, 0x3F, // stagger 1.0
];

/// Damage 0, multiplier 1.0, the "on death only" flag.
const WEAP_CRDT: [u8; 24] = [0, 0, 0, 0, 0x00, 0x00, 0x80, 0x3F, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

const LIGH_DATA: [u8; 48] = [
    0xFF, 0xFF, 0xFF, 0xFF, // time −1: not carriable
    16, 0, 0, 0, // radius: 0 in the code, the edit window writes 16
    0, 0, 0, 0, // color
    0, 0, 0, 0, // flags
    0, 0, 0, 0, // falloff exponent
    0x00, 0x00, 0xB4, 0x42, // FOV 90
    0x00, 0x00, 0x80, 0x3F, // near clip: 0.001 in the code, the edit window writes 1
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // flicker
    0, 0, 0, 0, 0, 0, 0, 0, // value, weight
];

/// Tree wind: 1, 1, 0.03, 0.6, 0.2, 0.4, 0.075, 0.025, 0.035, 1, 1, 1.
const TREE_CNAM: [u8; 48] = [
    0x00, 0x00, 0x80, 0x3F, 0x00, 0x00, 0x80, 0x3F, 0x8F, 0xC2, 0xF5, 0x3C, 0x9A, 0x99, 0x19, 0x3F, 0xCD, 0xCC, 0x4C, 0x3E,
    0xCD, 0xCC, 0xCC, 0x3E, 0x9A, 0x99, 0x99, 0x3D, 0xCD, 0xCC, 0xCC, 0x3C, 0x29, 0x5C, 0x0F, 0x3D, 0x00, 0x00, 0x80, 0x3F,
    0x00, 0x00, 0x80, 0x3F, 0x00, 0x00, 0x80, 0x3F,
];

/// Skills 0; bleedout from `fBleedoutDefault` (0.15 in Skyrim.esm), shout points from `iVoicePointsDefault` (50).
const CLAS_DATA: [u8; 36] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x9A, 0x99, 0x19, 0x3E, 50, 0, 0, 0, 0, 0, 0, 0,
];

/// Time 0.25, orientation 2, angle threshold 15, radius 16, volume 1.
const IPCT_DATA: [u8; 24] = [
    0x00, 0x00, 0x80, 0x3E, 2, 0, 0, 0, 0x00, 0x00, 0x70, 0x41, 0x00, 0x00, 0x80, 0x41, 1, 0, 0, 0, 0, 0, 0, 0,
];
/// Decal: width and height 8…32, depth 32, shininess 4, parallax 1.0 and 4 passes, color −1.
const DODT: [u8; 36] = [
    0x00, 0x00, 0x00, 0x41, 0x00, 0x00, 0x00, 0x42, 0x00, 0x00, 0x00, 0x41, 0x00, 0x00, 0x00, 0x42, 0x00, 0x00, 0x00, 0x42,
    0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0x80, 0x3F, 4, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0,
];
/// Density 30, slope 0…90, position range 32, height range 0.2, color range 0.5, wave period 10.
const GRAS_DATA: [u8; 32] = [
    30, 0, 90, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x00, 0x00, 0x42, 0xCD, 0xCC, 0x4C, 0x3E, 0x00, 0x00, 0x00, 0x3F, 0x00, 0x00,
    0x20, 0x41, 0, 0, 0, 0,
];
/// Action 2, location 2, target 0, flags 3, overall time multiplier 1.0.
const CAMS_DATA: [u8; 44] = [
    2, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x00, 0x80, 0x3F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0,
];

// Types worked out from the CK code on 2026-12-08 (docs/formats/forms.md). Fields the class code never sets hold
// memory garbage in the CK; we write 0 there.

/// Little-endian 32-bit words as bytes; `N` is four times the number of words.
const fn le<const N: usize>(w: &[u32]) -> [u8; N] {
    assert!(w.len() * 4 == N);
    let mut d = [0u8; N];
    let mut i = 0;
    while i < w.len() {
        let b = w[i].to_le_bytes();
        d[4 * i] = b[0];
        d[4 * i + 1] = b[1];
        d[4 * i + 2] = b[2];
        d[4 * i + 3] = b[3];
        i += 1;
    }
    d
}

/// A float as a word for `le`.
const fn f(x: f32) -> u32 {
    x.to_bits()
}

const ONE: u32 = f(1.0);
const NONE4: [u8; 4] = [0; 4];
const ONE4: [u8; 4] = le(&[ONE]);
/// Color or vector 1.0, 1.0, 1.0.
const ONE12: [u8; 12] = le(&[ONE; 3]);
/// SCEN: 3 each.
const SCEN_VNAM: [u8; 16] = le(&[3; 4]);
/// Directional ambient: six colors 0x00FFFFFF, specular 0, fresnel power 1.0.
const DALC: [u8; 32] = le(&[0xFF_FFFF, 0xFF_FFFF, 0xFF_FFFF, 0xFF_FFFF, 0xFF_FFFF, 0xFF_FFFF, 0, ONE]);

/// WTHR: 3 cloud layers, 32 layers × 4 times of cloud colors 0, alphas 1.0.
const WTHR_JNAM: [u8; 512] = le(&[ONE; 128]);
/// WTHR colors: 17 kinds × 4 times; the last three kinds (indices 56–67) are white.
const WTHR_NAM0: [u8; 272] = {
    let mut w = [0u32; 68];
    let mut i = 56;
    while i < 68 {
        w[i] = 0xFF_FFFF;
        i += 1;
    }
    le(&w)
};
/// Fog: day and night near 0, far 0, power 1.0 ×4 (the last four).
const WTHR_FNAM: [u8; 32] = le(&[0, 0, 0, 0, ONE, ONE, ONE, ONE]);

/// WATR visual data (58 words; 232 bytes, as the CK writes now; older records have 228).
const WATR_DNAM: [u8; 232] = le(&[
    f(0.1), f(90.0), f(0.5), ONE, f(50.0), f(0.5), f(0.02), 0, 0, 0, // 0–9; 6 is 0.025 before OK
    0x80_8000, 0x19_0000, 0xFF_FFFF, 0, // 10–13: shallow, deep, reflection colors; flags byte (the rest garbage)
    f(0.1), f(0.6), f(0.985), f(2.0), f(0.01), f(0.4), f(0.6), f(0.985), f(10.0), f(0.05), f(300.0), // 14–24
    0, 0, 0, 0, 0, 0, f(300.0), f(300.0), ONE, 0, // 25–34 (34 not set by the code)
    ONE, 0, f(1000.0), f(100.0), f(100.0), ONE, f(10000.0), ONE, f(100.0), f(100.0), f(100.0), 0, 0, 0, // 35–48; 38 is 250 before OK
    ONE, ONE, ONE, ONE, ONE, ONE, ONE, ONE, ONE, // 49–57
]);

const IMGS_HNAM: [u8; 36] = le(&[f(3.0), f(7.0), f(0.6), f(0.5), f(0.15), f(0.15), f(1.8), f(1.5), f(3.0)]);
const IMGS_CNAM: [u8; 12] = le(&[f(0.9), f(1.5), f(1.1)]);
const IMGS_DNAM: [u8; 16] = le(&[0, 0, 0, f(2.0)]);

/// IMAD: no flags, duration 1.0, key counts 2 each, radial blur center 0.5/0.5, DOF flags 0.
const IMAD_DNAM: [u8; 244] = {
    let mut w = [2u32; 61];
    w[0] = 0;
    w[1] = ONE;
    w[50] = 0;
    w[51] = f(0.5);
    w[52] = f(0.5);
    w[56] = 0;
    le(&w)
};
/// Two keys (time, value): 0 at 0 and at 1.
const IAD_OFF: [u8; 16] = le(&[0, 0, ONE, 0]);
/// Two keys: 1.0 at 0 and at 1.
const IAD_ON: [u8; 16] = le(&[0, ONE, ONE, ONE]);
/// Two color keys (time, r, g, b, a): white, alpha 0.
const IAD_COLOR: [u8; 40] = le(&[0, ONE, ONE, ONE, 0, ONE, ONE, ONE, ONE, 0]);

/// EFSH: the class data in memory (words), then packed into DATA without padding and the high halves of pointers.
const EFSH_DATA: [u8; 400] = {
    let mut m = [0u32; 0x68];
    let set = [
        (0x01, 5),
        (0x02, 1),
        (0x03, 3),
        (0x0A, ONE),
        (0x0D, ONE),
        (0x14, ONE),
        (0x15, ONE),
        (0x16, ONE),
        (0x17, 6),
        (0x18, 5),
        (0x19, 1),
        (0x1A, 4),
        (0x1B, 6),
        (0x1F, ONE),
        (0x20, ONE),
        (0x21, ONE),
        (0x2B, ONE),
        (0x2C, ONE),
        (0x2E, ONE),
        (0x2F, 0xFF_FFFF),
        (0x30, 0xFF_FFFF),
        (0x31, 0xFF_FFFF),
        (0x32, ONE),
        (0x33, ONE),
        (0x34, ONE),
        (0x36, f(0.5)),
        (0x37, ONE),
        (0x41, f(10.0)),
        (0x42, f(255.0)),
        (0x47, 1),
        (0x48, 1),
        (0x49, ONE),
        (0x4A, ONE),
        (0x4B, ONE),
        (0x4C, ONE),
        (0x4D, ONE),
        (0x4E, ONE),
        (0x54, ONE),
        (0x55, ONE),
        (0x56, ONE),
        (0x5A, ONE),
        (0x65, ONE),
        (0x66, ONE),
    ];
    let mut i = 0;
    while i < set.len() {
        m[set[i].0] = set[i].1;
        i += 1;
    }
    let mut w = [0u32; 100];
    let (mut i, mut o) = (0, 0);
    while i < m.len() {
        // Padding before a pointer and the pointers' high halves.
        if !matches!(i, 0x3D | 0x3F | 0x4F | 0x51) {
            w[o] = m[i];
            o += 1;
        }
        i += 1;
    }
    le(&w)
};

/// LGTM: colors and fog 0, fog max 1.0 (offset 0x4C).
const LGTM_DATA: [u8; 92] = {
    let mut w = [0u32; 23];
    w[19] = ONE;
    le(&w)
};

/// CELL: lighting of an interior from the constructor: black, directional fade, fog power and fog maximum 1, directional
/// ambient white with fresnel power 1, everything but the clip distance is taken from the lighting template.
const CELL_XCLL: [u8; 92] = {
    let mut w = [0u32; 23];
    w[7] = ONE;
    w[9] = ONE;
    let mut i = 10;
    while i < 16 {
        w[i] = 0x00FF_FFFF;
        i += 1;
    }
    w[17] = ONE;
    w[19] = ONE;
    w[22] = 0x79F;
    le(&w)
};

/// PROJ: type missile (flags 0, type 1), speed 1000, range 10000, fade 0.5, collision radius 10, relaunch interval from
/// `fDefaultRelaunchInterval` (not in Skyrim.esm: the built-in 0.25).
const PROJ_DATA: [u8; 92] = {
    let mut w = [0u32; 23];
    w[0] = 0x1_0000;
    w[2] = f(1000.0);
    w[3] = f(10000.0);
    w[12] = f(0.5);
    w[18] = f(10.0);
    w[20] = f(0.25);
    le(&w)
};
/// EXPL: references and floats 0, flags 0, sound level 1 (normal).
const EXPL_DATA: [u8; 52] = {
    let mut w = [0u32; 13];
    w[11] = 1;
    w[12] = 1;
    le(&w)
};
/// HAZD: target interval from `fHazardDefaultTargetInterval` (not in Skyrim.esm: the built-in 0.25), which the
/// edit window rounds to 0.3.
const HAZD_DATA: [u8; 40] = le(&[0, 0, 0, 0, f(0.3), 0, 0, 0, 0, 0]);

const MATO_DATA: [u8; 52] = le(&[f(0.4), f(0.4), f(512.0), f(512.0), 0, 0, f(-1.0), ONE, 0, 0, 0, 0, 0]);
const MOVT_SPED: [u8; 44] = {
    let p = f(std::f32::consts::PI);
    let (w, r) = (f(100.0), f(500.0));
    le(&[w, r, w, r, w, r, w, r, p, p, p])
};
const MOVT_INAM: [u8; 12] = le(&[0x7F7F_FFFF; 3]);
const VOLI: [[u8; 4]; 12] = {
    let v = [2.0, 0.0, 1.0, 1.0, 1.0, 0.3, 300.0, 15.0, 0.3, 0.83, 0.85, 40.0];
    let mut out = [[0u8; 4]; 12];
    let mut i = 0;
    while i < 12 {
        out[i] = f(v[i]).to_le_bytes();
        i += 1;
    }
    out
};
/// SPGD: everything 0, box size 4096.
const SPGD_DATA: [u8; 48] = {
    let mut w = [0u32; 12];
    w[10] = 4096;
    le(&w)
};

/// CSTY: class defaults; a new form takes the default combat style's data over them (V::Csty).
const CSTY_CSGD: [u8; 40] = le(&[f(0.5), f(0.5), ONE, ONE, ONE, ONE, ONE, ONE, ONE, f(0.2)]);
const CSTY_CSME: [u8; 32] = le(&[ONE, ONE, ONE, ONE, ONE, ONE, ONE, f(0.1)]);
const CSTY_CSCR: [u8; 16] = le(&[f(0.2); 4]);
const CSTY_CSLR: [u8; 4] = le(&[f(0.2)]);
const CSTY_CSFL: [u8; 32] = le(&[f(0.5), ONE, f(0.5), f(0.5), f(0.5), f(0.5), f(0.5), f(0.75)]);

/// RACE DATA (2026-12-08): no skill boosts (skill −1), height and weight 1.0, health, magicka and stamina from
/// `fDefaultHealth`, `fDefaultMagicka`, `fDefaultStamina` (not in Skyrim.esm: the built-in 50), mass from `fDefaultMass`
/// (1.0), acceleration and deceleration 1.0, size medium, biped objects −1, unarmed reach from `fHandReachDefault` (64),
/// angular acceleration 0.25, angle tolerance from `fDefaultAngleTolerance` (5), mount offset −63.4794, dismount −50/0/65,
/// mount camera 0/−300/0. ⚠ A GMST with one of these names in a loaded plugin would change the value; we use the
/// built-in ones.
const RACE_DATA: [u8; 164] = {
    const M1: u32 = 0xFFFF_FFFF;
    le(&[
        0x00FF_00FF, 0x00FF_00FF, 0x00FF_00FF, 0xFF, // 7 skill boosts (−1, 0), 2 unused bytes
        ONE, ONE, ONE, ONE, // height, weight (male, female)
        0x800, f(50.0), f(50.0), f(50.0), 0, ONE, ONE, ONE, // flags (set at OK), health, magicka, stamina, carry, mass, accel, decel
        1, M1, M1, 0, M1, 0, 0, 0, // size, head, hair, injured, shield, regen ×3
        0, f(64.0), M1, 0, 0, f(0.25), f(5.0), 0, // unarmed damage, reach, body, aim, flight, angular accel, tolerance, flags 2
        0xC27D_EA7F, 0, 0, f(-50.0), 0, f(65.0), 0, f(-300.0), 0, // mount, dismount, camera offsets
    ])
};

/// Subrecords of a new form after EDID, if the type was worked out from the CK code.
pub(crate) fn fields(sig: &[u8; 4]) -> Option<&'static [(&'static [u8; 4], V)]> {
    Some(match sig {
        b"AACT" => &[CNAM_BLACK],
        b"ADDN" => &[OBND, (b"DATA", NextNumber), (b"DNAM", B(&[0; 4]))],
        b"ANIO" | b"DEBR" | b"FSTS" | b"IPDS" => &[],
        b"ASPC" => &[OBND],
        b"ASTP" => &[(b"DATA", B(&[0; 4]))],
        b"CAMS" => &[(b"DATA", B(&CAMS_DATA))],
        b"CLFM" => &[(b"CNAM", B(&[0; 4])), (b"FNAM", B(&[0; 4]))],
        b"COLL" => &[
            DESC,
            (b"BNAM", NextNumber),
            (b"FNAM", B(&[0; 4])),
            (b"GNAM", B(&[0; 4])),
            (b"INTV", B(&[0; 4])),
        ],
        b"CPTH" => &[(b"ANAM", B(&[0; 8])), (b"DATA", B(&[0]))],
        // Priority 50, subtype Custom, 0 responses.
        b"DIAL" => &[
            (b"PNAM", B(&[0x00, 0x00, 0x48, 0x42])),
            (b"DATA", B(&[0; 4])),
            (b"SNAM", B(b"CUST")),
            (b"TIFC", B(&[0; 4])),
        ],
        // PNAM (previous response) is set by `create` from the position in the topic.
        b"INFO" => &[(b"ENAM", B(&[0; 4])), (b"PNAM", B(&[0; 4])), (b"CNAM", B(&[0]))],
        // Flags 0x101: start game enabled, run once. Byte 3 is not set by the code (garbage from memory: FF and 47 in
        // CK
        // samples), so we write 0.
        b"QUST" => &[
            (b"DNAM", B(&[0x01, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
            (b"NEXT", B(&[])),
            (b"ANAM", B(&[0; 4])),
        ],
        b"DLBR" => &[(b"QNAM", B(&[0; 4])), (b"TNAM", B(&[0; 4])), (b"DNAM", B(&[1, 0, 0, 0])), (b"SNAM", B(&[0; 4]))],
        b"DUAL" => &[OBND, (b"DATA", B(&[0; 24]))],
        b"ECZN" => &[(b"DATA", B(&[0; 12]))],
        b"EYES" => &[(b"DATA", B(&[0]))],
        b"FSTP" => &[(b"ANAM", B(&[0]))],
        b"GRAS" => &[OBND, (b"DATA", B(&GRAS_DATA))],
        b"IPCT" => &[(b"DATA", B(&IPCT_DATA)), (b"DODT", B(&DODT))],
        b"LSCR" => &[DESC],
        // Friction and restitution 30, shininess 30.
        b"LTEX" => &[(b"HNAM", B(&[30, 30])), (b"SNAM", B(&[30])), (b"INAM", B(&[0; 4]))],
        // Rank 3.
        b"RELA" => &[(b"DATA", B(&[0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]))],
        b"SNCT" => &[(b"FNAM", B(&[0; 4])), (b"VNAM", B(&[0xFF, 0xFF]))],
        // No SDSC: the CK warns that such a sound will not be saved, but writes the record.
        b"SOUN" => &[OBND],
        b"ACTI" => &[OBND, PNAM, FNAM16],
        b"TACT" => &[OBND, PNAM_BLACK, FNAM16],
        // The code sets cost −1 as "unset", the edit window sets 0 (CK sample).
        b"ALCH" => &[OBND, (b"DATA", B(&[0; 4])), (b"ENIT", B(&[0; 20]))],
        // Weight 0.1.
        b"AMMO" => &[OBND, DESC, (b"DATA", B(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xCD, 0xCC, 0xCC, 0x3D]))],
        // As for ARMO: armor type 2 and the first race by editor ID are set by the edit window (CK sample).
        b"ARMA" => &[(b"BOD2", B(&[0, 0, 0, 0, 2, 0, 0, 0])), (b"RNAM", AlphaRace), (b"DNAM", B(&[0; 12]))],
        // Armor type 2 (clothing) and race are set by the edit window: the first items of their lists (CK sample).
        b"ARMO" => &[
            OBND,
            (b"BOD2", B(&[0, 0, 0, 0, 2, 0, 0, 0])),
            (b"RNAM", AlphaRace),
            DESC,
            DATA8,
            (b"DNAM", B(&[0; 4])),
        ],
        b"ARTO" => &[OBND, (b"DNAM", B(&[0; 4]))],
        b"BOOK" => &[OBND, DESC, (b"DATA", B(&[0; 16])), (b"CNAM", LStr)],
        b"CLAS" => &[DESC, (b"DATA", B(&CLAS_DATA))],
        b"COBJ" => &[(b"NAM1", B(&[1, 0]))],
        b"CONT" => &[OBND, (b"DATA", B(&[0; 5]))],
        b"DOOR" => &[OBND, (b"FNAM", B(&[0]))],
        b"ENCH" => &[OBND, (b"ENIT", B(&ENCH_ENIT))],
        b"EQUP" => &[(b"DATA", B(&[0; 4]))],
        b"FACT" => &[
            (b"DATA", B(&[0; 4])),
            (b"CRVA", B(&[1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
            (b"VENV", B(&[0; 12])),
        ],
        b"FLOR" => &[OBND, PNAM_BLACK, FNAM16, (b"PFPC", B(&[0; 4]))],
        b"FLST" => &[],
        b"FURN" => &[OBND, PNAM_BLACK, FNAM16, (b"MNAM", B(&[0; 4])), (b"WBDT", B(&[0, 0xFF]))],
        // Type "short".
        b"GLOB" => &[(b"FNAM", B(b"s")), (b"FLTV", B(&[0; 4]))],
        b"IDLM" => &[OBND],
        b"INGR" => &[OBND, DATA8, (b"ENIT", B(&[0; 8]))],
        b"KEYM" | b"MISC" => &[OBND, DATA8],
        b"KYWD" | b"LCRT" => &[CNAM_BLACK],
        b"LIGH" => &[OBND, (b"DATA", B(&LIGH_DATA)), (b"FNAM", B(&[0x00, 0x00, 0x80, 0x3F]))],
        b"LVLI" | b"LVLN" | b"LVSP" => &LEVELED,
        // A message box (flag 1), hence no TNAM.
        b"MESG" => &[DESC, (b"INAM", B(&[0; 4])), (b"DNAM", B(&[1, 0, 0, 0]))],
        b"MGEF" => &[(b"DATA", B(&MGEF_DATA)), (b"SNDD", B(&[])), (b"DNAM", LStr)],
        b"MSTT" => &[OBND, (b"DATA", B(&[1]))],
        b"OTFT" => &[(b"INAM", B(&[]))],
        // CK sample (2026-12-04). ACBS: level 1, speed 100, disposition 35; AIDT: confidence 2, energy 50,
        // morality 3; DNAM: skills 5 each, equip flag 1; NAM5 255, NAM6 1.0, NAM7 50.0, NAM8 1. The CK compresses the
        // record.
        b"NPC_" => &[
            OBND,
            (b"ACBS", B(&[0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 100, 0, 35, 0, 0, 0, 0, 0, 0, 0])),
            (b"RNAM", FirstRace),
            (b"AIDT", B(&[0, 2, 50, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
            (b"CNAM", FirstClass),
            (b"DATA", B(&[])),
            (b"DNAM", B(&NPC_DNAM)),
            (b"NAM5", B(&[0xFF, 0])),
            (b"NAM6", B(&[0x00, 0x00, 0x80, 0x3F])),
            (b"NAM7", B(&[0x00, 0x00, 0x48, 0x42])),
            (b"NAM8", B(&[1, 0, 0, 0])),
            (b"QNAM", B(&[0; 12])),
        ],
        // CK sample: type 0x12 (package from template), template DOBJ PTEM (Travel, 00016FAA) with its three inputs.
        b"PACK" => &[
            (b"PKDT", B(&[0, 0, 0, 0, 0x12, 0, 2, 0, 0xFF, 0xFF, 0, 0])),
            (b"PSDT", B(&[0xFF, 0xFF, 0, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0])),
            (b"PKCU", DobjIn(&[3, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0], 4, 0x16FAA)),
            (b"ANAM", B(b"Location\0")),
            (b"PLDT", B(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
            (b"ANAM", B(b"Bool\0")),
            (b"CNAM", B(&[0])),
            (b"ANAM", B(b"Bool\0")),
            (b"CNAM", B(&[0])),
            (b"UNAM", B(&[0])),
            (b"UNAM", B(&[2])),
            (b"UNAM", B(&[4])),
            (b"XNAM", B(&[5])),
            (b"POBA", B(&[])),
            (b"INAM", B(&[0; 4])),
            (b"PDTO", B(&[0; 8])),
            (b"POEA", B(&[])),
            (b"INAM", B(&[0; 4])),
            (b"PDTO", B(&[0; 8])),
            (b"POCA", B(&[])),
            (b"INAM", B(&[0; 4])),
            (b"PDTO", B(&[0; 8])),
        ],
        b"PERK" => &[DESC, (b"DATA", B(&[0, 0, 1, 1, 0]))],
        b"SCRL" => &[OBND, ETYP_EITHER, DESC, DATA8, SCRL_SPIT],
        b"SPEL" => &[OBND, ETYP_EITHER, DESC, SPEL_SPIT],
        b"SHOU" => &[DESC, (b"SNAM", B(&[0; 12])), (b"SNAM", B(&[0; 12])), (b"SNAM", B(&[0; 12]))],
        b"SLGM" => &[OBND, DATA8, (b"SOUL", B(&[0])), (b"SLCP", B(&[0]))],
        // FOV 90.
        b"STAT" => &[OBND, (b"DNAM", B(&[0x00, 0x00, 0xB4, 0x42, 0, 0, 0, 0, 0, 0, 0, 0]))],
        b"TREE" => &[OBND, (b"PFPC", B(&[0; 4])), (b"CNAM", B(&TREE_CNAM))],
        b"TXST" => &[OBND, (b"DNAM", B(&[0, 0]))],
        b"WEAP" => &[
            OBND,
            ETYP_RIGHT,
            DESC,
            (b"DATA", B(&[0; 10])),
            (b"DNAM", B(&WEAP_DNAM)),
            (b"CRDT", B(&WEAP_CRDT)),
            (b"VNAM", B(&[1, 0, 0, 0])),
        ],
        b"WOOP" => &[(b"TNAM", LStr)],
        // From the CK code, 2026-12-08.
        b"BPTD" | b"LCTN" => &[],
        // The type is the first of the list: a palette. The code sets none, the edit window writes it (CK sample, 2026-12-31).
        b"MUST" => &[(b"CNAM", B(&[0xC3, 0x78, 0xF6, 0x23])), (b"FLTV", B(&[0; 4])), (b"DNAM", B(&[0; 4]))],
        // The same: type "standard", priority 128. The window also takes the first output model; here there is none.
        b"SNDR" => &[(b"CNAM", B(&[0x0A, 0x54, 0xEF, 0x1E])), (b"LNAM", B(&[0; 4])), (b"BNAM", B(&[0, 0, 0x80, 0, 0, 0]))],
        b"CLMT" => &[(b"TNAM", B(&[0, 0, 0, 0, 0, 3]))],
        b"CSTY" => &[
            (b"CSGD", Csty(&CSTY_CSGD)),
            (b"CSME", Csty(&CSTY_CSME)),
            (b"CSCR", Csty(&CSTY_CSCR)),
            (b"CSLR", Csty(&CSTY_CSLR)),
            (b"CSFL", Csty(&CSTY_CSFL)),
            (b"DATA", Csty(&[1, 0, 0, 0])),
        ],
        b"EFSH" => &[
            (b"ICON", B(&[0])),
            (b"ICO2", B(&[0])),
            (b"NAM7", B(&[0])),
            (b"NAM8", B(&[0])),
            (b"NAM9", B(&[0])),
            (b"DATA", B(&EFSH_DATA)),
        ],
        b"EXPL" => &[OBND, (b"DATA", B(&EXPL_DATA))],
        b"HAZD" => &[OBND, (b"DATA", B(&HAZD_DATA))],
        // Playable.
        b"HDPT" => &[(b"DATA", B(&[1])), (b"PNAM", B(&NONE4))],
        // Byte 3 of DATA is not set by the code.
        b"IDLE" => &[(b"ANAM", B(&[0; 8])), (b"DATA", B(&[0; 6]))],
        b"IMAD" => &[
            (b"DNAM", B(&IMAD_DNAM)),
            (b"BNAM", B(&IAD_OFF)),
            (b"VNAM", B(&IAD_OFF)),
            (b"TNAM", B(&IAD_COLOR)),
            (b"NAM3", B(&IAD_COLOR)),
            (b"RNAM", B(&IAD_OFF)),
            (b"SNAM", B(&IAD_OFF)),
            (b"UNAM", B(&IAD_OFF)),
            (b"NAM1", B(&IAD_OFF)),
            (b"NAM2", B(&IAD_OFF)),
            (b"WNAM", B(&IAD_OFF)),
            (b"XNAM", B(&IAD_OFF)),
            (b"YNAM", B(&IAD_OFF)),
            (b"NAM4", B(&IAD_OFF)),
            // Per-channel keys: tag byte 0 is the channel and the multiply (0) or add (0x40) half.
            (b"\x00IAD", B(&IAD_ON)), (b"\x40IAD", B(&IAD_OFF)), (b"\x01IAD", B(&IAD_ON)),
            (b"\x41IAD", B(&IAD_OFF)), (b"\x02IAD", B(&IAD_ON)), (b"\x42IAD", B(&IAD_OFF)),
            (b"\x03IAD", B(&IAD_ON)), (b"\x43IAD", B(&IAD_OFF)), (b"\x04IAD", B(&IAD_ON)),
            (b"\x44IAD", B(&IAD_OFF)), (b"\x05IAD", B(&IAD_ON)), (b"\x45IAD", B(&IAD_OFF)),
            (b"\x06IAD", B(&IAD_ON)), (b"\x46IAD", B(&IAD_OFF)), (b"\x07IAD", B(&IAD_ON)),
            (b"\x47IAD", B(&IAD_OFF)), (b"\x08IAD", B(&IAD_ON)), (b"\x48IAD", B(&IAD_OFF)),
            (b"\x09IAD", B(&IAD_ON)), (b"\x49IAD", B(&IAD_OFF)), (b"\x0AIAD", B(&IAD_ON)),
            (b"\x4AIAD", B(&IAD_OFF)), (b"\x0BIAD", B(&IAD_ON)), (b"\x4BIAD", B(&IAD_OFF)),
            (b"\x0CIAD", B(&IAD_ON)), (b"\x4CIAD", B(&IAD_OFF)), (b"\x0DIAD", B(&IAD_ON)),
            (b"\x4DIAD", B(&IAD_OFF)), (b"\x0EIAD", B(&IAD_ON)), (b"\x4EIAD", B(&IAD_OFF)),
            (b"\x0FIAD", B(&IAD_ON)), (b"\x4FIAD", B(&IAD_OFF)), (b"\x10IAD", B(&IAD_ON)),
            (b"\x50IAD", B(&IAD_OFF)), (b"\x11IAD", B(&IAD_ON)), (b"\x51IAD", B(&IAD_OFF)),
            (b"\x12IAD", B(&IAD_ON)), (b"\x52IAD", B(&IAD_OFF)), (b"\x13IAD", B(&IAD_ON)),
            (b"\x53IAD", B(&IAD_OFF)), (b"\x14IAD", B(&IAD_ON)), (b"\x54IAD", B(&IAD_OFF)),
        ],
        b"IMGS" => &[
            (b"HNAM", B(&IMGS_HNAM)),
            (b"CNAM", B(&IMGS_CNAM)),
            (b"TNAM", B(&[0; 16])),
            (b"DNAM", B(&IMGS_DNAM)),
        ],
        // An interior; the water height is the largest number, as in a new exterior.
        b"CELL" => &[(b"DATA", B(&[1, 0])), (b"XCLL", B(&CELL_XCLL)), (b"LTMP", B(&NONE4)), (b"XCLW", B(&[0xFF, 0xFF, 0x7F, 0x7F]))],
        b"LENS" => &[(b"CNAM", B(&[0; 4])), (b"DNAM", B(&ONE4)), (b"LFSP", B(&NONE4))],
        b"LGTM" => &[(b"DATA", B(&LGTM_DATA)), (b"DALC", B(&DALC))],
        b"MATO" => &[(b"DATA", B(&MATO_DATA))],
        b"MATT" => &[(b"CNAM", B(&ONE12)), (b"BNAM", B(&ONE4)), (b"FNAM", B(&NONE4))],
        b"MOVT" => &[(b"SPED", B(&MOVT_SPED)), (b"INAM", B(&MOVT_INAM))],
        // Priority 50, ducking 0.
        b"MUSC" => &[(b"FNAM", B(&NONE4)), (b"PNAM", B(&[50, 0, 0, 0])), (b"WNAM", B(&NONE4))],
        b"PROJ" => &[OBND, (b"DATA", B(&PROJ_DATA)), (b"NAM1", B(&[0])), (b"VNAM", B(&[1, 0, 0, 0]))],
        b"REGN" => &[(b"RCLR", B(&[0x0A, 0x0F, 0xC8, 0x00]))],
        // The last two bytes are not set by the code.
        b"REVB" => &[(b"DATA", B(&[0xE2, 0x04, 0x20, 0x03, 0, 0, 0, 0, 0x64, 0, 0, 0x64, 0, 0]))],
        b"RFCT" => &[(b"DATA", B(&[0; 12]))],
        b"SCEN" => &[(b"FNAM", B(&NONE4)), (b"PNAM", B(&NONE4)), (b"INAM", B(&NONE4)), (b"VNAM", B(&SCEN_VNAM))],
        b"SMBN" => &[(b"PNAM", B(&NONE4)), (b"SNAM", B(&NONE4)), (b"CITC", B(&NONE4)), (b"DNAM", B(&NONE4)), (b"XNAM", B(&NONE4))],
        // ⚠ Without a parent the CK puts the story manager's root (Skyrim.esm: 0x5B, the branch node "Root").
        b"SMEN" => &[
            (b"PNAM", DobjIn(&NONE4, 0, 0x5B)),
            (b"SNAM", B(&NONE4)),
            (b"CITC", B(&NONE4)),
            (b"DNAM", B(&NONE4)),
            (b"XNAM", B(&NONE4)),
            (b"ENAM", B(&NONE4)),
        ],
        b"SMQN" => &[
            (b"PNAM", B(&NONE4)),
            (b"SNAM", B(&NONE4)),
            (b"CITC", B(&NONE4)),
            (b"DNAM", B(&NONE4)),
            (b"XNAM", B(&NONE4)),
            (b"QNAM", B(&NONE4)),
        ],
        b"SOPM" => &[(b"NAM1", B(&NONE4)), (b"MNAM", B(&NONE4))],
        b"SPGD" => &[(b"DATA", B(&SPGD_DATA))],
        b"VOLI" => &[
            (b"CNAM", B(&VOLI[0])),
            (b"DNAM", B(&VOLI[1])),
            (b"ENAM", B(&VOLI[2])),
            (b"FNAM", B(&VOLI[3])),
            (b"GNAM", B(&VOLI[4])),
            (b"HNAM", B(&VOLI[5])),
            (b"INAM", B(&VOLI[6])),
            (b"JNAM", B(&VOLI[7])),
            (b"KNAM", B(&VOLI[8])),
            (b"LNAM", B(&VOLI[9])),
            (b"MNAM", B(&VOLI[10])),
            (b"NNAM", B(&VOLI[11])),
        ],
        b"VTYP" => &[(b"DNAM", B(&[0]))],
        // The markers, movement type names, INDX and the 32 biped object names (empty) are always written; models,
        // voices, attacks and the rest only when set. Equip flags: all but bit 12.
        b"RACE" => &[
            DESC,
            (b"BOD2", B(&[0, 0, 0, 0, 2, 0, 0, 0])),
            (b"DATA", B(&RACE_DATA)),
            (b"MNAM", B(&[])),
            (b"FNAM", B(&[])),
            (b"MTNM", B(b"WALK")),
            (b"MTNM", B(b"RUN1")),
            (b"MTNM", B(b"SNEK")),
            (b"MTNM", B(b"BLDO")),
            (b"MTNM", B(b"SWIM")),
            // What the window puts at OK (2026-12-31): the default voices, the FaceGen clamps, DefaultBodyPartData.
            (b"VTCK", V::DobjIn(&[0, 0, 0, 0, 0x2E, 0, 0, 0], 0, 0x2D)),
            (b"PNAM", B(&[0, 0, 0xA0, 0x40])),
            (b"UNAM", B(&[0, 0, 0x40, 0x40])),
            (b"NAM1", B(&[])),
            (b"MNAM", B(&[])),
            (b"INDX", B(&NONE4)),
            (b"FNAM", B(&[])),
            (b"INDX", B(&NONE4)),
            (b"GNAM", V::Dobj(0x1D)),
            (b"NAM3", B(&[])),
            (b"MNAM", B(&[])),
            (b"FNAM", B(&[])),
            NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME,
            NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME, NAME,
            (b"VNAM", B(&[0xFF, 0xEF, 0xFF, 0xFF])),
        ],
        // DATA is the class data (none) plus the attack damage component (2 bytes).
        b"WATR" => &[
            (b"ANAM", B(&[75])),
            (b"FNAM", B(&[0])),
            (b"DATA", B(&[0, 0])),
            (b"DNAM", B(&WATR_DNAM)),
            (b"GNAM", B(&[0; 12])),
            (b"NAM0", B(&[0; 12])),
            (b"NAM1", B(&[0; 12])),
            (b"NAM2", B(&[0])),
            (b"NAM3", B(&[0])),
            (b"NAM4", B(&[0])),
            (b"NAM5", B(&[0])),
        ],
        // Cloud layer count 3 (empty cloud textures are not written).
        b"WTHR" => &[
            // 3 before OK; so has the game: 29 in 71 weathers of 84.
            (b"LNAM", B(&[29, 0, 0, 0])),
            (b"MNAM", B(&NONE4)),
            (b"NNAM", B(&NONE4)),
            (b"RNAM", B(&[0x7F; 32])),
            (b"QNAM", B(&[0x7F; 32])),
            (b"PNAM", B(&[0; 512])),
            (b"JNAM", B(&WTHR_JNAM)),
            (b"NAM0", B(&WTHR_NAM0)),
            (b"FNAM", B(&WTHR_FNAM)),
            (b"DATA", B(&[0; 19])),
            (b"NAM1", B(&NONE4)),
            // DefaultImageSpace.
            (b"IMSP", Dobj4(0x167)),
            (b"HNAM", B(&[0; 16])),
            (b"DALC", B(&DALC)),
            (b"DALC", B(&DALC)),
            (b"DALC", B(&DALC)),
            (b"DALC", B(&DALC)),
        ],
        _ => return None,
    })
}

/// GMST DATA by the setting type, which is the first letter of the editor ID (CK code, 2026-12-08): `b` (bool) and `i`
/// as 4-byte integers, `f` as a float, `s`/`S` as a string (written even empty). The CK writes no DATA for the other
/// types (`u`, `c`, `h`, `r`, `a`). The value of a new setting is 0 or empty.
pub(crate) fn gmst_data(edid: &str, localized: bool) -> Option<Vec<u8>> {
    match edid.as_bytes().first()? {
        b'b' | b'i' | b'f' => Some(vec![0; 4]),
        b's' | b'S' if localized => Some(vec![0; 4]),
        b's' | b'S' => Some(vec![0]),
        _ => None,
    }
}
