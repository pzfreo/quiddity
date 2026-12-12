# A narrow pit in a B-spline face

Original synthetic Apache-2.0 fixtures for quiddity#622, written as STEP text by a Python
generator (the #609 review's `pit.py`). No customer geometry is used.

- `bspline_pit.step.gz`: a 40 mm cube, [-20, 20]³. Five faces are planes. The top face is a
  bicubic B-spline surface with 60 × 60 control points on uniform knots 0..57 (end
  multiplicity 4) in both directions. Each control point sits above its Greville abscissa
  mapped to [-20, 20], at z = 20, except control point (32, 32), which is lowered by 33.75 mm.
  That makes a pit 15 mm deep (the surface reaches z = 5 at its centre) and four knot spans
  (2.8 mm) wide, lying between the samples haecceity used to take of the face. The volume is
  exactly 64000 − 33.75 · (40/57)² = 63983.3795… mm³: the integral of the control point's
  basis product is one knot span squared.
- `bspline_pit_void_cross.step.gz`: the same cube with a void, a 0.4 × 0.4 mm box from z = 0
  to z = 7 under the pit's centre (x = y = −20 + 40 · 31/57). Its top reaches 2 mm into the
  pit, outside the solid, so the solid must be refused.
