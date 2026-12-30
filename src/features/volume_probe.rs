//! Axis-aligned prism probes (`quiddity._volume_probe.prism_material_fraction` and
//! `prism_is_empty`): how much of an inset box a solid's material fills, answered by
//! [`kernel::volume`](crate::kernel::volume) rather than a boolean.

use super::Context;
use crate::kernel::geom::Bounds;
use crate::kernel::volume::{
    Probe, common_volume_despite_unread_faces as common_volume,
    fills_at_most_despite_unread_faces as fills_at_most, probe_volume,
};

/// OpenCascade cannot construct a volumetric probe at or below this extent (`PRISM_PROBE_FLOOR`).
pub const PRISM_PROBE_FLOOR: f64 = 1e-6;

/// Per axis, the `(low, high)` span of a prism.
pub type Spans = [(f64, f64); 3];

/// A `prism_is_empty` question as bits: solid, spans, inset.
pub(super) type PrismKey = (usize, [[u64; 2]; 3], u64);

internal_entry! {
/// The fraction of the prism, drawn in by *inset* (at most a quarter of each span) on every side,
/// that *solid*'s material fills (`prism_material_fraction`). `None` for a span
/// without positive extent; and where the volume probe cannot answer. A prism too thin to build
/// counts as full: it cannot prove emptiness.
pub fn prism_material_fraction(
    ctx: &Context<'_>,
    solid: usize,
    spans: &Spans,
    inset: f64,
) -> Option<f64> {
    let (size, probe) = inset_prism(spans, inset);
    let smallest = size.iter().copied().fold(f64::INFINITY, f64::min);
    if smallest <= 0.0 {
        return None;
    }
    if smallest <= PRISM_PROBE_FLOOR {
        return Some(1.0);
    }
    let occupied = common_volume(ctx.solid_classifier(solid), &probe)?;
    Some(occupied / (size[0] * size[1] * size[2]))
}
}

/// A limit for `fills_at_most`, which divides by the reconstructed box volume.
/// Recentring the requested spans can change that divisor by a few ulps.
fn box_fraction_limit(requested: f64, actual: f64, limit: f64) -> Option<f64> {
    if !requested.is_normal() || requested <= 0.0 || !actual.is_normal() || actual <= 0.0 {
        return None;
    }
    if requested == actual {
        return Some(limit);
    }
    // Find two adjacent volumes on opposite sides of the original rounded
    // comparison. The product only suggests a candidate. Verify both divisions.
    let guess = requested * limit;
    let last = if guess / requested > limit {
        guess.next_down()
    } else {
        guess
    };
    let first = last.next_up();
    let adjusted = last / actual;
    // Division by either positive volume is monotone. If the new divisor can
    // distinguish these neighbours, the accepted set is exactly the same.
    (last / requested <= limit && first / requested > limit && adjusted < first / actual)
        .then_some(adjusted)
}

internal_entry! {
/// Compare the material fraction to a limit, allowing a partial integral to
/// reject a gap between slot arms. Preserve the fraction query's thin-box and
/// rounding conventions when the bounded comparison is unavailable.
pub fn prism_fraction_at_most(
    ctx: &Context<'_>,
    solid: usize,
    spans: &Spans,
    inset: f64,
    limit: f64,
) -> bool {
    let (size, probe) = inset_prism(spans, inset);
    if size.iter().all(|&s| s > PRISM_PROBE_FLOOR)
        && let Some(volume) = probe_volume(&probe)
        && let Some(adjusted) = box_fraction_limit(size[0] * size[1] * size[2], volume, limit)
    {
        return fills_at_most(ctx.solid_classifier(solid), &probe, adjusted);
    }
    prism_material_fraction(ctx, solid, spans, inset).is_some_and(|f| f <= limit)
}
}

internal_entry! {
/// Whether the inset prism holds no material of *solid* at all (`prism_is_empty`): exactly
/// zero, not within a tolerance. A probe that cannot answer proves nothing, so is not empty.
/// Answered once per run for each bit-identical question (#477).
pub fn prism_is_empty(ctx: &Context<'_>, solid: usize, spans: &Spans, inset: f64) -> bool {
    let key = (solid, spans.map(|(lo, hi)| [lo.to_bits(), hi.to_bits()]), inset.to_bits());
    let cache = || ctx.empty_prisms.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(test)]
    let bypass = tests::BYPASS.get();
    #[cfg(not(test))]
    let bypass = false;
    if !bypass && let Some(&empty) = cache().get(&key) {
        return empty;
    }
    let empty = measure_prism_is_empty(ctx, solid, spans, inset);
    cache().insert(key, empty);
    empty
}
}

