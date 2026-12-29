//! Clean Plugin, like "Quick Auto Clean" in xEdit:
//!
//! - **ITM** (Identical To Master): an override equal to the version it overrides in the plugin's masters
//!   (the last one in load order among the masters). Compared: contents (after decompression, FormIDs in
//!   the global space), flags (except "compressed") and the place in the group tree (cell/topic/world for
//!   references, landscape, navmeshes, dialogue responses: moving to another cell changes only the group).
//!   CELL/WRLD/DIAL with children in the plugin are not removed.
//! - **UDR** (Undeleted and Disabled References): a deleted reference to a master object breaks scripts
//!   and saves. The fix is as in xEdit: clear "deleted", set "initially disabled", enable parent is the
//!   player (`PlayerRef`) with the opposite state, and a temporary reference is lowered to Z = −30000.
//! - Deleted navmeshes and other deleted records are only reported: they cannot be fixed automatically.

use std::collections::HashMap;

use openck_esp::{Entry, FormId, GroupType, Plugin, REF_TYPES, Record, RecordFlags, Sig};
use openck_lang::pick;
use openck_model::{Item, Options, RecordValue, decode_opts, decode_value, encode_value, sub_def};
use openck_plugins::{GlobalId, PluginSet};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Model(#[from] openck_model::Error),
    #[error("{sig} {id}: {what}")]
    Fix {
        sig: Sig,
        id: FormId,
        what: &'static str,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Reference record flag "initially disabled".
pub const INITIALLY_DISABLED: u32 = 0x800;
/// Reference flag "persistent".
pub const PERSISTENT: u32 = 0x400;
/// FormID of PlayerRef in Skyrim.esm.
pub const PLAYER_REF: u32 = 0x14;
/// Where xEdit lowers a disabled temporary reference.
pub const UDR_Z: f32 = -30000.0;

/// A found record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub sig: Sig,
    /// FormID in the plugin (local).
    pub local: FormId,
    pub form: GlobalId,
    /// Index in the set of the plugin whose version was compared (for an override).
    pub master: Option<usize>,
}

/// Why an ITM is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// The CELL/WRLD/DIAL has children in the plugin (references, cells, responses).
    HasChildren,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub plugin: usize,
    /// ITMs that can be removed.
    pub itm: Vec<Hit>,
    /// ITMs that must be kept.
    pub itm_kept: Vec<(Hit, Keep)>,
    /// Deleted references to master objects (fixable).
    pub udr: Vec<Hit>,
    /// Deleted master navmeshes: they break navigation; can only be fixed by hand.
    pub deleted_navmesh: Vec<Hit>,
    /// Other deleted master records (not references, not navmeshes).
    pub deleted_other: Vec<Hit>,
}

/// A plugin record and its context in the tree.
struct Placed<'a> {
    rec: &'a Record,
    /// Parent groups that define the place: (type, label) for G1/G6/G7/G8/G9 (labels are local FormIDs).
    place: Vec<(GroupType, u32)>,
    /// All records in the child groups (G1 of WRLD, G6 of CELL, G7 of DIAL), recursively.
    children: Vec<FormId>,
}

fn placed(plugin: &Plugin) -> HashMap<FormId, Placed<'_>> {
    fn records_in(es: &[Entry], out: &mut Vec<FormId>) {
        for e in es {
            match e {
                Entry::Record(r) => out.push(r.form_id()),
                Entry::Group(g) => records_in(&g.entries, out),
            }
        }
    }
    fn go<'a>(
        es: &'a [Entry],
        stack: &mut Vec<(GroupType, u32)>,
        out: &mut HashMap<FormId, Placed<'a>>,
    ) {
        for (i, e) in es.iter().enumerate() {
            match e {
                Entry::Record(r) => {
                    let mut children = Vec::new();
                    if let Some(Entry::Group(g)) = es.get(i + 1)
                        && matches!(
                            g.header.group_type,
                            GroupType::WorldChildren
                                | GroupType::CellChildren
                                | GroupType::TopicChildren
                        )
                        && g.header.label_form_id() == r.form_id()
                    {
                        records_in(&g.entries, &mut children);
                    }
                    out.entry(r.form_id()).or_insert(Placed {
                        rec: r,
                        place: stack.clone(),
                        children,
                    });
                }
                Entry::Group(g) => {
                    let t = g.header.group_type;
                    let keep = matches!(
                        t,
                        GroupType::WorldChildren
                            | GroupType::CellChildren
                            | GroupType::TopicChildren
                            | GroupType::CellPersistent
                            | GroupType::CellTemporary
                    );
                    if keep {
                        stack.push((t, g.header.label_form_id().0));
                    }
                    go(&g.entries, stack, out);
                    if keep {
                        stack.pop();
                    }
                }
            }
        }
    }
    let mut out = HashMap::new();
    go(&plugin.entries, &mut Vec::new(), &mut out);
    out
}

