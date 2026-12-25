#!/bin/sh
# Builds site/city-wasm.js: renderer, this repository's data (both zipped) and live.js, one classic script.
# Needs the wasm32-unknown-unknown target and wasm-bindgen 0.2.130 (WASM_BINDGEN names it).
set -eu
cd "$(dirname "$0")"
out=${CARGO_TARGET_DIR:-target}
mkdir -p "$out"
out=$(cd "$out" && pwd -P)
# Published: no path of this machine in it.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$out=/target --remap-path-prefix=$(cd ../.. && pwd -P)=/src"
# Cargo does not see a change of those flags: this crate is compiled anew.
touch src/lib.rs build.rs
cargo build --release --locked --target wasm32-unknown-unknown --target-dir "$out"
"${WASM_BINDGEN:-wasm-bindgen}" --target no-modules --no-typescript --out-dir pkg "$out/wasm32-unknown-unknown/release/city_wasm.wasm"
if grep -aqE '/Users/|/home/|/var/folders/' pkg/city_wasm_bg.wasm; then echo "city_wasm: a path of this machine is in it" >&2; exit 1; fi
python3 data.py city.txt
{
  cat pkg/city_wasm.js
  printf '\nconst CITY_WASM = "%s";\n' "$(gzip -9nc pkg/city_wasm_bg.wasm | base64 | tr -d '\n')"
  printf 'const CITY_DATA = "%s";\n' "$(gzip -9nc city.txt | base64 | tr -d '\n')"
  cat live.js
} > ../../site/city-wasm.js
ls -l pkg/city_wasm_bg.wasm ../../site/city-wasm.js
