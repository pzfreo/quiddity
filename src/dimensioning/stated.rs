//! Facts a consumer needs about planned and stated locations: which covered features lie at a
//! location's target station (`coincident`), and the direction a stated location measures along
//! (`Input::location_direction`). Reported, never chosen or worded.
use super::rules::{NEAR, pattern_origins, principal, station};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// For each non-pitch location in `required`, the features it covers that lie at its target's
/// station along its direction (within 1e-4, same body): the covered supports (`input`'s holes,
/// planes, step heights, feature sizes, pattern origins and every location's ends in
/// `required`) and the pattern origins whose members it covers all of, in place of those
/// members. Keyed by requirement id; a location whose only such feature is its own target has
/// no entry. Pass the requirements as they will be lowered (`plan`'s, after any filtering): their
/// ends are among the supports.
#[must_use]
pub fn coincident(input: &Input, required: &[Required]) -> BTreeMap<Id, Vec<FeatureId>> {
    let origins = pattern_origins(input);
    let mut supports: Vec<&Support> = input
        .holes
        .iter()
        .map(|h| &h.support)
        .chain(input.planes.iter().map(|p| &p.support))
        .chain(input.steps.heights.iter())
        .chain(input.sizes.iter().map(|s| &s.support))
        .chain(origins.iter())
        .collect();
    for r in required {
        if let Kind::Location { from, to, .. } = &r.kind {
            supports.extend([from, to]);
        }
    }
    let mut out = BTreeMap::new();
    for r in required {
        let Kind::Location { to, direction, .. } = &r.kind else {
            continue;
        };
        if matches!(r.pattern, Some(PatternRole::Pitch { .. })) {
            continue;
        }
        let at = |s: &Support| {
            s.body == to.body
                && (station(s.at, *direction) - station(to.at, *direction)).abs() < NEAR
        };
        let mut members = BTreeSet::from([to.feature.clone()]);
        let mut consumed = BTreeSet::new();
        for p in &input.patterns {
            if p.members.iter().all(|id| r.covers.contains(id))
                && let Some(s) = origins.iter().find(|s| s.feature == p.id())
                && at(s)
            {
                members.insert(p.id());
                consumed.extend(p.members.iter().cloned());
            }
        }
        if consumed.contains(&to.feature) {
            members.remove(&to.feature);
        }
        for s in &supports {
            if r.covers.contains(&s.feature) && !consumed.contains(&s.feature) && at(s) {
                members.insert(s.feature.clone());
            }
        }
        if !members.is_empty() && (members.len() > 1 || !members.contains(&to.feature)) {
            out.insert(r.id.clone(), members.into_iter().collect());
        }
    }
    out
}

impl Input {
    /// The unit direction a stated location from `from` to `to` measures along: the normal of a
    /// principal plane (`planes`, `ends`, step heights) or inclined plane or stated datum plane
    /// (`datum:<label>`) it measures from, else of the one it measures to; between two axes or
    /// points (holes, pattern centres), the one principal axis their offset lies along once each
    /// hole's own axis component is removed (as a pitch is), as `plan` locates. Between two
    /// parallel axes of holes or pattern centres whose offset spans two principal axes, that
    /// offset itself, from `from` toward `to`: square to both axes, the centre distance's own
    /// direction (`haecceity::measure::between`'s); `plan` itself never states such a location.
    /// `None` when that offset is zero, or spans more than one principal axis and is not between
    /// two such axes, or an axis is on no principal axis or not parallel to the other's: no
    /// snapping to the larger offset. Supports match by feature id.
    #[must_use]
    pub fn location_direction(&self, from: &Support, to: &Support) -> Option<Point> {
        let principal_plane = |s: &Support| {
            self.planes
                .iter()
                .chain(&self.ends)
                .find(|p| p.support.feature == s.feature)
                .map(|p| axis_direction(p.axis))
                .or_else(|| {
                    self.steps
                        .heights
                        .iter()
                        .any(|h| h.plane && h.feature == s.feature)
                        .then(|| axis_direction(self.steps.axis))
                })
        };
        let inclined = |s: &Support| {
            self.inclined
                .iter()
                .find(|p| p.support.feature == s.feature)
                .map(|p| p.direction)
        };
        // A datum's stated plane (`datum:<label>`).
        let datum = |s: &Support| {
            self.datums
                .iter()
                .find(|d| d.plane.is_some() && d.plane_feature() == s.feature)
                .and_then(|d| super::rules::datum_direction(self, d))
        };
        if let Some(d) = principal_plane(from)
            .or_else(|| inclined(from))
            .or_else(|| datum(from))
            .or_else(|| principal_plane(to))
            .or_else(|| inclined(to))
            .or_else(|| datum(to))
        {
            return Some(d);
        }
        // A hole's or a pattern's (its first member's) axis.
        let axis = |s: &Support| {
            let hole = |id: &str| self.holes.iter().find(|h| h.support.feature == id);
            hole(&s.feature)
                .or_else(|| {
                    self.patterns
                        .iter()
                        .find(|p| p.id() == s.feature)
                        .and_then(|p| hole(p.members.first()?))
                })
                .map(|h| h.direction)
        };
        let axes: Vec<Point> = [axis(from), axis(to)].into_iter().flatten().collect();
        let mut offset: Point = std::array::from_fn(|k| to.at[k] - from.at[k]);
        if let Some(&a) = axes.first() {
            let a = principal(a).map(axis_direction)?;
            if axes
                .iter()
                .any(|b| principal(*b).map(axis_direction) != Some(a))
            {
                return None;
            }
            let along = station(offset, a);
            offset = std::array::from_fn(|k| offset[k] - along * a[k]);
        }
        let spans: Vec<usize> = (0..3).filter(|&k| offset[k].abs() >= NEAR).collect();
        match spans.as_slice() {
            [k] => Some(axis_direction(*k)),
            // Two holes' parallel axes apart diagonally: along their offset, square to both.
            [_, _] if axes.len() == 2 => {
                let len = offset.iter().map(|x| x * x).sum::<f64>().sqrt();
                Some(offset.map(|x| x / len))
            }
            _ => None,
        }
    }
}
