# How accurate are quiddity's volume, surface area and centre of gravity?

**Summary.** On 87,522 test parts with an independent reference, quiddity's result is within 10⁻⁷ mm of the reference on 99.71% and within 10⁻³ mm on 99.92%. Where it detects that a number can't be trusted it says "unavailable"; the misses in the table include cases it did not detect.

## What the STEP kernel is, and is not

quiddity measures through *haecceity* [1], its STEP kernel: an exact boundary-representation (B-rep) reader and geometry-query library in Rust, with no OpenCascade or other native dependency. It reads STEP files (AP203, AP214 and AP242) and keeps each face and edge as the exact analytic or spline surface or curve the file describes, not as triangles. From that it answers geometric questions: volume, surface area, centre of gravity, moments of inertia, point classification, ray hits, sections, meshes and hidden-line views. It also reads and writes AP242 product and manufacturing information (PMI).

It is **not** a modelling kernel. It has no booleans, fillets, chamfers, offsets, shells, sweeps or lofts, no sketches or construction history, and it does not repair or restitch geometry in ways that change a file's topology. Modelling kernels such as springrep [2] and OpenCascade [4] build the solids; haecceity reads them. It is also not a mesh tool: every number on this page comes from the exact surfaces, not from tessellations, and where it detects that a face or its boundary can't be trusted, haecceity refuses rather than guesses. Accuracy here therefore means how closely the volume, area and centre of gravity read from a STEP file agree with what an independent tool measures from the same file.

## Measure of difference

For each solid, ε is the largest of three lengths in mm: the volume difference divided by the surface area, ΔV/A; the area difference divided by √A, ΔA/√A; and the distance between the two centres of gravity, |Δc|. A volume error ΔV is the same as the whole surface being offset by ΔV/A, so ε reads as a length. For scale: ε = 10⁻⁷ mm is about the width of an atom, and ε = 10⁻³ mm is about 1/70 of the width of a hair.

## Results, measured against independent references

| Source | Parts | Reference | ε ≤ 10⁻⁷ mm | % | 10⁻⁷ < ε ≤ 10⁻³ mm | % | ε > 10⁻³ mm or no answer | % | The misses |
|---|---:|---|---:|---:|---:|---:|---:|---:|---|
| Exact formulas (plain shapes and closed-form intersections) | 705 | mathematics | 694 | 98.44% | 11 | 1.56% | 0 | 0.00% | 11 nearly touching boxes, ε ≤ 2·10⁻⁶ mm; springrep's value is identical to ours |
| brep-conformance [3] test solids | 4,322 | springrep [2], reading its own STEP files back | 4,313 | 99.79% | 9 | 0.21% | 0 | 0.00% | 4 heavily twisted sweeps, ε ≤ 6·10⁻⁶ mm, where springrep is wrong: a direct integration of the exact surface agrees with quiddity to 10⁻¹¹ and puts springrep's area 5·10⁻⁵ to 3·10⁻⁴ mm² high; 1 shaft a hair off its bore axis, centres of gravity 1.2·10⁻⁶ mm apart, where an exact calculation of the solid agrees with quiddity; 3 smooth lofts and 1 spline slab, ε ≤ 2.4·10⁻⁶ mm, where it is not settled which tool is right (#601). Every solid has an answer |
| BenDFM [5] bent sheet metal | 20,000 | volumes recorded by the dataset's authors | 20,000 | 100.00% | 0 | 0.00% | 0 | 0.00% | none |
| MFInstSeg [6] machined parts | 62,495 | OpenCascade [4], accurate method | 62,265 | 99.63% | 159 | 0.25% | 71 | 0.11% | 52 with ε > 10⁻³ mm and 19 with no answer: zero-volume, reversed or degenerate shells |
| **Total** | **87,522** | | **87,272** | **99.71%** | **179** | **0.20%** | **71** | **0.08%** | |

Two sets use a different measure, so they are separate:

| Check | Count | Measure | Within | % | Misses | % | What the misses are |
|---|---:|---|---:|---:|---:|---:|---|
| NIST [7] values stored by CAD makers [8] | 73 checks (12 files) | relative error ≤ 10⁻³ | 70 | 95.89% | 3 | 4.11% | all one file whose stored values are zero |
| Moments of inertia against springrep [2] | 4,264 single-solid | relative error ≤ 10⁻⁷ | 4,237 | 99.37% | 27 | 0.63% | 27 hair-thin overlapping-shape slivers and near-tangent fits: 18 pairs of crossing cylinders, 7 nearly touching spheres, 1 scaled pair of cylinders and 1 shaft a hair off its bore. On all 27 an exact calculation of the solid agrees with quiddity to 3·10⁻¹³ or better relative to the largest moment, within its rounding floor on 26, and puts springrep 1.2·10⁻⁷ to 4.4·10⁻⁴ off. The 58 multi-solid files also return tensors |

The 0.5.1 benchmark ([docs/benchmarks/v0.5.1-measurements.md](benchmarks/v0.5.1-measurements.md)) ran 18 NIST files and 106 checks, 103 within 0.1%. This run covers the 12 files that store values among those we ran; the same file, STC-06, accounts for the misses in both.

## When tools disagree

No tool was always right, quiddity included.