fn measure_prism_is_empty(ctx: &Context<'_>, solid: usize, spans: &Spans, inset: f64) -> bool {
    #[cfg(test)]
    tests::MEASURED.set(tests::MEASURED.get() + 1);
    let (size, probe) = inset_prism(spans, inset);
    if size.iter().copied().fold(f64::INFINITY, f64::min) <= PRISM_PROBE_FLOOR {
        return false;
    }
    let denominator = size[0] * size[1] * size[2];
    // At extreme coordinates, rounding can collapse the constructed box even
    // when its requested size is positive. Preserve the fraction-valued
    // caller's answer when the bounded kernel query cannot divide by its box.
    if !denominator.is_normal() || !probe_volume(&probe).is_some_and(|v| v.is_normal() && v > 0.0) {
        return common_volume(ctx.solid_classifier(solid), &probe)
            .is_some_and(|occupied| occupied / denominator == 0.0);
    }
    // Only emptiness is needed. A positive running volume already disproves
    // it; the kernel's bounded query retains all unresolved-line semantics.
    fills_at_most(ctx.solid_classifier(solid), &probe, 0.0)
}

fn inset_prism(spans: &Spans, inset: f64) -> ([f64; 3], Probe<'static>) {
    let mut size = [0.0; 3];
    let mut centre = [0.0; 3];
    for (axis, &(low, high)) in spans.iter().enumerate() {
        let axis_inset = inset.min((high - low) / 4.0);
        size[axis] = (high - low) - 2.0 * axis_inset;
        centre[axis] = (low + high) / 2.0;
    }
    let probe = Probe::Box(Bounds {
        min: [0, 1, 2].map(|i| centre[i] - size[i] / 2.0),
        max: [0, 1, 2].map(|i| centre[i] + size[i] / 2.0),
    });
    (size, probe)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    thread_local! {
        /// Skip the cache lookup, so every question is measured.
        pub(super) static BYPASS: Cell<bool> = const { Cell::new(false) };
        /// Questions measured rather than answered from the cache.
        pub(super) static MEASURED: Cell<usize> = const { Cell::new(0) };
    }

    #[test]
    fn a_rounded_box_must_keep_the_material_cutoff_between_the_same_neighbours() {
        let limit = 0.01;
        for requested in [1.0_f64, 57.0] {
            let cut = requested * limit;
            for actual in [requested.next_down(), requested, requested.next_up()] {
                let adjusted = super::box_fraction_limit(requested, actual, limit).unwrap();
                for occupied in [cut.next_down(), cut, cut.next_up()] {
                    assert_eq!(
                        occupied / actual <= adjusted,
                        occupied / requested <= limit,
                        "occupied {occupied}, requested {requested}, actual {actual}"
                    );
                }
            }
        }
        // Here the new divisor gives identical quotients for two volumes
        // that the original division distinguishes. Use the full fraction.
        let actual = 9.0_f64.next_up();
        let last = 0.09_f64;
        assert!(last / 9.0 <= limit && last.next_up() / 9.0 > limit);
        assert_eq!(last / actual, last.next_up() / actual);
        assert_eq!(super::box_fraction_limit(9.0, actual, limit), None);
    }

    /// The run's features as JSON, and how many emptiness probes it measured.
    fn run(name: &str, bypass: bool) -> (String, usize) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let part = crate::read_step_file(&path).unwrap();
        BYPASS.set(bypass);
        MEASURED.set(0);
        let features = crate::features::recognise(&part);
        BYPASS.set(false);
        (serde_json::to_string(&features).unwrap(), MEASURED.get())
    }

    #[test]
    fn a_hexagon_socket_is_found_whichever_way_its_head_stands() {
        // A chamfered head with a blind socket stands on a round-rimmed collar, first in line
        // with it, then 7 degrees off (and the whole part turned and moved 2 m). There the
        // chamfer's cone and the rim's torus have different axes, and both reach the socket.
        for name in ["hexagon_socket_straight.step", "hexagon_socket_turned.step"] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("crates/haecceity/tests/fixtures")
                .join(name);
            let part = crate::read_step_file(&path).unwrap();
            let features = crate::features::recognise(&part);
            assert_eq!(features.section_recesses.len(), 1, "{name}");
        }
    }

    #[test]
    fn an_opening_cut_through_a_curved_face_is_found() {
        // The probe fills the opening, whose rim lies on the probe's own walls: the surface runs
        // through it, but the face has its hole there. The lead-in leans by one degree.
        for (name, cuts, recesses) in [
            ("dome_with_opening.step", 1, 0),
            ("arch_with_pocket.step", 0, 1),
            ("leaning_lead_in_socket.step", 0, 1),
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("crates/haecceity/tests/fixtures")
                .join(name);
            let features = crate::features::recognise(&crate::read_step_file(&path).unwrap());
            assert_eq!(
                (
                    features.prismatic_through_cuts.len(),
                    features.section_recesses.len()
                ),
                (cuts, recesses),
                "{name}"
            );
        }
    }

    #[test]
    fn repeated_prism_questions_are_measured_once_with_the_same_features() {
        for (name, uncached, cached) in [
            ("golden_blind_pockets_and_pocket_patterns.step", 12, 6),
            ("golden_straight_and_obround_slots.step", 5, 5),
        ] {
            let (without, measured_without) = run(name, true);
            let (with, measured_with) = run(name, false);
            assert_eq!(with, without, "{name}");
            assert_eq!(
                (measured_without, measured_with),
                (uncached, cached),
                "{name}"
            );
        }
    }
}
