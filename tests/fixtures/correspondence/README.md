# Correspondence fixtures

`cgb217.fingerprint4.json.gz`: `quiddity-rust/fingerprint/4` fingerprints of
`cadgenbench_inputs/cgb217.step.gz` (quiddity-corpus), as quiddity 0.5.5 wrote them. Made with:

```sh
python3 -m venv v055 && v055/bin/pip install quiddity==0.5.5
v055/bin/python -c "import quiddity,sys; sys.stdout.write(quiddity.fingerprints(sys.argv[1]))" \
    quiddity-corpus/cadgenbench_inputs/cgb217.step.gz | gzip -9 > cgb217.fingerprint4.json.gz
```

`string_post.fingerprint4.json.gz`: `quiddity-rust/fingerprint/4` fingerprints of
`gramel/string_post.step` (quiddity-corpus), as quiddity 0.5.4 wrote them (`pip install
quiddity==0.5.4`, the same command as above, `gzip -9 -n`). 0.5.4 recognised blends where 0.5.5
and later recognise fillets: `correspond` must pair each blend with its fillet (`feature_map`).
The STEP file is read from the corpus, so the test skips where there is none.

Specify #271: the unchanged part must correspond with its fresh fingerprints. The STEP file is
read from the corpus, so the test skips where there is none.

Revision pairs copied unchanged from specify-core's `tests/fixtures/revisions` (Apache-2.0,
specify-core 9963b6df; that directory's README and generator scripts give how each was made),
for the Specify parity tests in `tests/internal/correspondence.rs`:

- `pocket_pin.{old,new}.step.gz` (`small_moves.py`, build123d 0.11.0): a plate with a pocket;
  the new revision cuts a Ø0.5 hole through the pocket's floor, so no face of the pocket moves.
- `pocket_moved.{old,new}.step.gz` (`small_moves.py`, build123d 0.11.0; specify-core 20d92ddb):
  the same plate, whose 30 × 14 × 4 pocket at (50, 30) moves 3 mm in X; its two anchor holes are
  too few for an alignment, so the pocket is carried and moved in the parts' own frames.
- `flat_translated.{old,new}.step.gz` (`edge_treatment_controls.py`, build123d 0.10.0): a finite
  flat moved 3 mm along a Ø16 × 40 cylinder within its unchanged plane, and a 1.5 × 45° top
  chamfer added.
- `symmetric_tie.{old,new}.step.gz` (the maintainer's synthetic step-flow scenario `symmetric`,
  build123d): a 100 × 60 × 10 plate with Ø6 holes at (30, 30) and (70, 30), which moves to
  (75, 30); the old plate fits the new one turned 180° about Z as well as it lies.
- `complex.old.step.gz` (`complex.py`, build123d; the `.old` of every `complex_*` pair there,
  copied once): a 100 × 80 × 10 plate with 4 × Ø6 holes on a Ø60 circle, a pocket, two chamfers
  and a boss underneath.
- `complex_pattern.new.step.gz` and `complex_counterbore.new.step.gz` (`complex.py`): the complex
  plate's 4 holes on Ø60 laid out again as 5 on Ø48, and its through holes counterbored.
- `complex_fillet_all.new.step.gz` (`complex.py`): R5 fillets on the complex plate's four
  corners, which build123d carries its two chamfers round.
