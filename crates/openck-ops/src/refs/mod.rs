//! References between forms of a plugin set.
//!
//! - **Use Report** (as in the CK): for a form, which records refer to it ([`RefIndex::uses`]).
//! - **Broken references**: FormIDs pointing to a form that is not in the set ([`RefIndex::broken`]),
//!   the basis of the save checks.
//!
//! References are taken from the schema's FormID fields (`openck-model`, [`openck_model::FormRef`]); subrecords the
//! model left as bytes are not examined: their number is in [`Stats::raw_subrecords`].

use std::collections::HashMap;

use openck_esp::{FormId, Record};
use openck_model::{FormLookup, Options, decode_opts};
use openck_plugins::{GlobalId, PluginSet};

/// Which record versions to take into account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Only the winning versions of forms: what the game sees (and the CK's Use Report).
    Winners,
    /// All versions, including overridden ones.
    AllVersions,
}

/// Who refers: the record of form `form` in plugin `plugin` (index in the set).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Referrer {
    pub plugin: u16,
    pub form: GlobalId,
    /// The referring record's type.
    pub sig: [u8; 4],
    /// The form is the referrer's `NAME`: for a placed reference, its base object.
    pub base: bool,
}

/// A reference to a form that is not in the set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken {
    pub from: Referrer,
    /// Signature of the subrecord with the reference.
    pub sig: [u8; 4],
    pub target: GlobalId,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub records: usize,
    /// Total references (without repeats within a record and without self-references).
    pub refs: usize,
    /// Subrecords left as bytes (references in them are not visible).
    pub raw_subrecords: usize,
    /// Records of types missing from the schema.
    pub unknown_records: usize,
    /// References to engine forms (FormIDs below [`HARDCODED_END`] that are not in the files).
    pub hardcoded_refs: usize,
}

/// FormIDs `00000000..00000800` are reserved for engine forms: some of them are in Skyrim.esm, some
/// only in the engine (PlayerRef `00000014`). A reference to such a form is not considered broken.
pub const HARDCODED_END: u32 = 0x800;

#[derive(Debug, Default)]
pub struct RefIndex {
    uses: HashMap<GlobalId, Vec<Referrer>>,
    pub broken: Vec<Broken>,
    pub stats: Stats,
}

impl RefIndex {
    /// Build an index over the set. Records are parsed in parallel.
    pub fn build(set: &PluginSet, scope: Scope) -> RefIndex {
        match scope {
            Scope::Winners => Self::build_by(set, &|p, g| set.winner(g).map(|(w, _)| w) == Some(p)),
            Scope::AllVersions => Self::build_by(set, &|_, _| true),
        }
    }

    /// Build an index over the record versions `keep(plugin, form)` chooses: an editor takes the masters once and
    /// the active plugin after every edit.
    pub fn build_by(set: &PluginSet, keep: &(dyn Fn(usize, GlobalId) -> bool + Sync)) -> RefIndex {
        // Jobs: (plugin, its records) in chunks, so the threads are loaded evenly.
        let mut jobs: Vec<(usize, Vec<&Record>)> = Vec::new();
        for (p, l) in set.plugins.iter().enumerate() {
            let recs = l.plugin.records();
            for chunk in recs.chunks(20_000) {
                jobs.push((p, chunk.to_vec()));
            }
        }
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let parts: Vec<Part> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    s.spawn(|| {
                        let mut part = Part::default();
                        loop {
                            let j = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some((p, recs)) = jobs.get(j) else { break };
                            scan(set, *p, recs, keep, &mut part);
                        }
                        part
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let mut idx = RefIndex::default();
        for part in parts {
            for (t, r) in part.edges {
                idx.uses.entry(t).or_default().push(r);
            }
            idx.broken.extend(part.broken);
            idx.stats.records += part.stats.records;
            idx.stats.refs += part.stats.refs;
            idx.stats.raw_subrecords += part.stats.raw_subrecords;
            idx.stats.unknown_records += part.stats.unknown_records;
            idx.stats.hardcoded_refs += part.stats.hardcoded_refs;
        }
        for v in idx.uses.values_mut() {
            v.sort_unstable();
        }
        idx.broken
            .sort_unstable_by_key(|b| (b.from, b.target, b.sig));
        idx
    }

    /// Who refers to a form (in plugin and FormID order).
    pub fn uses(&self, target: GlobalId) -> &[Referrer] {
        self.uses.get(&target).map_or(&[], Vec::as_slice)
    }

    /// The number of forms someone refers to.
    pub fn targets(&self) -> usize {
        self.uses.len()
    }
}

#[derive(Default)]
struct Part {
    edges: Vec<(GlobalId, Referrer)>,
    broken: Vec<Broken>,
    stats: Stats,
}

fn scan(set: &PluginSet, p: usize, recs: &[&Record], keep: &(dyn Fn(usize, GlobalId) -> bool + Sync), out: &mut Part) {
    let l = &set.plugins[p];
    let lookup = |id: u32| {
        set.winner(set.to_global(p, FormId(id)))
            .map(|(_, r)| r.sig().0)
    };
    let opts = Options {
        localized: l.plugin.flags().has(openck_esp::RecordFlags::LOCALIZED),
        lookup: Some(&lookup as FormLookup),
    };
    let mut seen: Vec<GlobalId> = Vec::new();
    for rec in recs {
        let g = set.to_global(p, rec.form_id());
        if !keep(p, g) {
            continue;
        }
        out.stats.records += 1;
        let Ok(Some(v)) = decode_opts(rec, &opts) else {
            out.stats.unknown_records += 1;
            continue;
        };
        out.stats.raw_subrecords += v.raw_count();
        seen.clear();
        let refs = v.form_refs();
        let name = refs.iter().find(|r| r.sig == *b"NAME").map(|r| r.id);
        for r in refs {
            let from = Referrer { plugin: p as u16, form: g, sig: rec.sig().0, base: name == Some(r.id) };
            let t = set.to_global(p, FormId(r.id));
            if t == g || seen.contains(&t) {
                continue;
            }
            seen.push(t);
            out.stats.refs += 1;
            out.edges.push((t, from));
            if set.winner(t).is_some() {
                continue;
            }
            if t.0 < HARDCODED_END {
                out.stats.hardcoded_refs += 1;
            } else {
                out.broken.push(Broken {
                    from,
                    sig: r.sig,
                    target: t,
                });
            }
        }
    }
}