/// Find ITM, UDR and deleted records in plugin `p` of the set (lstrings compared by ID).
pub fn analyze(set: &PluginSet, p: usize) -> Report {
    analyze_with(set, p, &Compare::default())
}

/// The same with comparison settings.
pub fn analyze_with(set: &PluginSet, p: usize, cmp: &Compare) -> Report {
    let mine = placed(&set.plugins[p].plugin);
    let mut cache: HashMap<usize, HashMap<FormId, Placed>> = HashMap::new();
    let mut report = Report {
        plugin: p,
        ..Default::default()
    };
    let masters = &set.plugins[p].masters;
    let mut ids: Vec<&FormId> = mine.keys().collect();
    ids.sort();
    for local in ids {
        let me = &mine[local];
        let g = set.to_global(p, *local);
        // The version the plugin overrides: the last one in load order among its masters.
        let q = set.chain(g).into_iter().rfind(|q| masters.contains(q));
        let hit = Hit {
            sig: me.rec.sig(),
            local: *local,
            form: g,
            master: q,
        };
        let Some(q) = q else { continue };
        let deleted = me.rec.header.flags.has(RecordFlags::DELETED);
        if deleted {
            let sig = me.rec.sig();
            if REF_TYPES.contains(&sig) {
                report.udr.push(hit);
            } else if sig == Sig(*b"NAVM") {
                report.deleted_navmesh.push(hit);
            } else {
                report.deleted_other.push(hit);
            }
            continue;
        }
        let theirs = cache
            .entry(q)
            .or_insert_with(|| placed(&set.plugins[q].plugin));
        let Some(lq) = set.to_local(q, g) else {
            continue;
        };
        let Some(other) = theirs.get(&lq) else {
            continue;
        };
        if !same_place(set, p, &me.place, q, &other.place)
            || !same_record_with(set, p, me.rec, q, other.rec, cmp)
        {
            continue;
        }
        if me.children.is_empty() {
            report.itm.push(hit);
        } else {
            report.itm_kept.push((hit, Keep::HasChildren));
        }
    }
    // An ITM parent all of whose descendants are removed (ITM) would be left without children after cleaning, so it is
    // removed too (as xEdit does). Repeat while anything changes (world → cell → references).
    loop {
        let removable: std::collections::HashSet<FormId> =
            report.itm.iter().map(|h| h.local).collect();
        let (free, kept): (Vec<_>, Vec<_>) = report.itm_kept.drain(..).partition(|(h, _)| {
            mine[&h.local]
                .children
                .iter()
                .all(|c| removable.contains(c))
        });
        report.itm_kept = kept;
        if free.is_empty() {
            break;
        }
        report.itm.extend(free.into_iter().map(|(h, _)| h));
    }
    report.itm.sort_by_key(|h| h.local);
    report
}

fn same_place(
    set: &PluginSet,
    p: usize,
    a: &[(GroupType, u32)],
    q: usize,
    b: &[(GroupType, u32)],
) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.0 == y.0 && set.to_global(p, FormId(x.1)) == set.to_global(q, FormId(y.1))
        })
}

/// String text of a localized plugin: (plugin index in the set, record type, subrecord, ID) → bytes.
/// For comparison: string IDs differ between files, xEdit compares the texts.
pub type LStrings<'a> = &'a (dyn Fn(usize, [u8; 4], [u8; 4], u32) -> Option<Vec<u8>> + Sync);

/// Comparison settings.
#[derive(Clone, Copy, Default)]
pub struct Compare<'a> {
    /// String texts of localized plugins (for example, via `openck-data::PluginStrings`). Without them
    /// lstrings are compared by ID.
    pub lstrings: Option<LStrings<'a>>,
}

/// Subrecords xEdit ignores when comparing: the CK does not keep them up to date.
/// Subrecords xEdit does not compare (`cpIgnore` in wbDefinitionsTES5.pas): leftovers and counters the CK keeps
/// itself.
const IGNORED: &[([u8; 4], [u8; 4])] = &[
    (*b"WRLD", *b"OFST"),
    (*b"WRLD", *b"NNAM"),
    (*b"DIAL", *b"TIFC"),
    (*b"CELL", *b"LNAM"),
    (*b"CSTY", *b"CSMD"),
    (*b"PERK", *b"PRKF"),
    (*b"MESG", *b"INAM"),
    (*b"MATO", *b"DNAM"),
    (*b"TACT", *b"PNAM"),
    (*b"TACT", *b"FNAM"),
    (*b"REFR", *b"XPTL"),
    (*b"REFR", *b"XMBP"),
    (*b"REFR", *b"SCHR"),
    (*b"REFR", *b"SCTX"),
    (*b"SOUN", *b"FNAM"),
    (*b"SOUN", *b"SNDD"),
    (*b"WATR", *b"MNAM"),
];

