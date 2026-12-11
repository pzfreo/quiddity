# A B-spline face with a C0 knot across v

Original synthetic Apache-2.0 fixtures for quiddity#629, written as STEP text by the #601
review's generator (`cases3.py` with `gen.py`). No customer geometry is used.

Each file holds a single bicubic B-spline face over its whole domain [0, 1]², bounded by its
four boundary curves (written as a one-face shell, which bounds no volume). In u there are 6 control points on knots
(0, 0.3, 0.7, 1) with multiplicities (4, 1, 1, 4); in v, 7 control points on knots (0, 0.5, 1)
with multiplicities (4, 3, 4), so v = 0.5 is a C0 crease. Control point (j, i) lies at
x = j/5, y = i/6, and

- `bspline_kink_v.step.gz`: z = 8 sin(5i/6 + 3j/5), plus 6 where i = 3 (a ridge along the
  crease);
- `bspline_kink_v_flat.step.gz`: z = 1 where i = 3, else 0 (a pure ridge).

Reference areas, from an independent tensor Gauss–Legendre quadrature of |S_u × S_v| (24
points per panel, each knot span cut into 8 panels in both directions; 4 panels agree to
7e-14): 23.250386198258425 and 2.4213967365234996 mm².
