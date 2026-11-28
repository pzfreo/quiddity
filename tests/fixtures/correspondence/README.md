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