/// Whether records are the same in substance (like ITM in xEdit): flags without "compressed", FormIDs in the global
/// space, subrecords in schema order, without unused bytes, order of sorted arrays and subrecords xEdit ignores (`IGNORED`);
/// lstrings by text if `cmp.lstrings` is given.
pub fn same_record(set: &PluginSet, p: usize, a: &Record, q: usize, b: &Record) -> bool {
    same_record_with(set, p, a, q, b, &Compare::default())
}

pub fn same_record_with(
    set: &PluginSet,
    p: usize,
    a: &Record,
    q: usize,
    b: &Record,
    cmp: &Compare,
) -> bool {
    let mask = !RecordFlags::COMPRESSED;
    if a.sig() != b.sig() || a.header.flags.0 & mask != b.header.flags.0 & mask {
        return false;
    }
    let (Ok(x), Ok(y)) = (a.decompressed(), b.decompressed()) else {
        return false;
    };
    // If the local FormIDs of both files mean the same thing (q's masters are the start of p's masters, followed
    // by q itself in p) and localization is the same, matching bytes settle it.
    let (mp, mq) = (&set.plugins[p].masters, &set.plugins[q].masters);
    let compatible = mq.len() < mp.len() && mp[..mq.len()] == mq[..] && mp[mq.len()] == q;
    if compatible && x == y {
        return true;
    }
    let sig = a.sig().0;
    let decode = |pl: usize, r: &Record| -> Option<RecordValue> {
        let localized = set.plugins[pl].plugin.flags().has(RecordFlags::LOCALIZED);
        let mut v = decode_opts(
            r,
            &Options {
                localized,
                lookup: None,
            },
        )
        .ok()??;
        v.map_form_ids(|id| set.to_global(pl, FormId(id)).0);
        let def = v.def;
        v.items.retain(|it| match it {
            Item::Sub { path, .. } | Item::Raw { path, .. } => {
                let s = sub_def(def, path).map(|d| d.sig);
                !IGNORED.iter().any(|(r, sub)| *r == sig && Some(*sub) == s)
            }
            Item::Unknown(_) => true,
        });
        if let Some(resolve) = cmp.lstrings {
            for it in &mut v.items {
                if let Item::Sub { path, value } = it
                    && let openck_model::Value::LStringId(id) = value
                    && let Some(sd) = sub_def(def, path)
                    && let Some(text) = resolve(pl, sig, sd.sig, *id)
                {
                    *value = openck_model::Value::Str(text);
                }
            }
        }
        Some(v.canonical())
    };
    match (decode(p, a), decode(q, b)) {
        (Some(va), Some(vb)) => va.items == vb.items,
        _ => false,
    }
}

/// Cleaning result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub removed_itm: usize,
    pub fixed_udr: usize,
}

