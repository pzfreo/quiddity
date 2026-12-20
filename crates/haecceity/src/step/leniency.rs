//! A single retry for geometry the normal reader dropped (#789).
use super::{Part, RecordGraph, StepError};
use crate::express::{TARGET, Ty, TypeDef};
use crate::p21::{Attribute as A, Document, Edit, RawEntity, simple};
use std::collections::{HashMap, HashSet};

/// BREP_WITH_VOIDS id -> original plain shell id at each void position, if any.
pub(super) type PlainVoids = HashMap<u64, Vec<Option<u64>>>;

/// step-io's scene silently skips complex face references. Rewrite only the
/// exact external mapping, keeping the instance number and all four values.
pub(super) fn mapped_faces(bytes: &[u8]) -> Result<Option<Vec<u8>>, StepError> {
    let error = |e: crate::p21::P21Error| StepError::Parse(e.to_string());
    let doc = Document::parse(bytes.to_vec()).map_err(error)?;
    let mut edit = Edit::new();
    for (id, record) in doc.iter() {
        let RawEntity::Complex { parts, .. } = record else {
            continue;
        };
        let mut leaves: Vec<_> = parts
            .iter()
            .filter(|p| p.name != "GEOMETRIC_REPRESENTATION_ITEM" || !p.attributes.is_empty())
            .map(|p| (p.name.as_str(), p.attributes.as_slice()))
            .collect();
        leaves.sort_unstable_by_key(|p| p.0);
        let (kind, rest) = match leaves.as_slice() {
            [("ADVANCED_FACE", []), rest @ ..] => ("ADVANCED_FACE", rest),
            rest => ("FACE_SURFACE", rest),
        };
        if let [
            ("FACE", [bounds]),
            ("FACE_SURFACE", [surface, sense]),
            ("REPRESENTATION_ITEM", [name]),
            ("TOPOLOGICAL_REPRESENTATION_ITEM", []),
        ] = rest
        {
            let attrs = vec![name.clone(), bounds.clone(), surface.clone(), sense.clone()];
            edit.replace(id, simple(kind, attrs));
        }
    }
    (!edit.is_empty())
        .then(|| doc.apply(&edit).map(|w| w.bytes).map_err(error))
        .transpose()
}

/// A candidate only. The assembled shell still has to pass `orient`.
pub(super) fn plain_shell(graph: &impl RecordGraph, target: u64) -> bool {
    graph.kind(target) == Some("CLOSED_SHELL")
}

pub(super) fn exact_real(n: i64) -> bool {
    // Compare in i128 so a rounded i64::MAX cannot saturate back to itself.
    (n as f64) as i128 == i128::from(n)
}

/// step-io already normalizes scalar REALs and missing required labels. Its
/// list reader is strict. Follow only declared aggregate and defined types,
/// never infer a type from a neighbour, a SELECT or the spelling of a value.
pub(super) fn real_lists(name: &str, complex: bool) -> Vec<Option<usize>> {
    fn depth(ty: Ty) -> Option<usize> {
        match ty {
            Ty::Real => Some(0),
            Ty::Aggregate(list) => Some(1 + depth(list.of)?),
            Ty::Named(name) => match &TARGET.type_decl(name)?.def {
                TypeDef::Defined(base) => depth(*base),
                _ => None,
            },
            _ => None,
        }
    }
    if complex {
        TARGET.entity(name).map_or_else(Vec::new, |e| {
            e.attributes.iter().map(|a| depth(a.ty)).collect()
        })
    } else {
        TARGET
            .explicit_attributes(name)
            .unwrap_or_default()
            .iter()
            .map(|s| {
                if !s.derived && s.redeclared.is_empty() {
                    depth(s.ty)
                } else {
                    None
                }
            })
            .collect()
    }
}

fn repair_lists(name: &str, complex: bool, attributes: &mut [A]) {
    fn promote(value: &mut A, depth: usize) {
        match value {
            A::List(items) if depth > 0 => {
                for item in items {
                    promote(item, depth - 1);
                }
            }
            A::Integer(n) if depth == 0 && exact_real(*n) => *value = A::Real(*n as f64),
            _ => {}
        }
    }
    let depths = real_lists(name, complex);
    if attributes.len() == depths.len() {
        for (value, depth) in attributes.iter_mut().zip(depths) {
            if let Some(n @ 1..) = depth {
                promote(value, n);
            }
        }
    }
}

