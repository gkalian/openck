//! The two text files that say of all behaviors at once what the CK's tables of attacks need: the clips with their
//! events and movement, and the clips of attacks by what is in the hands (docs/formats/hkx.md#таблицы-клипов).

use crate::hkx::{Error, Result};
use openck_lang::pick;

pub const CLIPS: &str = "meshes/animationdatasinglefile.txt";
pub const SETS: &str = "meshes/animationsetdatasinglefile.txt";

/// A clip of a behavior: one name may be there more than once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub name: String,
    pub id: u32,
    /// Event and time.
    pub events: Vec<(String, f32)>,
}

impl Clip {
    pub fn event(&self, name: &str) -> Option<f32> {
        self.events.iter().find(|e| e.0.eq_ignore_ascii_case(name)).map(|e| e.1)
    }
}

/// How far an animation carries the actor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Movement {
    pub id: u32,
    pub duration: f32,
    /// By time; at the beginning it is zero.
    pub places: Vec<(f32, [f32; 3])>,
    /// Turns x y z w by time.
    pub turns: Vec<(f32, [f32; 4])>,
}

impl Movement {
    pub fn at(&self, time: f32) -> [f32; 3] {
        let mut last = (0.0, [0.0; 3]);
        for &(t, p) in &self.places {
            if time <= t {
                let k = if t > last.0 { (time - last.0) / (t - last.0) } else { 1.0 };
                return std::array::from_fn(|i| last.1[i] + (p[i] - last.1[i]) * k);
            }
            last = (t, p);
        }
        last.1
    }

    /// The turn around the vertical by a time, in radians.
    pub fn turned(&self, time: f32) -> f32 {
        use std::f32::consts::{PI, TAU};
        let mut last = (0.0, 0.0);
        for (t, q) in &self.turns {
            let mut a = 2.0 * q[2].atan2(q[3]);
            // The same turn has two quaternions, and one after another they go the short way.
            a = last.1 + (a - last.1 + PI).rem_euclid(TAU) - PI;
            if time <= *t {
                let k = if *t > last.0 { (time - last.0) / (t - last.0) } else { 1.0 };
                return last.1 + (a - last.1) * k;
            }
            last = (*t, a);
        }
        last.1
    }

    pub fn whole(&self) -> [f32; 3] {
        self.places.last().map_or([0.0; 3], |p| p.1)
    }
}

/// The clips of one project (`WolfProject`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clips {
    pub clips: Vec<Clip>,
    pub movements: Vec<Movement>,
}

impl Clips {
    pub fn find(&self, name: &str) -> Option<(&Clip, Option<&Movement>)> {
        let c = self.clips.iter().find(|c| c.name.eq_ignore_ascii_case(name))?;
        Some((c, self.movements.iter().find(|m| m.id == c.id)))
    }
}

/// Clips an attack may play.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attack {
    pub event: String,
    /// The clip mirrors the other hand: then several of them for one set are right.
    pub mirrored: bool,
    pub clips: Vec<String>,
}

/// What an actor does with certain things in the hands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EquipSet {
    pub name: String,
    /// Variables of the behavior and the values they have with this set: from and to.
    pub needs: Vec<(String, i32, i32)>,
    pub attacks: Vec<Attack>,
}

struct Lines<'a>(std::str::Lines<'a>);

impl<'a> Lines<'a> {
    fn text(&mut self) -> Result<&'a str> {
        self.0.next().ok_or(Error::Animation(pick("the clip table is cut off", "таблица клипов обрывается")))
    }

    fn number<T: std::str::FromStr>(&mut self) -> Result<T> {
        self.text()?.trim().parse().map_err(|_| Error::Animation(pick("a number is missing in the clip table",
            "в таблице клипов нет числа")))
    }

    /// As many lines as the first one says.
    fn list(&mut self) -> Result<Vec<&'a str>> {
        let n: usize = self.number()?;
        (0..n).map(|_| self.text()).collect()
    }
}

/// The name of a project without its folder and extension, in lower case.
fn project(name: &str) -> String {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name).to_lowercase();
    file.rsplit_once('.').map_or(file.clone(), |x| x.0.to_string())
}

fn number(s: &str) -> Option<f32> {
    s.parse().ok()
}

fn clips(block: &[&str]) -> Result<(Vec<Clip>, bool)> {
    let text = block.join("\n");
    let mut l = Lines(text.lines());
    let _on: u32 = l.number()?;
    l.list()?;
    let moves: u32 = l.number()?;
    let mut out = Vec::new();
    while let Some(name) = l.0.next().filter(|n| !n.is_empty()) {
        let id = l.number()?;
        // The speed and what is cut off at both ends.
        for _ in 0..3 {
            l.text()?;
        }
        let events = l.list()?.into_iter().filter_map(|e| e.rsplit_once(':').and_then(|(n, t)| Some((n.to_string(), number(t)?)))).collect();
        l.0.next();
        out.push(Clip { name: name.into(), id, events });
    }
    Ok((out, moves != 0))
}

