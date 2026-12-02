#!/usr/bin/env bash
# Native against wasm32 parity check (#413), as CI's wasm-parity job runs it: build the
# wasm_parity example natively and for wasm32-wasip1, dump meshes and layouts for
# tools/wasm_parity/parts.txt both ways (wasm under node's WASI), compare them against
# tools/wasm_parity/known-<platform>.txt. Needs node and the pinned corpus in QUIDDITY_CORPUS
# (default ../quiddity-corpus). Outputs go to target/wasm-parity/.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
corpus=$(cd "${QUIDDITY_CORPUS:-$root/../quiddity-corpus}" && pwd)
cd "$root"
flags=(-p haecceity --release --locked --example wasm_parity --no-default-features --features json,presentation)
cargo build "${flags[@]}"
cargo build "${flags[@]}" --target wasm32-wasip1
target=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
out="$target/wasm-parity"
mkdir -p "$out"
"$target/release/examples/wasm_parity" dump tools/wasm_parity/parts.txt "$root" "$corpus" > "$out/native.txt"
node --no-warnings tools/wasm_parity/run.mjs "$target/wasm32-wasip1/release/examples/wasm_parity.wasm" "$root,$corpus" \
  dump "$root/tools/wasm_parity/parts.txt" "$root" "$corpus" > "$out/wasm.txt"
# Native meshes differ between platforms in the last bits that decide a few ties, so each
# platform keeps its own list; CI runs on Linux x86_64.
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) known=tools/wasm_parity/known-linux-x86_64.txt ;;
  Darwin-arm64) known=tools/wasm_parity/known-macos-arm64.txt ;;
  *) echo "wasm_parity: no known-differences list for $(uname -s)-$(uname -m)" >&2; exit 2 ;;
esac
"$target/release/examples/wasm_parity" compare "$out/native.txt" "$out/wasm.txt" "$known"
