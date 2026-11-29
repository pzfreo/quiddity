//! Shared helpers for the internal regression tests.

#![allow(dead_code)]

mod references;
pub use references::*;

use std::path::PathBuf;

use serde_json::Value;

/// The records only one side has, and — when both sides have the same count — the fields that
/// differ between records in the same position, for failure messages precise enough to pin a
/// known divergence to.
pub fn diff(got: &Value, want: &Value) -> String {
    let (Some(g), Some(w)) = (got.as_array(), want.as_array()) else {
        return format!("\n  got  {got}\n  want {want}");
    };
    let only = |a: &Vec<Value>, b: &Vec<Value>| -> Vec<String> {
        a.iter()
            .filter(|x| !b.iter().any(|y| same(x, y)))
            .map(|x| x.to_string())
            .collect()
    };
    format!(
        "{}\n  only got  {}\n  only want {}",
        diff_summary(got, want),
        only(g, w).join("\n            "),
        only(w, g).join("\n            ")
    )
}

/// The head of [`diff`]: the record counts and, when they are equal, the fields that differ
/// (`3 vs 3 records, fields {"location"}`).
pub fn diff_summary(got: &Value, want: &Value) -> String {
    let (Some(g), Some(w)) = (got.as_array(), want.as_array()) else {
        return "not record lists".to_owned();
    };
    let mut fields = std::collections::BTreeSet::new();
    if g.len() == w.len() {
        for (x, y) in g.iter().zip(w) {
            if let (Some(x), Some(y)) = (x.as_object(), y.as_object()) {
                fields.extend(
                    x.keys()
                        .filter(|k| !y.get(*k).is_some_and(|v| same(&x[*k], v)))
                        .cloned(),
                );
            }
        }
    }
    format!("{} vs {} records, fields {fields:?}", g.len(), w.len())
}

/// Integration tests ensure Cargo builds this binary; unit tests locate it beside deps/.
pub fn quiddity_binary() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("quiddity{}", std::env::consts::EXE_SUFFIX))
}
