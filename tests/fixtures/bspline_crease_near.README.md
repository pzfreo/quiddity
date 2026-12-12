# A B-spline crease made from nearly coincident control rows

Original synthetic Apache-2.0 fixture for quiddity#657, written by `near/regen_fixture.py` in
`quiddity-refs/bspline-coincident-crease` (using `gen.py`'s writer from
`quiddity-refs/bspline-kink-v`, as `bspline_kink_v.README.md` describes). No customer geometry
is used.

`bspline_crease_near.step.gz` holds a single bicubic B-spline face over its whole domain [0, 1]²,
bounded by its four boundary curves (a one-face shell, which bounds no volume, under a product
definition). Its net is that of `bspline_crease_coincident.step.gz` (6 × 6 control points; u
knots (0, 0.3, 0.7, 1) with multiplicities (4, 1, 1, 4), v knots (0, 0.5, 1) with
multiplicities (4, 2, 4); a 5° fold at v = 0.5), except that control row 3 is moved off row 2
by 1e-9 × the net's diagonal along (0, 0.6, 0.8) in every column, and column 2's point by a
further 0.01 mm along the same direction. No two rows coincide: the surface turns through the
fold within about 1e-9 of v = 0.5 wherever column 2's basis function vanishes, and more gently
(0.017 of the polygon's legs) where it does not.

Reference area, from an independent tensor Gauss–Legendre quadrature of |S_u × S_v| whose v
panels are graded geometrically toward every knot (to 2⁻⁴⁰ of the span, so the turn is
resolved; 24 points per panel with u spans cut in 16, against 32 points with u spans cut in 32,
agree to 1.9e-16): 2.296556916518097 mm².