- **quiddity:** four faults found and fixed. Spherical faces were refused or wrong (#351). A recent change broke 74 machined parts (#355). Smooth spline fillets were off by up to 3·10⁻⁷ mm (#357). Inertia was wrong on shallow domes (#359). brep-conformance 3.0.0 found 15 solids with wrong numbers, all fixed in 0.7.2 (#591–#594): spheroid caps with turned rims, revolves tangent to their axis, and a threaded rod whose spline edges were sampled too coarsely. 0.7.2 also refuses a face integrated over the side its file does not give, rather than answering. Spindle tori written as `DEGENERATE_TOROIDAL_SURFACE`, refused by 0.7.2, are now measured (#598); a face on a spindle torus's inner sheet, measured wrongly by 0.7.2 when written as `TOROIDAL_SURFACE`, is now refused (#613). Until 0.7.3, where two faces' copies of a shared edge lay apart, quiddity integrated an open shell; the hair-thin slivers' inertia was 10⁻⁷ to 2·10⁻⁶ off, in agreement with springrep, and is now on the exact solid (#670).
- **springrep:** versions 2.1.x reloaded two smooth lofts wrongly (springrep issue #99), where a direct integration of the exact surface agreed with quiddity. springrep 2.2.0 fixed it, and on brep-conformance 3.0.0 springrep and quiddity agree on both to 6 decimals. springrep 2.2.1 reads the heavily twisted sweeps' area 5·10⁻⁵ to 3·10⁻⁴ mm² high, and the inertia of the 27 slivers above 1.2·10⁻⁷ to 4.4·10⁻⁴ off.
- **OpenCascade:** its default volume method is wrong on spline shapes, and even its accurate method (`BRepGProp::VolumePropertiesGK`) misreads 97 test solids, giving them zero area.

Where a tool could show its working by exact calculation, the table says who was right.

## When to double-check a number

- **Zero-volume or reversed (inside-out) shells.** A zero-volume shell gives 0. A reversed solid read from a file is refused when import cannot repair it (#610); one built in memory gives the negative volume it describes.
- **Spherical domes with radius far larger than the part.** The centre of gravity can be about 2·10⁻⁴ mm off, and inertia is refused.
- **A few spline faces** (smooth lofts and height-field slabs): the area can be up to 2.4·10⁻⁶ mm off, and it is not settled which tool is right.
- **Input with noise on thin gaps.** A thin-gap crescent wedge whose edges carry 10⁻⁹ of noise (moon301_a1_b0_z1) reads 6.2·10⁻⁶ off. The error grows linearly with the noise and is 10⁻¹⁴ without it; the file's own integrals as written differ by about 3·10⁻⁶.
- **Files with small gaps between faces**, a few thousandths of a mm: other tools may differ slightly from us.

If you find a wrong number, please open an issue.

## References

1. haecceity, the STEP kernel in the quiddity repository (`crates/haecceity`): https://github.com/pzfreo/quiddity, https://crates.io/crates/haecceity. Measured in November 2026 on the code of main `08f6175e`; the brep-conformance and inertia rows on 14 December 2026 on main `ca82e1e3`, and re-run on main `d4ce12a1` (0.7.3-rc.1) and `e60edabb` (0.7.3-rc.2, whose haecceity source 0.7.3 ships unchanged) with every value unchanged. For 0.7.4 the brep-conformance and inertia checks were run on the newer suite 3.1.0, on 25 December 2026 on main `f7464ad5`, from which 0.7.4 differs only in how a part's own frame is found. 0.7.3 and 0.7.4 score the same there: 4,496 of 4,497 solids within 10⁻⁷ mm and one 1.2·10⁻⁶ mm off, and 4,412 of 4,432 moments of inertia within 10⁻⁷. The tables above are not updated with these, and their other rows were not run again. For 0.7.5 the volumes and areas read from all 4,862 STEP files of suite 3.1.0 were compared with 0.7.4's on 27 December 2026, and every value is the same. Moments of inertia were not compared again. The same comparison of 0.7.6 with 0.7.5 on 29 December 2026 also found every value the same; 320 of the files are refused by both. So did 0.7.7 with 0.7.6 on 30 December 2026.
2. springrep, an exact B-rep modelling kernel in Rust (MIT OR Apache-2.0), versions 2.1.0 and 2.1.1 (exact formulas) and 2.2.1 (brep-conformance 3.0.1): https://github.com/springcraft-ai/springrep, https://crates.io/crates/springrep.
3. brep-conformance 3.0.1 (springrep adapter `54d8ab2e`, run with `--skip-nist`), a conformance suite for exact B-rep kernels (MIT), Springcraft: https://springcraft-ai.github.io/brep-conformance/, https://github.com/springcraft-ai/brep-conformance.
4. Open CASCADE Technology (OCCT), versions 7.8.1 and 8.0.1 through the CadQuery OCP bindings, using `BRepGProp::VolumePropertiesGK` and `BRepGProp::SurfaceProperties`: https://dev.opencascade.org, https://github.com/CadQuery/OCP (LGPL-2.1 with exception).
5. BenDFM: Ballegeer and Benoit, arXiv:2603.13102; code (MIT) https://github.com/UGent-CVAMO/bendfm; data (GPL-3.0) https://zenodo.org/records/18622958.
6. MFInstSeg, from AAGNet: Wu et al., Robotics and Computer-Integrated Manufacturing, https://doi.org/10.1016/j.rcim.2023.102661; dataset links at https://github.com/whjdark/AAGNet. The dataset's own licence is not stated there.
7. NIST MBE PMI test cases: https://www.nist.gov/el/systems-integration-division-73400/mbe-pmi-validation-and-conformance-testing.
8. CAx-IF, Recommended Practices for Geometric and Assembly Validation Properties, v4.6: https://www.mbx-if.org/documents/rec_prac_gvp_v46.pdf.
