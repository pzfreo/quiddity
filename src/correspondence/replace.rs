//! A feature laid out again or made another kind in its place (`Correspondence::replacements`):
//! an unpaired old hole or hole pattern and a new one of its family on the same axis line.

use crate::kernel::geom;

use super::fingerprint::{FeatureFingerprint, Fingerprints};
use super::{Class, Ctx, Entry, Replacement, assign, round};

/// A feature's axis: its own, or a hole pattern's members' (the fingerprint of a pattern has
/// none), from the first hole whose faces are all the pattern's.
fn axis_of(prints: &Fingerprints, f: &FeatureFingerprint) -> Option<geom::V3> {
    f.axis.or_else(|| {
        (f.family == "hole_patterns")
            .then(|| {
                prints.features.iter().find(|h| {
                    h.family == "holes"
                        && !h.faces.is_empty()
                        && h.faces.iter().all(|i| f.faces.contains(i))
                })
            })
            .flatten()
            .and_then(|h| h.axis)
    })
}

/// The families whose unpaired records are offered a replacement.
const FAMILIES: [&str; 2] = ["holes", "hole_patterns"];

impl Ctx<'_> {
    /// How far old feature *i*'s placement, moved, is from new feature *j*'s across their common
    /// axis (a pattern's, its holes'), when their axes agree as lines (within `angle_tol`);
    /// `None` when they do not or a placement is missing. About an axisymmetric alignment's free
    /// line, compared relative to it (`moved::Frame::line_gap`).
    fn off_axis(&self, i: usize, j: usize) -> Option<f64> {
        let (a, b) = (&self.old.features[i], &self.new.features[j]);
        let (d0, d1) = (
            self.motion.dir(axis_of(self.old, a)?),
            axis_of(self.new, b)?,
        );
        let cos = self.th.angle_tol.cos();
        if self.frame().agreement(d0, d1, true) < cos {
            return None;
        }
        let p0 = self.motion.point(a.position?);
        Some(self.frame().line_gap(p0, d0, b.position?, d1, cos))
    }

    /// The replacements (see `Correspondence::replacements`): per family, each orphaned or
    /// ambiguous old record against each new record of the family nothing was paired with (an
    /// ambiguous one's own candidates too, when no other old record took them), admissible when on
    /// the same axis line within `position_tol` of the scale, costed by that distance, and
    /// assigned one to one.
    pub(super) fn replacements(
        &self,
        features: &[Entry<String>],
        new_features: &[String],
    ) -> Vec<Replacement> {
        let paired: Vec<&String> = features
            .iter()
            .filter(|e| matches!(e.class, Class::Carried | Class::Adapted))
            .filter_map(|e| e.new.as_ref())
            .collect();
        let mut out = Vec::new();
        for family in FAMILIES {
            let olds: Vec<usize> = (0..features.len())
                .filter(|&i| {
                    self.old.features[i].family == family
                        && matches!(features[i].class, Class::Orphaned | Class::Ambiguous)
                })
                .collect();
            let news: Vec<usize> = (0..self.new.features.len())
                .filter(|&j| {
                    let b = &self.new.features[j];
                    b.family == family
                        && (new_features.contains(&b.id)
                            || (!paired.contains(&&b.id)
                                && olds.iter().any(|&i| features[i].candidates.contains(&b.id))))
                })
                .collect();
            if olds.is_empty() || news.is_empty() {
                continue;
            }
            let tol = self.tol();
            let costs: Vec<Vec<f64>> = olds
                .iter()
                .map(|&i| {
                    news.iter()
                        .map(|&j| {
                            let b = &self.new.features[j];
                            // A new record nothing took, or one of this ambiguous record's own.
                            let offered = new_features.contains(&b.id)
                                || features[i].candidates.contains(&b.id);
                            match self.off_axis(i, j) {
                                Some(d) if offered && d <= tol => self.displacement(d),
                                _ => assign::FORBIDDEN,
                            }
                        })
                        .collect()
                })
                .collect();
            let solution = assign::solve(&costs, news.len(), 1.0);
            for (r, m) in solution.matched.iter().enumerate() {
                if let Some(c) = *m
                    && costs[r][c] < assign::FORBIDDEN
                {
                    out.push(Replacement {
                        old: self.old.features[olds[r]].id.clone(),
                        new: self.new.features[news[c]].id.clone(),
                        cost: round(costs[r][c]),
                    });
                }
            }
        }
        out
    }
}
