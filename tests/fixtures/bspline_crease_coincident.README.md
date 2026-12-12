# A B-spline crease made from coincident control rows

Original synthetic Apache-2.0 fixture for quiddity#649, case `c3m2_5` of the #622/#629
review's `gencoin.py`, rewritten with product structure by `regen_fixture.py` in
`quiddity-refs/bspline-coincident-crease` (using `gen.py`'s writer from
`quiddity-refs/bspline-kink-v`, as `bspline_kink_v.README.md` describes). No customer geometry
is used.

`bspline_crease_coincident.step.gz` holds a single bicubic B-spline face over its whole domain
[0, 1]², bounded by its four boundary curves (a one-face shell, which bounds no volume, under a
product definition). In u there are 6 control points on knots (0, 0.3, 0.7, 1) with
multiplicities (4, 1, 1, 4); in v, 6 control points on knots (0, 0.5, 1) with multiplicities
(4, 2, 4). The knot at v = 0.5 is only double, but control rows 2 and 3 coincide, so the
surface passes through that row with a vanishing v-derivative and turns there: a C0 crease of
175° (the sheet folds to 5° from itself). Control point (i, j) lies at x = i/5 and, with
s = (−1, −0.6, 0, 0, 0.6, 1)[j], at (y, z) = (s, 0) for j ≤ 3 and (−s cos 5°, s sin 5°)
beyond, plus 0.3 sin(3x) in z.

Reference area, from an independent tensor Gauss–Legendre quadrature of |S_u × S_v| (24
points per panel, each knot span cut into 16 panels in both directions; 8 panels agree to
4.4e-16): 2.2941991863922766 mm².
