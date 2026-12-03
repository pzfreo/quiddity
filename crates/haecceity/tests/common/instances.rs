//! The STEP instances a read item states (`"instances"`) are provenance of the file that was
//! read, not part of the item: a JSON → STEP → JSON comparison drops them, since a file that is
//! written and read again states its own instance numbers.

use serde_json::Value;

/// `document` (`haecceity.pmi/1`) without any item's `"instances"`.
pub fn without_instances(mut document: Value) -> Value {
    for c in ["datum_targets", "datums", "dimensions", "tolerances"] {
        if let Some(items) = document["pmi"][c].as_array_mut() {
            for item in items {
                if let Some(o) = item.as_object_mut() {
                    o.remove("instances");
                }
            }
        }
    }
    document
}