pub(super) fn repair(
    bytes: &[u8],
    graph: &impl RecordGraph,
    report: &step_io::Report,
    source_max: u64,
) -> Option<(Vec<u8>, PlainVoids)> {
    let mut edit = Edit::new();
    let mut plain = PlainVoids::new();
    for &(id, _) in &report.dropped {
        let Some(original) = graph.record(id) else {
            continue;
        };
        let mut record = original.as_ref().clone();
        match &mut record {
            RawEntity::Simple {
                name, attributes, ..
            } if name == "BREP_WITH_VOIDS" => {
                let [_, A::EntityRef(outer), A::List(voids)] = attributes.as_mut_slice() else {
                    continue;
                };
                let mut shells = vec![None; voids.len()];
                let mut seen = HashSet::from([*outer]);
                for (v, shell) in voids.iter_mut().zip(&mut shells) {
                    let A::EntityRef(target) = *v else {
                        return None;
                    };
                    if !seen.insert(target) {
                        return None;
                    }
                    if plain_shell(graph, target) {
                        // Forward transports the faces as written. Only orient() decides
                        // the sense, after placement, topology and trims are available.
                        *shell = Some(target);
                        let attrs = vec![
                            A::String(String::new()),
                            A::Derived,
                            A::EntityRef(target),
                            A::Enum("T".into()),
                        ];
                        *v = edit.add(simple("ORIENTED_CLOSED_SHELL", attrs)).to_ref();
                    }
                }
                if shells.iter().any(Option::is_some) {
                    plain.insert(id, shells);
                }
            }
            RawEntity::Simple {
                name, attributes, ..
            } => repair_lists(name, false, attributes),
            RawEntity::Complex { parts, .. } => {
                for part in parts {
                    repair_lists(&part.name, true, &mut part.attributes);
                }
            }
        }
        if record != *original {
            edit.replace(id, record);
        }
    }
    if edit.is_empty() {
        return None;
    }
    let doc = Document::parse(bytes.to_vec()).ok()?;
    let written = doc.apply_above(&edit, source_max).ok()?;
    // An added wrapper must not accidentally resolve an existing dangling reference.
    let free = written.ids.values().all(|&id| doc.referrers(id).is_empty());
    free.then_some((written.bytes, plain))
}

/// Disconnected boundaries can have opposite signs. Their sum cannot
/// establish a common sense. Sharing an edge with another shell is also
/// ambiguous, even if the edge uses balance within this one.
fn connected(part: &Part, faces: &[usize]) -> bool {
    let mut seen = HashSet::new();
    let mut stack = faces.first().copied().into_iter().collect::<Vec<_>>();
    while let Some(face) = stack.pop() {
        if seen.insert(face) {
            stack.extend(part.neighbours(face));
        }
    }
    seen.len() == faces.len() && faces.iter().all(|f| seen.contains(f))
}

/// Require closure in the void itself, not just across the solid. Use the
/// same volume margin as #607, reversing a positive shell with its wires.
pub(super) fn orient(
    part: &mut Part,
    solid: usize,
    shells: &[Option<u64>],
) -> Result<(), StepError> {
    let signed_volume = |part: &Part, faces: &[usize]| {
        part.shell_mass_by_raw(faces)
            .filter(|&(v, a)| v.is_finite() && a > 0.0 && v.abs() > 1e-6 * a.powf(1.5))
            .map(|(v, _)| v)
    };
    let voids: Vec<_> = part
        .declared_void_faces(solid)
        .into_iter()
        .map(<[usize]>::to_vec)
        .collect();
    for (faces, &shell) in voids.iter().zip(shells) {
        let Some(id) = shell else { continue };
        let refuse = |why: &str| StepError::Incomplete(format!("void #{id} {why}"));
        if !part.check_shell(faces) {
            return Err(refuse("is open or has unresolved topology"));
        }
        if !connected(part, faces) {
            return Err(refuse(
                "is disconnected or shares an edge with another shell",
            ));
        }
        for &f in faces {
            part.align_void_cone(f);
        }
        let v =
            signed_volume(part, faces).ok_or_else(|| refuse("has no reliable signed volume"))?;
        if v < 0.0 {
            continue;
        }
        part.reverse_faces(faces, true);
        if !signed_volume(part, faces).is_some_and(|v| v < 0.0) {
            return Err(refuse("does not measure negative after reversal"));
        }
        part.record_input_repair(format!("solid {solid}: plain void #{id} reversed"));
    }
    Ok(())
}