fn movements(block: &[&str]) -> Result<Vec<Movement>> {
    let text = block.join("\n");
    let mut l = Lines(text.lines());
    let mut out = Vec::new();
    while let Some(id) = l.0.next().filter(|n| !n.is_empty()) {
        let id = id.trim().parse().map_err(|_| Error::Animation(pick("a number is missing in the clip table",
            "в таблице клипов нет числа")))?;
        let duration = l.number()?;
        let numbers = |s: &str| s.split_whitespace().filter_map(number).collect::<Vec<f32>>();
        let places = l.list()?.into_iter().map(numbers).filter(|n| n.len() == 4).map(|n| (short_time(n[0]), [n[1], n[2], n[3]])).collect();
        let turns = l.list()?.into_iter().map(numbers).filter(|n| n.len() == 5).map(|n| (n[0], [n[1], n[2], n[3], n[4]])).collect();
        l.0.next();
        out.push(Movement { id, duration, places, turns });
    }
    Ok(out)
}

/// The CK keeps the times of the places in 16 bits: eleven digits of a binary number.
fn short_time(x: f32) -> f32 {
    if x < 6.2e-5 {
        return x;
    }
    let step = 2f32.powi(x.log2().floor() as i32 - 10);
    (x / step).round() * step
}

/// The clips of a project out of the text of [`CLIPS`]; `None` if it is not there.
pub fn clips_of(text: &str, name: &str) -> Result<Option<Clips>> {
    let want = project(name);
    let mut l = Lines(text.lines());
    for p in l.list()? {
        let block = l.list()?;
        // Only what is asked for is taken apart: the file is two megabytes.
        let has = block.get(1).and_then(|n| n.trim().parse::<usize>().ok()).and_then(|n| block.get(n.checked_add(2)?)).is_some_and(|x| x.trim() != "0");
        let moves = if has { l.list()? } else { Vec::new() };
        if project(p) == want {
            return Ok(Some(Clips { clips: clips(&block)?.0, movements: movements(&moves)? }));
        }
    }
    Ok(None)
}

/// The sets of a project out of the text of [`SETS`].
pub fn sets_of(text: &str, name: &str) -> Result<Vec<EquipSet>> {
    let want = project(name);
    let mut l = Lines(text.lines());
    for p in l.list()? {
        let mut out = Vec::new();
        for file in l.list()? {
            if l.text()?.trim() != "V3" {
                return Err(Error::Animation(pick("unknown version of the clip set", "неизвестная версия набора клипов")));
            }
            // Events that take the things out.
            l.list()?;
            let mut needs = Vec::new();
            for _ in 0..l.number::<usize>()? {
                needs.push((l.text()?.to_string(), l.number()?, l.number()?));
            }
            let mut attacks = Vec::new();
            for _ in 0..l.number::<usize>()? {
                let (event, mirrored) = (l.text()?.to_string(), l.number::<u32>()? != 0);
                attacks.push(Attack { event, mirrored, clips: l.list()?.into_iter().map(String::from).collect() });
            }
            // The files: three numbers each.
            for _ in 0..l.number::<usize>()? * 3 {
                l.text()?;
            }
            out.push(EquipSet { name: file.rsplit_once('.').map_or(file, |x| x.0).to_string(), needs, attacks });
        }
        if project(p) == want {
            return Ok(out);
        }
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A turn goes on over half a circle, whatever sign its quaternions have.
    #[test]
    fn turns() {
        let q = |deg: f32, sign: f32| {
            let h = deg.to_radians() / 2.0;
            [0.0, 0.0, h.sin() * sign, h.cos() * sign]
        };
        let m = Movement { duration: 3.0, turns: vec![(1.0, q(90.0, 1.0)), (2.0, q(180.0, -1.0)), (3.0, q(270.0, 1.0))], ..Default::default() };
        for (t, deg) in [(0.0, 0.0), (0.5, 45.0), (1.0, 90.0), (1.5, 135.0), (3.0, 270.0), (9.0, 270.0)] {
            assert!((m.turned(t).to_degrees() - deg).abs() < 0.01, "{t}: {}", m.turned(t).to_degrees());
        }
        assert_eq!(Movement::default().turned(1.0), 0.0);
    }

    #[test]
    fn both() {
        let text = "2\nA.txt\nB.txt\n3\n1\n0\n0\n17\n1\n1\nBehaviors\\b.hkx\n1\nBite\n7\n1\n0\n0\n2\npre:Hit:0.25\nHitFrame:0.5\n\n\n\n\n\n9\n7\n1\n2\n0.5 0 10 0\n1 0 30 0\n1\n1 0 0 0 1\n\n\n";
        let b = clips_of(text, "Actors\\B\\b.hkx").unwrap().unwrap();
        let (c, m) = b.find("bite").unwrap();
        assert_eq!(c.events, [("pre:Hit".to_string(), 0.25), ("HitFrame".to_string(), 0.5)]);
        assert_eq!([m.unwrap().at(0.25), m.unwrap().at(0.75), m.unwrap().whole()], [[0.0, 5.0, 0.0], [0.0, 20.0, 0.0], [0.0, 30.0, 0.0]]);
        assert_eq!(clips_of(text, "a.hkx").unwrap(), Some(Clips::default()));
        assert_eq!(clips_of(text, "c.hkx").unwrap(), None);
        assert!(clips_of("5\n", "c").is_err());

        let sets = "1\nBData\\B.txt\n1\nBow.txt\nV3\n1\nequip\n1\niHand\n1\n2\n1\nattackStart\n1\n2\nx\ny\n1\n1\n2\n3\n";
        let want = Attack { event: "attackStart".into(), mirrored: true, clips: vec!["x".into(), "y".into()] };
        assert_eq!(sets_of(sets, "b.hkx").unwrap(), [EquipSet { name: "Bow".into(), needs: vec![("iHand".into(), 1, 2)], attacks: vec![want] }]);
    }
}
