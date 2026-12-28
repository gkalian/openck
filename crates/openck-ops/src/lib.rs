//! Whole-plugin operations: save checks, cleaning, merging, ESL, Use Report, assets.
//!
//! Parts (former crates): [`check`] (`openck-check`), [`clean`] (`openck-clean`), [`merge`] (`openck-merge`), [`esl`] (`openck-esl`), [`refs`] (`openck-refs`), [`assets`] (`openck-assets`), [`export`].

pub mod check;
pub mod clean;
pub mod merge;
pub mod esl;
pub mod refs;
pub mod assets;
pub mod export;
