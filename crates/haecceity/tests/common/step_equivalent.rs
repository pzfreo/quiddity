//! Two STEP files equivalent as data, not bytes: the same instances, names and attribute
//! structure; strings, enumerations, references, integers and binaries exact; reals within a
//! relative tolerance (#406, #407: a written file is compared by its content, so that a last
//! bit another platform's arithmetic leaves does not fail it).

use haecceity::p21::{Attribute, Document, RawEntity};

/// Panics, naming the first differing instance and attribute, unless `committed` and `written`
/// are equivalent: header and DATA records alike, reals within `tolerance` relative to the
/// larger magnitude (with a floor of 1e-12 absolute).
pub fn assert_step_equivalent(committed: &[u8], written: &[u8], tolerance: f64) {
    if let Err(at) = step_equivalent(committed, written, tolerance) {
        panic!("not equivalent: {at}");
    }
}

/// Where `a` and `b` first differ, or `Ok` when they are equivalent (see
/// [`assert_step_equivalent`]).
pub fn step_equivalent(a: &[u8], b: &[u8], tolerance: f64) -> Result<(), String> {
    let a = Document::parse(a.to_vec()).map_err(|e| format!("committed does not parse: {e}"))?;
    let b = Document::parse(b.to_vec()).map_err(|e| format!("written does not parse: {e}"))?;
    let (ha, hb) = (a.header(), b.header());
    if ha.len() != hb.len() {
        return Err(format!("header: {} records against {}", ha.len(), hb.len()));
    }
    for (i, (x, y)) in ha.iter().zip(hb).enumerate() {
        record(x, y, tolerance).map_err(|e| format!("header record {i}: {e}"))?;
    }
    let (ia, ib): (Vec<u64>, Vec<u64>) = (a.ids().collect(), b.ids().collect());
    if let Some((x, y)) = ia.iter().zip(&ib).find(|(x, y)| x != y) {
        return Err(format!("instance ids differ: #{x} against #{y}"));
    }
    if ia.len() != ib.len() {
        return Err(format!("{} instances against {}", ia.len(), ib.len()));
    }
    for id in ia {
        let (x, y) = (a.get(id).unwrap(), b.get(id).unwrap());
        record(x, y, tolerance).map_err(|e| format!("#{id}: {e}"))?;
    }
    Ok(())
}

fn record(a: &RawEntity, b: &RawEntity, tolerance: f64) -> Result<(), String> {
    match (a, b) {
        (
            RawEntity::Simple {
                name: n,
                attributes: x,
                ..
            },
            RawEntity::Simple {
                name: m,
                attributes: y,
                ..
            },
        ) => {
            if n != m {
                return Err(format!("{n} against {m}"));
            }
            attributes(x, y, tolerance).map_err(|e| format!("{n} {e}"))
        }
        (RawEntity::Complex { parts: x, .. }, RawEntity::Complex { parts: y, .. }) => {
            if x.len() != y.len() {
                return Err(format!("{} parts against {}", x.len(), y.len()));
            }
            for (p, q) in x.iter().zip(y) {
                if p.name != q.name {
                    return Err(format!("part {} against {}", p.name, q.name));
                }
                attributes(&p.attributes, &q.attributes, tolerance)
                    .map_err(|e| format!("{} {e}", p.name))?;
            }
            Ok(())
        }
        _ => Err("simple against complex".into()),
    }
}

fn attributes(a: &[Attribute], b: &[Attribute], tolerance: f64) -> Result<(), String> {
    if a.len() != b.len() {
        return Err(format!("{} attributes against {}", a.len(), b.len()));
    }
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        value(x, y, tolerance).map_err(|e| format!("attribute {i}: {e}"))?;
    }
    Ok(())
}

fn value(a: &Attribute, b: &Attribute, tolerance: f64) -> Result<(), String> {
    match (a, b) {
        (Attribute::Real(x), Attribute::Real(y)) => {
            let allowed = (tolerance * x.abs().max(y.abs())).max(1e-12);
            if (x - y).abs() <= allowed {
                Ok(())
            } else {
                Err(format!("{x:?} against {y:?}"))
            }
        }
        (Attribute::List(x), Attribute::List(y)) => attributes(x, y, tolerance),
        (
            Attribute::Typed {
                type_name: s,
                value: x,
            },
            Attribute::Typed {
                type_name: t,
                value: y,
            },
        ) => {
            if s != t {
                return Err(format!("{s} against {t}"));
            }
            value(x, y, tolerance).map_err(|e| format!("{s}({e})"))
        }
        _ if a == b => Ok(()),
        _ => Err(format!("{a:?} against {b:?}")),
    }
}