/// Apply a report to a copy of the plugin: remove ITMs, fix UDRs. Everything else (`itm_kept`, deleted
/// navmeshes and the rest) is left alone. Returns a new plugin; saving is up to the caller.
pub fn clean(set: &PluginSet, report: &Report) -> Result<(Plugin, Cleaned)> {
    let p = report.plugin;
    let mut plugin = set.plugins[p].plugin.clone();
    let mut done = Cleaned::default();
    for h in &report.itm {
        // A parent is removed together with its child group; if the children are already gone, just the record.
        plugin.remove_record(h.local);
    }
    let left = plugin.index();
    done.removed_itm = report
        .itm
        .iter()
        .filter(|h| !left.by_id.contains_key(&h.local))
        .count();
    if report.udr.is_empty() {
        return Ok((plugin, done));
    }
    // PlayerRef in the plugin's local FormIDs: the index of Skyrim.esm among its masters.
    let player = set.plugins[p]
        .masters
        .iter()
        .position(|&m| set.plugins[m].entry.name.eq_ignore_ascii_case("Skyrim.esm"))
        .map(|i| ((i as u32) << 24) | PLAYER_REF);
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let index = plugin.index();
    for h in &report.udr {
        let Some(path) = index.by_id.get(&h.local) else {
            continue;
        };
        let Some(player) = player else {
            return Err(Error::Fix {
                sig: h.sig,
                id: h.local,
                what: pick("Skyrim.esm is not among the masters: the enable parent cannot be set to the player",
                    "Skyrim.esm не среди мастеров — enable parent на игрока не поставить"),
            });
        };
        // A deleted reference's body is usually empty, so the master version is taken in this plugin's FormIDs.
        let master = h.master.expect("UDR — всегда override");
        let theirs = set.record(master, h.form).ok_or(Error::Fix {
            sig: h.sig,
            id: h.local,
            what: pick("the version of the master is missing", "нет версии мастера"),
        })?;
        let rec = plugin.record_at_mut(path).unwrap();
        let opts = Options {
            localized,
            lookup: None,
        };
        let own = decode_opts(rec, &opts)?.ok_or(Error::Fix {
            sig: h.sig,
            id: h.local,
            what: pick("the type is not in the schema", "тип не из схемы"),
        })?;
        // A deleted reference's body is usually empty or has no position; then the master version is taken,
        // with its FormIDs translated to this plugin's local ones.
        let has_data = top_path(&own, *b"DATA").is_some_and(|path| own.get_path(&path).is_some());
        let mut v = if has_data {
            own
        } else {
            let mut v = decode_opts(theirs, &opts)?.ok_or(Error::Fix {
                sig: h.sig,
                id: h.local,
                what: pick("the type is not in the schema", "тип не из схемы"),
            })?;
            let mut bad = false;
            v.map_form_ids(|id| {
                let g = set.to_global(master, FormId(id));
                set.to_local(p, g).map(|f| f.0).unwrap_or_else(|| {
                    bad = true;
                    id
                })
            });
            if bad {
                return Err(Error::Fix {
                    sig: h.sig,
                    id: h.local,
                    what: pick("the version of the master links to a form outside the masters of the plugin",
                        "версия мастера ссылается на форму вне мастеров плагина"),
                });
            }
            v
        };
        // Enable parent: the player, "opposite state" (flag 1), 3 padding bytes.
        let mut xesp = player.to_le_bytes().to_vec();
        xesp.extend_from_slice(&[1, 0, 0, 0]);
        set_raw(&mut v, *b"XESP", &xesp, h)?;
        let persistent = rec.header.flags.has(PERSISTENT) || theirs.header.flags.has(PERSISTENT);
        if !persistent {
            let path = top_path(&v, *b"DATA").ok_or(Error::Fix {
                sig: h.sig,
                id: h.local,
                what: pick("no DATA in the schema", "нет DATA в схеме"),
            })?;
            let sd = sub_def(v.def, &path).unwrap();
            let Some(old) = v.get_path(&path) else {
                return Err(Error::Fix {
                    sig: h.sig,
                    id: h.local,
                    what: pick("no DATA (position)", "нет DATA (позиции)"),
                });
            };
            let mut data = Vec::new();
            encode_value(&sd.value, old, &v.ctx, &mut data)?;
            if data.len() < 12 {
                return Err(Error::Fix {
                    sig: h.sig,
                    id: h.local,
                    what: pick("DATA is shorter than a position", "DATA короче позиции"),
                });
            }
            data[8..12].copy_from_slice(&UDR_Z.to_le_bytes());
            set_raw(&mut v, *b"DATA", &data, h)?;
        }
        rec.header.flags.set(RecordFlags::DELETED, false);
        rec.header.flags.set(INITIALLY_DISABLED, true);
        rec.set_fields(v.fields()?);
        done.fixed_udr += 1;
    }
    Ok((plugin, done))
}

/// Path to the top-level subrecord with signature `sig`.
fn top_path(v: &RecordValue, sig: [u8; 4]) -> Option<Vec<u16>> {
    v.def
        .members
        .iter()
        .position(|m| matches!(m, openck_model::defs::MemberDef::Sub(s) if s.sig == sig))
        .map(|i| vec![i as u16])
}

/// Write subrecord `sig` from bytes (parsed by schema, placed by schema).
fn set_raw(v: &mut RecordValue, sig: [u8; 4], bytes: &[u8], h: &Hit) -> Result<()> {
    let err = |what| Error::Fix {
        sig: h.sig,
        id: h.local,
        what,
    };
    let path = top_path(v, sig).ok_or(err(pick("the subrecord is not in the schema", "подзаписи нет в схеме")))?;
    let sd = sub_def(v.def, &path).unwrap();
    let mut rest = bytes;
    let value = decode_value(&sd.value, &mut rest, &v.ctx)
        .map_err(|_| err(pick("the bytes are not decoded by the schema", "байты не разбираются по схеме")))?;
    // If the subrecord was kept as bytes, remove the old one so there are not two.
    v.items
        .retain(|it| !matches!(it, Item::Raw { path: p, .. } if *p == path));
    v.set_path(&path, value)?;
    Ok(())
}

#[cfg(test)]
mod tests;
