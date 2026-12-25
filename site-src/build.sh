#!/bin/sh
# Builds everything in site/ but docs.html, shots/ and the pictures: the city, then the page.
set -eu
cd "$(dirname "$0")"
city-wasm/build.sh
node build.mjs
