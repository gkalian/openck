//! Skyrim SE plugin container: TES4 + GRUP tree + records + subrecords.
//!
//! The main invariant (docs/decisions/0006-lossless-save.md): a file read and written without
//! changes is byte-identical. For this a record keeps its body **as on disk** (compressed
//! included) until it is replaced via [`Record::set_fields`]. Group sizes are recomputed on
//! write; everything else in the headers is kept as fields and written back as it was.
//!
//! Format: docs/formats/plugin.md.

mod error;
mod field;
mod group;
mod index;
mod layout;
mod offsets;
mod order;
mod plugin;
mod record;
mod save;
mod sig;
mod tes4;

pub use error::{Error, Result};
pub use field::{Field, decode_fields, encode_fields};
pub use group::{Group, GroupHeader, GroupType};
pub use index::{RecordIndex, RecordPath};
pub use layout::{
    CellPlace, REF_TYPES, RefGroup, Removed, cell_grid, exterior_block, interior_block,
    is_nested_type,
};
pub use order::{TOP_GROUP_ORDER, top_group_rank};
pub use plugin::{Entry, Plugin};
pub use record::{Body, Record, RecordFlags, RecordHeader};
pub use save::{Backups, save_atomic};
pub use sig::{FormId, Sig};
pub use tes4::{HeaderChanges, Hedr, ONAM_TYPES, ObjectIds, read_header};

/// Size of a record and group header.
pub const HEADER_LEN: usize = 24;
