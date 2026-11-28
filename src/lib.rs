//! Quiddity: deterministic, geometry-only manufacturing feature recognition for STEP B-rep
//! models. See the README for the command line and the recognition document.
//!
//! The recognisers ([`features`]) stand on the geometry kernel, [`haecceity`], re-exported as
//! [`kernel`]. [`pmi_json`] is the versioned JSON form of the kernel's semantic PMI model, the
//! `quiddity parts` / `quiddity pmi` process boundary.

// Public types are `#[non_exhaustive]` so a new field or variant is not a breaking change; a type
// that must stay exhaustive carries an `allow` stating why.
#![cfg_attr(not(test), warn(clippy::exhaustive_structs, clippy::exhaustive_enums))]

mod engine;
pub use engine::*;

#[cfg(test)]
extern crate self as quiddity;
#[cfg(test)]
#[path = "../tests/internal/mod.rs"]
mod regression_tests;

pub mod dimensioning;
