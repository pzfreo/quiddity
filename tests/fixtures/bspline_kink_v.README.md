# A B-spline face with a C0 knot across v

Original synthetic Apache-2.0 fixtures for quiddity#629, written as STEP text by the #601
review's generator (`cases3.py` with `gen.py`). No customer geometry is used.

Each file holds a single bicubic B-spline face over its whole domain [0, 1]², bounded by its
four boundary curves (written as a one-face shell, which bounds no volume, under a product
definition). In u there are 6 control points on knots
(0, 0.3, 0.7, 1) with multiplicities (4, 1, 1, 4); in v, 7 control points on knots (0, 0.5, 1)
with multiplicities (4, 3, 4), so v = 0.5 is a C0 crease. Control point (j, i) lies at
x = j/5, y = i/6, and

- `bspline_kink_v.step.gz`: z = 8 sin(5i/6 + 3j/5), plus 6 where i = 3 (a ridge along the
  crease);
- `bspline_kink_v_flat.step.gz`: z = 1 where i = 3, else 0 (a pure ridge).

Reference areas, from an independent tensor Gauss–Legendre quadrature of |S_u × S_v| (24
points per panel, each knot span cut into 8 panels in both directions; 4 panels agree to
7e-14): 23.250386198258425 and 2.4213967365234996 mm².

`bspline_fold_rational.step.gz` (from the #629 review's `gen622.py`, case `fold_c_rat`) has
the same knots, but the surface folds back on itself at the crease: x = j/5, y = i/6 up to
i = 3 and 1 − i/6 beyond it (the rows past the crease run back over the first half),
z = sin(3j/5) + 1e-4 (i − 3) past the crease and sin(3j/5) before it, so the two sheets lie
within 3e-4 of each other; it is rational, with weights drawn uniformly from [0.3, 3] by
numpy's `default_rng(7)` (in the order the generator's `rng.uniform(0.3, 3.0, (7, 6))`
fills its untransposed net). Reference area, by the same quadrature: 2.03964895830801 mm²
(4.4e-16 apart from the coarser one).

All three files were rewritten for quiddity#650 by `regen_fixtures.py` beside the generator
(`gen.py`'s writer now adds the APPLICATION_CONTEXT, PRODUCT, PRODUCT_DEFINITION and
SHAPE_DEFINITION_REPRESENTATION a reader needs to own the shape). The geometry entities are
byte-identical to the earlier files, so the reference areas stand.
