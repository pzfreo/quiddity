# Who uses quiddity

Projects and organisations that use quiddity or haecceity. If you use either, please add
yourself: it helps others find working examples, and it helps us know what to keep stable.

**To add yourself,** open a pull request that adds one line to the appropriate table below, in
alphabetical order. If you'd rather not open a PR, [open an issue](https://github.com/pzfreo/quiddity/issues/new)
with the same details and we'll add it. Include only projects or organisations that are
publicly and openly using quiddity or haecceity, or have agreed to be named. Where use
is public, link to the relevant documentation, dependency or source. Inclusion describes
use of the software; it does not imply endorsement or a commercial relationship.

## Community projects and organisations

| Project or organisation | Uses | What for |
|---|---|---|
| [cad-part-segmentation](https://github.com/K-Jyothish/cad-part-segmentation) | quiddity | Manufacturing-feature recognition and comparison with mesh segmentation; its authors report a pilot on 17,148 MM-CAD:B models ([study code](https://github.com/K-Jyothish/cad-part-segmentation/blob/main/Quiddity/study/run_study.py)) |
| [Chipwise](https://github.com/gardnervickers/chipwise) | quiddity, haecceity | STEP geometry and feature data for native Rust CAM planning ([pinned upstream sources](https://github.com/gardnervickers/chipwise/blob/main/cam/upstream-sources.json)) |
| [CivilKit CAD](https://civilkit.io/cad/licenses) | quiddity | STEP feature recognition in its CAD application |
| [Drafton](https://github.com/sohuevip-debug/Drafton) | quiddity, haecceity | Manufacturing-feature recognition, drawing annotations and geometric projection ([dependency](https://github.com/sohuevip-debug/Drafton/blob/main/Cargo.toml)) |
| [ex_quiddity](https://github.com/d-led/ex.quiddity) | quiddity, haecceity | Elixir bindings for feature recognition and B-rep sensing; used by [Monty CAD](https://github.com/d-led/ex.monty.cad) and the [Monty CAD MCP server](https://github.com/d-led/ex.monty.cad.server) |
| [lithocam](https://github.com/libishm1/lithocam) | quiddity | Stone feature input from STEP parts for an open stone CAM layer |
| [MCP_Solidworks_Mechdog](https://github.com/wudahua/MCP_Solidworks_Mechdog) | quiddity | Optional STEP feature recogniser supporting editable SolidWorks feature-tree reconstruction ([dependency](https://github.com/wudahua/MCP_Solidworks_Mechdog/blob/main/requirements.txt)) |
| [Pocketdraft](https://github.com/0ndrec/pocketdraft) | haecceity, quiddity (via Draftwright) | Android technical drawing app for STEP models; [public alpha APK](https://github.com/0ndrec/pocketdraft/releases/tag/v0.3.0-alpha.3) uses Draftwright 0.6.1, including [Haecceity STEP loading](https://github.com/0ndrec/pocketdraft/blob/v0.3.0-alpha.3/rust/src/cache.rs) and [both engine dependencies](https://github.com/pzfreo/draftwright/blob/v0.6.1/Cargo.toml#L38-L41) |
| [Three-View Drawing Toolkit](https://github.com/wyhqyhyyzyq/step-three-view-toolkit) | quiddity | Feature recognition alongside Draftwright's dimension proposals for three-view and section drawings ([recognition code](https://github.com/wyhqyhyyzyq/step-three-view-toolkit/blob/main/mcp/cad-three-view/engine/recognition.py)) |

## Related projects from the quiddity maintainers

| Project | Uses | What for |
|---|---|---|
| [downpart](https://github.com/pzfreo/downpart) | quiddity | Recovery of editable Partdown descriptions from STEP files ([dependency](https://github.com/pzfreo/downpart/blob/main/Cargo.toml)) |
| [draftwright](https://github.com/pzfreo/draftwright) | quiddity, haecceity | Technical drawings generated from STEP files |
| [partdown-conformance](https://github.com/pzfreo/partdown-conformance) | quiddity, haecceity | Independent geometric measurements of exported STEP files for the conformance harness |
| [partup](https://github.com/pzfreo/partup) | quiddity, haecceity | Feature recognition and AP242 PMI in a Partdown compiler ([dependencies](https://github.com/pzfreo/partup/blob/main/Cargo.toml)) |
| [specify-pmi](https://github.com/pzfreo/specify-pmi) (formerly specify-core) | quiddity, haecceity | Interview-driven AP242 PMI authoring and revision workflows ([dependencies](https://github.com/pzfreo/specify-pmi/blob/main/Cargo.toml)) |
| [xcaf-pmi](https://github.com/pzfreo/xcaf-pmi) | haecceity (via quiddity Python package) | OpenCascade XCAF GD&T to semantic AP242 STEP PMI ([package](https://pypi.org/project/xcaf-pmi/), [source](https://github.com/pzfreo/xcaf-pmi/blob/dd23d9b064fd0c37c20f064f8422cf80edfe6c0c/src/xcaf_pmi/ap242.py)) |

## Other public evaluations and references

These links are not claims of adoption:

- [Xel 3D Studio](https://github.com/ManethonSega/Xel-3D-Studio#readme): reports a seven-STEP-part trial of quiddity; integration is proposed, not bundled in the stated release.
- [Digitalmodel](https://github.com/vamseeachanta/digitalmodel/issues/4812): identifies quiddity as a candidate for evaluation.
- [Step2Forge](https://github.com/modullar/step2forge#readme): references quiddity as an option for single-part recognition, without using its code.
- [CAD recognition research notes](https://github.com/cab0a/research-notes/blob/main/notes/released-recognition-catalog.md): inventories the capabilities of the released Python quiddity 0.3.11 wheel; no recognition run is claimed.
- [ProductFlo Engineering Tools](https://productflo.io/ai-tools/quiddity): catalogue entry.
