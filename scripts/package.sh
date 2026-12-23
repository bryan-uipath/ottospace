#!/usr/bin/env bash
# Builds what a release or a CI build publishes, into <out dir> (default: dist):
#   ottospace-<target>-web.app.zip  ottospace.app, Chromium inside (`scripts/web-bundle --release`)
#   ottospace-<target>-web.dmg      the same app, for a browser download (`scripts/dmg/build`)
#   osi                             an install updates osi with it
#   BUILD                           version, commit and commit date, one key=value per line
#   SHA256SUMS                      checksums of the four files above
# `--app <ottospace.app>`: packs that app (`scripts/ci-sign`'s, signed) instead of bundling one; the
# binary must be built already.
# `scripts/osi` reads these names: change them in both places.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

out=dist app=""
while [ $# -gt 0 ]; do
  case "$1" in
    --app) app="${2:?package: --app needs a path}"; shift ;;
    -*) echo "package: unknown option $1" >&2; exit 1 ;;
    *) out="$1" ;;
  esac
  shift
done
target_triple="aarch64-apple-darwin"

# CI passes the commit in: a pull request build checks out a detached commit.
commit="${OTTOSPACE_COMMIT:-$(git rev-parse HEAD)}"
# The commit's date, not the clock: the same commit always gives the same line.
date="${OTTOSPACE_BUILD_DATE:-$(TZ=UTC git show -s --format=%cd --date=format-local:%Y-%m-%dT%H:%M:%SZ "$commit")}"

# The binary reads both at compile time (`option_env!` in main.rs) for `ottospace --version`.
export OTTOSPACE_COMMIT="${commit:0:12}"
export OTTOSPACE_BUILD_DATE="$date"

[ -n "$app" ] || app="$(scripts/web-bundle --release | tail -n 1)"

version="$(cargo pkgid -p ottospace)"
version="${version##*[#@]}"
target="$(cargo metadata --format-version 1 --no-deps | plutil -extract target_directory raw -)"

# The build must say which commit it is; a stale cached binary would not.
line="$("$target/release/ottospace" --version)"
echo "$line"
case "$line" in
  *"$OTTOSPACE_COMMIT"*) ;;
  *) echo "package: the binary does not report commit $OTTOSPACE_COMMIT" >&2; exit 1 ;;
esac

mkdir -p "$out"
name="ottospace-$target_triple-web"
files=("$name.app.zip" "$name.dmg" osi)
# ditto keeps the bundle layout and its signature intact.
rm -f "$out/$name.app.zip"
ditto -c -k --keepParent "$app" "$out/$name.app.zip"
# For a browser download: drag to Applications. osi installs from the zip.
rm -f "$out/$name.dmg"
scripts/dmg/build "$app" "$out/$name.dmg"
# The zip has no room for osi: beside it, for an install to update osi with.
cp "$root/scripts/osi" "$out/osi"
printf 'version=%s\ncommit=%s\ndate=%s\ntarget=%s\n' "$version" "$commit" "$date" "$target_triple" > "$out/BUILD"
(cd "$out" && shasum -a 256 "${files[@]}" BUILD > SHA256SUMS)

cat "$out/BUILD" "$out/SHA256SUMS"
ls -l "$out"
