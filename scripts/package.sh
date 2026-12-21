#!/usr/bin/env bash
# Builds what a release or a CI build publishes, into <out dir> (default: dist):
#   ottospace-<target>.tar.gz   the bare `ottospace` binary, and `osi` (an install updates osi with it)
#   ottospace-<target>.app.zip  ottospace.app
#   BUILD                       version, commit and commit date, one key=value per line
#   SHA256SUMS                  checksums of the three files above
# `--web` instead: ottospace-<target>-web.app.zip (`scripts/web-bundle --release`: web panes,
# Chromium inside), the same app in ottospace-<target>-web.dmg (`scripts/dmg/build`), `osi`, BUILD
# and SHA256SUMS.
# `--app <ottospace.app>`: packs that app (`scripts/ci-sign`'s, signed) instead of bundling one; the
# binary must be built already.
# `scripts/osi` reads these names: change them in both places.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

web=0 out=dist app=""
while [ $# -gt 0 ]; do
  case "$1" in
    --web) web=1 ;;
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

if [ -n "$app" ]; then :
elif [ $web = 1 ]; then app="$(scripts/web-bundle --release | tail -n 1)"
else scripts/bundle.sh; fi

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
name="ottospace-$target_triple"
# One kind of package to a folder: the other kind's files would sit there unchecked.
rm -f "$out/$name.tar.gz" "$out/$name.app.zip" "$out/$name-web.app.zip" "$out/$name-web.dmg" "$out/osi"
# ditto keeps the bundle layout and its signature intact.
if [ $web = 1 ]; then
  files=("$name-web.app.zip" "$name-web.dmg" osi)
  ditto -c -k --keepParent "$app" "$out/$name-web.app.zip"
  # For a browser download: drag to Applications. osi installs from the zip.
  scripts/dmg/build "$app" "$out/$name-web.dmg"
  # The zip has no room for osi: beside it, for an install to update osi with.
  cp "$root/scripts/osi" "$out/osi"
else
  files=("$name.tar.gz" "$name.app.zip")
  tar -czf "$out/$name.tar.gz" -C "$target/release" ottospace -C "$root/scripts" osi
  ditto -c -k --keepParent "${app:-$target/release/bundle/ottospace.app}" "$out/$name.app.zip"
fi
printf 'version=%s\ncommit=%s\ndate=%s\ntarget=%s\n' "$version" "$commit" "$date" "$target_triple" > "$out/BUILD"
(cd "$out" && shasum -a 256 "${files[@]}" BUILD > SHA256SUMS)

cat "$out/BUILD" "$out/SHA256SUMS"
ls -l "$out"
