# A rational B-spline crease with extreme weights

Original synthetic Apache-2.0 fixture for quiddity#667: `ratw_30.step` from
`quiddity-refs/bspline-coincident-crease/rational-weights`, written for the independent review
of #662 (#657). No customer geometry is used.

`bspline_crease_rational.step.gz` holds a single rational bicubic B-spline face over its whole
domain [0, 1]², bounded by its four boundary curves with no pcurves (a one-face shell, which
bounds no volume, under a product definition). Its net is 6 × 6 control points; u knots
(0, 0.3, 0.7, 1) with multiplicities (4, 1, 1, 4), v knots (0, 0.5, 1) with multiplicities
(4, 2, 4); a 30° crease at v = 0.5 whose two control rows nearly coincide, and weights spread
over 0.01–100, so at the corners of the side u = 1 the boundary integrand (∫|S_u × S_v| du)
is 240 at v = 0 and 660 at v = 1.

Reference area, from an independent integration of |S_u × S_v| per knot cell, split at the
crease knot, on an independent parse of the file: Gauss–Legendre per span graded toward the
knots (order 128 against 64 agree to 3e-15), and tanh-sinh (levels 3–8, agreeing to 2e-14);
the double-precision integrand matches 50-digit mpmath to 1.8e-12 relative:
2.241714496006074 mm².
