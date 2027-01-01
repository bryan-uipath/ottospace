#!/usr/bin/env bash
# Tests install.sh and scripts/osi against fixture builds in a temp directory: no network, no
# real gh, and HOME points into the temp directory, so the real install is never touched.
#   scripts/test-osi.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
osi="$root/scripts/osi"
target="aarch64-apple-darwin"
zip="ottospace-$target-web.app.zip"

work="$(mktemp -d)"
trap 'pkill -f "$work/home/.*/ottospace-worker run" || true; rm -rf "$work"' EXIT

# Nothing from the caller's environment may point osi at a real directory.
unset OTTOSPACE_HOME OSI_BIN_DIR OSI_APP_DIR OTTOSPACE_CHANNEL OTTOSPACE_VERSION
export HOME="$work/home"
export OSI_RELEASES_URL="file://$work/releases"
export OSI_SELF_URL="file://$osi"
export OSI_GH="$work/fake-gh"
# main's tip, as GitHub would say it; no file: the lookup fails.
export OSI_MAIN_URL="file://$work/main-tip"
# GitHub's compare of two commits: compare/<old>...<new>; no file: the lookup fails.
export OSI_COMPARE_URL="file://$work/compare"
export FAKE_GH_DIR="$work/gh"
# Stands for sw_vers -productVersion: a test never reads the real macOS version.
export OSI_MACOS_VERSION=15.0
mkdir -p "$HOME" "$FAKE_GH_DIR"

bin="$HOME/.local/bin"
state="$HOME/.ottospace/install"
app="$HOME/Applications/ottospace.app"
worker="$app/Contents/Helpers/Taloplex Worker.app/Contents/MacOS/ottospace-worker"
# Set: make_build's app has a worker inside ($work/worker, as both binaries).
with_worker=""

passed=0
failed=0
out=""
status=0

ok() {
  passed=$((passed + 1))
  echo "ok    $1"
}
fail() {
  failed=$((failed + 1))
  echo "FAIL  $1"
  if [ -n "$out" ]; then printf '%s\n' "$out" | sed 's/^/      | /'; fi
}
# check <name> <command...>: passes when the command succeeds.
check() {
  local name="$1"
  shift
  if "$@" >/dev/null 2>&1; then ok "$name"; else fail "$name"; fi
}
# run <command...>: keeps the output in $out and the exit status in $status.
run() {
  status=0
  out="$("$@" 2>&1)" || status=$?
}
says() { printf '%s' "$out" | grep -qF -- "$1"; }
# Build $1 is installed: its app, and the command that runs it.
installed_is() { app_is "$1" && grep -qF "exec '$app/Contents/MacOS/ottospace' \"\$@\"" "$bin/ottospace"; }
state_has() { grep -qxF -- "$1" "$state/current"; }
app_is() { [ "$(cat "$app/Contents/Resources/id")" = "$1" ]; }

# A 40-character commit made of one letter, e.g. `commit a`.
commit() { printf "%040d" 0 | tr 0 "$1"; }

# fixture_osi <file> <version>: this osi with that OSI_VERSION and a last line `# fixture osi <version>`.
fixture_osi() {
  sed "s/^OSI_VERSION=.*/OSI_VERSION=$2/" "$root/scripts/osi" >"$1"
  echo "# fixture osi $2" >>"$1"
}

# make_build <dir> <id> <commit> [<osi version>]: the files scripts/package.sh makes: an ad hoc
# signed fake app (its id in Resources), zipped, BUILD and SHA256SUMS (a release's: BUILD-web and
# SHA256SUMS-web). With a version, also this osi with that OSI_VERSION and a last line
# `# fixture osi <version>`.
make_build() {
  local dir="$1" id="$2" sha="$3" osi_version="${4:-}" stage="$work/stage" suffix
  suffix="$(suffix_of "$dir")"
  rm -rf "$stage" "$dir"
  mkdir -p "$stage/ottospace.app/Contents/MacOS" "$stage/ottospace.app/Contents/Resources" "$dir"
  if [ -n "$osi_version" ]; then fixture_osi "$dir/osi" "$osi_version"; fi
  # A real Mach-O, so the signature check in osi has something to verify.
  cp /usr/bin/true "$stage/ottospace.app/Contents/MacOS/ottospace"
  printf '%s' "$id" >"$stage/ottospace.app/Contents/Resources/id"
  if [ -n "$with_worker" ]; then
    local inside="$stage/ottospace.app/Contents/Helpers/Taloplex Worker.app/Contents/MacOS"
    mkdir -p "$inside"
    cp "$work/worker" "$inside/ottospace-worker"
    cp "$work/worker" "$inside/ottospace-worker-window"
    printf '<plist version="1.0"><dict><key>CFBundleExecutable</key><string>ottospace-worker-window</string></dict></plist>' \
      >"$inside/../Info.plist"
    codesign --force --sign - "$inside/ottospace-worker" "$inside/../.." 2>/dev/null
  fi
  codesign --force --sign - "$stage/ottospace.app" 2>/dev/null
  ditto -c -k --keepParent "$stage/ottospace.app" "$dir/$zip"
  printf 'version=0.1.0\ncommit=%s\ndate=2026-11-12T08:09:00Z\ntarget=%s\n' "$sha" "$target" >"$dir/BUILD$suffix"
  resum "$dir"
}

# What a release's BUILD and SHA256SUMS end in; an artifact's, nothing.
suffix_of() { case "$1" in "$work/releases/"*) echo -web ;; esac; }

# resum <dir>: writes SHA256SUMS for the files as they are now.
resum() {
  local suffix files
  suffix="$(suffix_of "$1")"
  files=("$zip" "BUILD$suffix")
  if [ -f "$1/osi" ]; then files+=(osi); fi
  (cd "$1" && shasum -a 256 "${files[@]}" >"SHA256SUMS$suffix")
}

# make_lite <commit> [<kind line>]: a lite build installed by an older osi: the bare binary as the
# command, and its record.
make_lite() {
  mkdir -p "$bin" "$state"
  rm -rf "$app" "$state/app" "$state/previous"*
  printf '#!/bin/sh\necho "fake ottospace lite"\n' >"$bin/ottospace"
  chmod 755 "$bin/ottospace"
  printf 'channel=main\nref=main-latest\n%sversion=0.1.0\ncommit=%s\ndate=2026-11-12T08:09:00Z\nbinary_sha256=%s\ninstalled=2026-11-12T08:10:00Z\n' \
    "${2:+$2$'\n'}" "$1" "$(shasum -a 256 "$bin/ottospace" | cut -d' ' -f1)" >"$state/current"
}

# make_pr <number> <head commit> <head repo> <is fork: true|false> <author>: what fake gh answers.
make_pr() {
  printf 'OPEN\t%s\t%s\t%s\t%s\n' "$5" "$2" "$3" "$4" >"$FAKE_GH_DIR/pr-$1"
}

# Answers the gh calls osi makes, from files in $FAKE_GH_DIR. A pull request carries the label
# pr-build-web when label-<n> exists; `pr edit --add-label` makes it (fails if edit-fails exists).
cat >"$OSI_GH" <<'EOF'
#!/bin/sh
printf '%s|%s|%s\n' "${GH_HOST:-}" "${GH_REPO:-}" "$*" >>"$FAKE_GH_DIR/log"
case "$1 $2" in
  "pr view")
    if [ -e "$FAKE_GH_DIR/label-$3" ]; then labelled=true; else labelled=false; fi
    printf '%s\t%s\n' "$(cat "$FAKE_GH_DIR/pr-$3")" "$labelled"
    ;;
  "pr edit")
    [ ! -e "$FAKE_GH_DIR/edit-fails" ] || exit 1
    n="$3"
    while [ $# -gt 0 ]; do
      if [ "$1" = --add-label ]; then echo "$n $2" >>"$FAKE_GH_DIR/edits"; fi
      shift
    done
    touch "$FAKE_GH_DIR/label-$n"
    ;;
  "run list")
    while [ $# -gt 0 ]; do
      if [ "$1" = --commit ]; then sha="$2"; fi
      if [ "$1" = --status ]; then only="$2"; fi
      shift
    done
    if [ "${only:-}" = success ] && [ -s "$FAKE_GH_DIR/run-$sha" ]; then
      case "$(head -n 1 "$FAKE_GH_DIR/run-$sha")" in
        *completed*success*) head -n 1 "$FAKE_GH_DIR/run-$sha" ;;
      esac
      exit 0
    fi
    # run-<sha> holds one answer for each call (the last one repeats); else the build decides.
    if [ -s "$FAKE_GH_DIR/run-$sha" ]; then
      head -n 1 "$FAKE_GH_DIR/run-$sha"
      if [ "$(wc -l <"$FAKE_GH_DIR/run-$sha")" -gt 1 ]; then
        tail -n +2 "$FAKE_GH_DIR/run-$sha" >"$FAKE_GH_DIR/run-$sha.next" && mv "$FAKE_GH_DIR/run-$sha.next" "$FAKE_GH_DIR/run-$sha"
      fi
    elif [ -d "$FAKE_GH_DIR/build-$sha" ]; then
      printf '4242\tcompleted\tsuccess\n'
    fi
    ;;
  "run view") echo "scripts success, build in_progress" ;;
  "pr list") cat "$FAKE_GH_DIR/prs" 2>/dev/null ;;
  "run download")
    while [ $# -gt 0 ]; do
      if [ "$1" = -D ]; then dir="$2"; fi
      shift
    done
    cp "$FAKE_GH_DIR"/build-current/* "$dir"
    ;;
  *) exit 1 ;;
esac
EOF
chmod 755 "$OSI_GH"

# publish_pr <head commit> <id> [<built commit>]: the artifact of the run for that head.
publish_pr() {
  make_build "$FAKE_GH_DIR/build-$1" "$2" "${3:-$1}" "${4:-}"
  rm -f "$FAKE_GH_DIR/build-current"
  ln -s "$FAKE_GH_DIR/build-$1" "$FAKE_GH_DIR/build-current"
}

main_dir="$work/releases/download/main-latest"

if command -v shellcheck >/dev/null 2>&1; then
  check "shellcheck" shellcheck "$root/install.sh" "$osi" "$root/scripts/package.sh" "$root/scripts/test-osi.sh"
else
  echo "skip  shellcheck (not installed)"
fi

echo "# install.sh: installs osi, then the main build"
make_build "$main_dir" A "$(commit a)"
run sh "$root/install.sh"
check "install.sh exits 0" [ "$status" = 0 ]
check "osi is installed" [ -x "$bin/osi" ]
check "the main build is installed" installed_is A
check "state records the channel" state_has "channel=main"
check "state records the commit" state_has "commit=$(commit a)"
check "says it uses the terminal's permissions" says "terminal's Accessibility and Screen Recording"
check "names the build in one line" says "Installed Taloplex 0.1.0 (aaaaaaa) from main"
check "a first install has no commits to list" says "first install of main"
not_says() { ! says "$1"; }
check "no download URL" not_says "file://"
check "no command path when the bin directory is on PATH" eval "! PATH='$bin:$PATH' '$bin/osi' install main --force 2>&1 | grep -q '$bin'"
check "the command runs the app's binary in place" "$bin/ottospace"
check "taloplex runs it too" "$bin/taloplex"
check "taloplex names osi in this bin" grep -qF "exec '$bin/osi'" "$bin/taloplex"
printf '#!/bin/sh\necho "osi got $*"\n' >"$work/osi-stand-in"
chmod 755 "$work/osi-stand-in"
sed "s|exec '$bin/osi'|exec '$work/osi-stand-in'|" "$bin/taloplex" >"$work/taloplex"
check "taloplex worker is osi's" [ "$(sh "$work/taloplex" worker status)" = "osi got worker status" ]
check "taloplex-worker is osi worker" [ "$(sed "s|'$bin/osi'|'$work/osi-stand-in'|" "$bin/taloplex-worker" | sh -s status)" = "osi got worker status" ]
check "taloplex update is osi's" [ "$(sh "$work/taloplex" update --check)" = "osi got update --check" ]
check "recorded as web" state_has "kind=web"
# From here on, the installed copy.
osi="$bin/osi"

echo "# current"
run "$osi" current
check "current names channel, version and commit" says "Taloplex main  0.1.0  commit aaaaaaaaaaaa  2026-11-12T08:09:00Z"

echo "# update"
run "$osi" update
check "nothing newer: says up to date" says "Up to date"
rm "$bin/taloplex"
run "$osi" update --check
rm "$bin/taloplex-worker"
check "update --check writes no taloplex" [ ! -e "$bin/taloplex" ]
run "$osi" update
check "up to date after osi 9's install: taloplex is added" "$bin/taloplex"
check "and taloplex-worker" [ -x "$bin/taloplex-worker" ]
make_build "$main_dir" B "$(commit b)"
run "$osi" update --check
check "update --check reports the newer build" says "main is at bbbbbbbbbbbb; installed is aaaaaaaaaaaa"
check "update --check installs nothing" installed_is A
run "$osi" update
check "update installs the newer build" installed_is B
check "an update does not repeat the permissions note" not_says "Accessibility"
check "nor compare commits, as --check does" not_says "installed is"
check "the new commits cannot be read: one line" says "could not list new commits"
check "main's tip unknown: nothing about main" not_says "main has newer commits"
commit b | tr -d '\n' >"$work/main-tip"
run "$osi" update
check "the build is main's tip: nothing about main" not_says "main has newer commits"
commit c | tr -d '\n' >"$work/main-tip"
run "$osi" update
check "main ahead of an up-to-date build: said" says "main has newer commits (ccccccc) than this build."
rm "$work/main-tip"
check "update keeps the previous build" [ "$(cat "$state/previous.app/Contents/Resources/id")" = A ]

echo "# rollback"
run "$osi" rollback
check "rollback puts the previous build back" installed_is A
check "rollback updates the state" state_has "commit=$(commit a)"
run "$osi" rollback
check "a second rollback undoes the first" installed_is B
run "$osi" current
check "current shows the previous build" says "previous:  main  0.1.0  commit aaaaaaaaaaaa"

echo "# new commits"
mkdir -p "$work/compare"
# make_compare <old> <new> <status> <total> <subject>...: GitHub's answer, one commit per subject
# (commit 1, 2, ...), a body under each.
make_compare() {
  local f="$work/compare/$1...$2" status="$3" total="$4" i=0 sep=""
  shift 4
  {
    printf '{"status":"%s","ahead_by":%s,"behind_by":2,"total_commits":%s,"files":[],"commits":[' "$status" "$total" "$total"
    for subject in "$@"; do
      i=$((i + 1))
      printf '%s{"sha":"%040d","author":null,"commit":{"message":"%s\\n\\nbody %s"}}' "$sep" "$i" "$subject" "$i"
      sep=","
    done
    printf ']}'
  } >"$f"
}
# A renamed repository's API answers 301, which curl -f takes for success: only its flags are checked, no network.
lookup_flags() { sh -c "$(sed -n '/^lookup() {/,/^}/p' "$osi"); curl() { echo \"\$@\"; }; lookup https://x.test a"; }
check "a lookup follows redirects, https only" eval "lookup_flags | grep -q -- '^-fsSL --proto =https '"
make_build "$main_dir" C "$(commit c)"
make_compare "$(commit b)" "$(commit c)" ahead 2 "First change" "Second change"
run "$osi" install main
check "lists each new commit, oldest first" eval "printf '%s' \"\$out\" | grep -A1 -xF '  00000000 First change' | grep -qxF '  00000000 Second change'"
check "and not the bodies" not_says "body"
check "and no more line when all are listed" not_says "more:"
run "$osi" install main
check "the same commit: one line" says "no new commits"
make_build "$main_dir" D "$(commit d)"
subjects=()
for n in $(seq 1 30); do subjects+=("Change $n"); done
make_compare "$(commit c)" "$(commit d)" ahead 45 "${subjects[@]}"
run "$osi" install main
check "more than 30: lists 30" [ "$(printf '%s\n' "$out" | grep -c '^  00000000 Change ')" = 30 ]
check "and says how many more, with the compare page" says "  … and 15 more: https://github.com/bryan-uipath/ottospace/compare/cccccccccccc...dddddddddddd"
make_build "$main_dir" E "$(commit e)"
long="$(printf 'x%.0s' $(seq 1 150))"
make_compare "$(commit d)" "$(commit e)" ahead 2 \
  'Bad \u001b[31mred\u001b[0m \u001b]8;;https://evil.example\u0007link\u001b]8;;\u0007 \u009b2J\u202ex\r\u0007end \u009d0;t\u0007\u001b]0;t\u009cC1' "$long"
run "$osi" install main
check "a subject's escape sequences are stripped" says "  00000000 Bad red link xend C1"
subject_plain() { ! printf '%s' "$out" | LC_ALL=C grep -q $'[\x01-\x08\x0b-\x1f\x7f]\|\xc2[\x80-\x9f]\|\xe2\x80\xae'; }
check "no control, C1 or bidi byte reaches the terminal" subject_plain
check "a long subject is cut to 100 characters" says "  00000000 $(printf 'x%.0s' $(seq 1 99))…"
make_build "$main_dir" F "$(commit f)"
make_compare "$(commit e)" "$(commit f)" diverged 3
run "$osi" install main
check "diverged: one line with the compare page" says "main diverged from the build installed before (3 new, 2 not on main): https://github.com/bryan-uipath/ottospace/compare/eeeeeeeeeeee...ffffffffffff"
printf 'not json' >"$work/compare/$(commit f)...$(commit b)"
make_build "$main_dir" B "$(commit b)"
run "$osi" install main
check "an answer that is not JSON: one line" says "could not list new commits"
check "and the install succeeds" [ "$status" = 0 ]
check "and installs" installed_is B
make_build "$main_dir" C "$(commit c)"
make_compare "$(commit b)" "$(commit c)" ahead '"08"' "One"
run "$osi" install main
check "a count that is not a number: one line" eval "says 'could not list new commits' && ! says 'One'"
check "and the install succeeds" [ "$status" = 0 ]
make_build "$main_dir" B "$(commit b)"
printf '{"status":"ahead","total_commits":2,"commits":[{"sha":"%040d","commit":{"message":"One"}},{"sha":"%040d","commit":{}}]}' 1 2 \
  >"$work/compare/$(commit c)...$(commit b)"
run "$osi" install main
check "a commit without a message: one line, no partial list" eval "says 'could not list new commits' && ! says 'One'"
check "and the install succeeds" [ "$status" = 0 ]
make_build "$work/releases/latest/download" S "$(commit 5)"
run "$osi" install stable
check "another channel lists nothing" not_says "commits"
run "$osi" install main
check "back from another channel: as a first install" says "first install of main"

echo "# a build carries osi"
osi_is() { tail -n 1 "$bin/osi" | grep -qxF "# fixture osi $1"; }
cur="$(sed -n 's/^OSI_VERSION=//p' "$root/scripts/osi")"
chmod 750 "$bin/osi"
run "$osi" --version
check "osi --version names osi's version and the build" says "osi $cur"
check "and the build installed" says "Taloplex main  0.1.0  commit"
make_build "$main_dir" O1 "$(commit 1)" $((cur + 1))
run "$osi" install main
check "a newer osi in the build replaces the installed one" osi_is $((cur + 1))
check "it says so" says "Updated osi too."
check "the build installs as well" installed_is O1
check "osi keeps its mode" [ "$(stat -f %Lp "$bin/osi")" = 750 ]
run "$osi" current
check "current names osi's version" says "osi:       version $((cur + 1))"
make_build "$main_dir" O2 "$(commit 2)" $((cur + 1))
run "$osi" install main
check "the same version: not replaced" not_says "Updated osi"
make_build "$main_dir" O3 "$(commit 3)" "$cur"
run "$osi" install main
check "an older version: not replaced" osi_is $((cur + 1))
check "and not said" not_says "Updated osi"
make_build "$main_dir" O4 "$(commit 4)"
run "$osi" install main
check "a build without osi changes nothing of osi" osi_is $((cur + 1))
check "and installs" installed_is O4
run "$osi" rollback
check "rollback does not roll osi back" osi_is $((cur + 1))
# A bundled osi without the marker line is not osi.
make_build "$main_dir" O5 "$(commit 5)" $((cur + 9))
sed -i '' '2d' "$main_dir/osi"
resum "$main_dir"
run "$osi" install main
check "a bundled osi without the marker: not used" osi_is $((cur + 1))
check "the build installs" installed_is O5
# An installed osi without the marker is not osi's to replace.
cp "$bin/osi" "$work/osi-kept"
printf '#!/bin/sh\necho mine\n' >"$bin/osi"
make_build "$main_dir" O6 "$(commit 6)" $((cur + 9))
run "$work/osi-kept" install main
check "an installed osi without the marker: left alone" [ "$(sh "$bin/osi")" = mine ]
check "the build installs" installed_is O6
mv "$work/osi-kept" "$bin/osi"
# A changed osi fails its checksum, the build with it.
make_build "$main_dir" O7 "$(commit 7)" $((cur + 9))
echo tampered >>"$main_dir/osi"
run "$osi" install main
check "an osi that fails its checksum: refused" says "checksum mismatch for osi"
check "osi is not replaced" osi_is $((cur + 1))
check "nor the build" installed_is O6
rm "$main_dir/osi"
run "$osi" install main
check "a listed osi that fails to download: refused" says "download failed"
check "and nothing changed" installed_is O6
make_build "$main_dir" B "$(commit b)"
run "$osi" install main

echo "# checksum mismatch"
make_build "$main_dir" C "$(commit c)"
echo tampered >>"$main_dir/$zip"
run "$osi" update
check "a bad checksum fails" [ "$status" != 0 ]
check "it says so" says "checksum mismatch"
check "the old binary is still installed" installed_is B
check "the state is unchanged" state_has "commit=$(commit b)"
make_build "$main_dir" C "$(commit c)"
sed -i '' 's/^commit=.*/commit=dddddddddddddddddddddddddddddddddddddddd/' "$main_dir/BUILD-web"
run "$osi" install main
check "a changed BUILD file fails" [ "$status" != 0 ]
check "the old binary is still installed" installed_is B
make_build "$main_dir" B "$(commit b)"

echo "# a taloplex that is not osi's"
mv "$bin/taloplex" "$work/other"
ln -s "$work/other" "$bin/taloplex"
run "$osi" install main --force
check "a link to another's is left alone" [ -L "$bin/taloplex" ]
check "and says to run ottospace" says "osi did not install it: left as it is"
rm "$bin/taloplex"
run "$osi" install main --force
check "with it gone, taloplex is back" "$bin/taloplex"
printf 'mine\n' >"$bin/taloplex-worker"
chflags uchg "$bin/taloplex"
make_build "$main_dir" B2 "$(commit c)"
run "$osi" update
check "a locked taloplex does not stop the install" [ "$status" = 0 ]
check "which is recorded" state_has "commit=$(commit c)"
chflags nouchg "$bin/taloplex"
check "a taloplex-worker that is not osi's is left alone" [ "$(cat "$bin/taloplex-worker")" = mine ]
rm "$bin/taloplex-worker"
make_build "$main_dir" B "$(commit b)"
run "$osi" install main --force

echo "# pull request from this repository, renamed"
make_pr 30 "$(commit e)" bryan-uipath/taloplex false bryan-uipath
publish_pr "$(commit e)" PR30
run "$osi" install pr 30
check "the new repository name is no fork" installed_is PR30

echo "# pull request from this repository"
make_pr 30 "$(commit e)" bryan-uipath/ottospace false bryan-uipath
publish_pr "$(commit e)" PR30
run "$osi" install pr 30
check "installs the pull request build" installed_is PR30
check "shows the author" says "Pull request #30 (OPEN) by bryan-uipath"
check "shows the head commit" says "head: $(commit e)"
check "state records the pull request" state_has "ref=30"
run "$osi" update
check "pull request unchanged: up to date" says "Up to date"
make_pr 30 "$(commit f)" bryan-uipath/ottospace false bryan-uipath
touch "$FAKE_GH_DIR/label-30"
run env OSI_START_MAX=0 "$osi" update
check "new head without a build fails" says "no build for commit ffffffffffff"
check "the old binary is still installed" installed_is PR30
publish_pr "$(commit f)" PR30b
run "$osi" update
check "update follows the pull request's head" installed_is PR30b
make_pr 31 "$(commit 1)" bryan-uipath/ottospace false bryan-uipath
publish_pr "$(commit 1)" WRONG "$(commit 2)"
run "$osi" install pr 31
check "a build of another commit is refused" says "not the pull request's head"
check "the old binary is still installed" installed_is PR30b

make_pr 29 "$(commit 8)" bryan-uipath/ottospace false bryan-uipath
publish_pr "$(commit 8)" PR29 "$(commit 8)" 99
run "$osi" install pr 29
check "a pull request build installs" installed_is PR29
check "but its osi is not taken, whatever its number" eval "! grep -qxF '# fixture osi 99' '$bin/osi'"
publish_pr "$(commit f)" PR30b
run "$osi" install pr 30

echo "# pull request from a fork"
make_pr 32 "$(commit 3)" mallory/ottospace true mallory
publish_pr "$(commit 3)" FORK
run "$osi" install pr 32
check "a fork is refused" [ "$status" != 0 ]
check "it warns" says "WARNING: this pull request comes from a fork"
check "it shows the author" says "by mallory"
check "nothing was installed" installed_is PR30b
run "$osi" install pr 32 --allow-fork </dev/null
check "--allow-fork without the typed commit is refused" [ "$status" != 0 ]
check "nothing was installed" installed_is PR30b
out="$(echo nope | "$osi" install pr 32 --allow-fork 2>&1)" || true
check "--allow-fork with the wrong commit is refused" installed_is PR30b
out="$(echo 3333333 | "$osi" install pr 32 --allow-fork 2>&1)" || true
check "--allow-fork with the typed commit installs" installed_is FORK
# Same repository name but the fork flag set, and the reverse: both count as a fork.
make_pr 33 "$(commit 3)" bryan-uipath/ottospace true mallory
run "$osi" install pr 33
check "isCrossRepository alone marks a fork" says "refusing to install a build from a fork"
make_pr 34 "$(commit 3)" mallory/ottospace false mallory
run "$osi" install pr 34
check "another head repository alone marks a fork" says "refusing to install a build from a fork"
run "$osi" rollback
check "rollback leaves the fork build" installed_is PR30b

echo "# releases"
make_build "$work/releases/download/v0.1.0" V1 "$(commit 4)"
make_build "$work/releases/latest/download" V2 "$(commit 5)"
run "$osi" install v0.1.0
check "installs a release by tag" installed_is V1
run "$osi" update
check "a pinned release does not update" says "Pinned to v0.1.0"
run "$osi" install stable
check "installs the latest release" installed_is V2
run "$osi" install v9.9.9
check "a missing release fails" [ "$status" != 0 ]
check "the old binary is still installed" installed_is V2
run "$osi" install 'v1;rm'
check "a bad version is refused" says "bad version"

echo "# the app"
# The app cannot be staged: nothing may change, the command included.
chmod 555 "$HOME/Applications"
run "$osi" install main
chmod 755 "$HOME/Applications"
check "an app that cannot be staged fails" [ "$status" != 0 ]
check "the old build is still installed" installed_is V2
check "the state is unchanged" state_has "commit=$(commit 5)"
run "$osi" install main
check "installs the app" app_is B
check "the app's signature verifies" codesign --verify --deep --strict "$app"
check "osi records the app" grep -qxF "path=$app" "$state/app"
make_build "$main_dir" J "$(commit 9)"
sed -i '' '/app\.zip/d' "$main_dir/SHA256SUMS-web"
run "$osi" install main
check "a file missing from SHA256SUMS fails" says "SHA256SUMS has no checksum for $zip"
check "the old build is still installed" installed_is B
mkdir -p "$work/tmp"
make_build "$main_dir" J "$(commit 9)"
run env TMPDIR="$work/tmp" "$osi" install main
check "the temp directory is cleaned up" [ -z "$(ls -A "$work/tmp")" ]
check "the build installs" installed_is J
for old in --lite --app; do
  run "$osi" install main "$old"
  check "$old: refused, and says why" says "there is one build now"
done
run "$osi" install main --web
check "--web still installs" [ "$status" = 0 ]
# The command deleted, then a new build: the record of the build before is stale.
make_build "$main_dir" G "$(commit 6)"
rm "$bin/ottospace"
run "$osi" install main
run "$osi" rollback
check "a build whose app is gone: no rollback" says "the previous build's app is gone"
check "and the command still runs this build's app" installed_is G

echo "# self-update"
run "$osi" self-update
check "self-update exits 0" [ "$status" = 0 ]
printf '#!/bin/sh\necho not osi\n' >"$work/not-osi"
run env OSI_SELF_URL="file://$work/not-osi" "$osi" self-update
check "self-update refuses a file that is not osi" [ "$status" != 0 ]
check "osi still works" "$osi" current

echo "# a lite build, no longer made"
web_app="$HOME/Applications/ottospace Web.app"
for kind in "" kind=lite; do
  make_build "$main_dir" W1 "$(commit 1)" "$cur"
  make_lite "$(commit a)" "$kind"
  run "$osi" current
  check "${kind:-no kind}: current says it is no longer built" says "lite, no longer built"
  run "$osi" update --check
  check "update --check says it moves" says "an update moves it to ottospace.app"
  check "and changes nothing" [ "$("$bin/ottospace")" = "fake ottospace lite" ]
  run "$osi" update
  check "update moves it to the app" installed_is W1
  check "recorded as web" state_has "kind=web"
  run "$osi" current
  check "current names no kind" not_says "lite"
  run "$osi" rollback
  check "rollback brings the lite build back" [ "$("$bin/ottospace")" = "fake ottospace lite" ]
  run "$osi" rollback
  check "and forward again" installed_is W1
done
make_lite "$(commit 1)" kind=lite
run "$osi" list
check "lite at main's own commit: list does not mark main's build installed" not_says "(installed)"
run "$osi" update
check "and update moves it" installed_is W1
run "$osi" list
check "then list marks it" says "(installed)"
run "$osi" rollback
check "a rollback at one commit brings the lite build back" [ "$("$bin/ottospace")" = "fake ottospace lite" ]
make_lite "$(commit 4)" kind=lite
sed -i '' 's/^channel=.*/channel=version/; s/^ref=.*/ref=v0.1.0/' "$state/current"
run "$osi" update
check "pinned to a release: moved to that release's app" installed_is V1
check "and still pinned" state_has "ref=v0.1.0"
# The lite command running: its program is the command itself.
make_lite "$(commit a)" kind=lite
sleep 60 &
alive=$!
lite_program="$(cd -P "$bin" && pwd)/ottospace"
printf '#!/bin/sh\necho %s\n' "$lite_program" >"$work/ps-lite"
chmod 755 "$work/ps-lite"
printf '%s\n%s\n' "$alive" "$lite_program" >"$HOME/.ottospace/running"
run env OSI_PS="$work/ps-lite" "$osi" update
check "the lite command running: says to start it again" says "Taloplex is running the old build"
kill "$alive"
wait "$alive" 2>/dev/null || true
rm "$HOME/.ottospace/running"
# Its app too, when the user had asked for it.
make_lite "$(commit a)" kind=lite
mkdir -p "$app/Contents/Resources"
printf lite >"$app/Contents/Resources/id"
printf 'path=%s\nkind=lite\nversion=0.1.0\ncommit=%s\n' "$app" "$(commit a)" >"$state/app"
run "$osi" update
check "a lite app osi installed: replaced" installed_is W1
run "$osi" rollback
check "and put back by a rollback" app_is lite
make_lite "$(commit a)" kind=lite
mkdir -p "$app/Contents/Resources"
printf mine >"$app/Contents/Resources/id"
run "$osi" update
check "an app osi did not install: left alone" app_is mine
check "and says why" says "ottospace.app exists and osi did not install it"
check "the lite command stays" [ "$("$bin/ottospace")" = "fake ottospace lite" ]
run "$osi" update --force
check "update --force replaces it" installed_is W1
make_lite "$(commit a)" kind=lite
rm "$main_dir/BUILD-web"
run "$osi" update
check "no web build published: says so" says "no build at"
check "and changes nothing" [ "$("$bin/ottospace")" = "fake ottospace lite" ]
# osi 4's web build: its own app and command, and its record.
make_build "$main_dir" W2 "$(commit 2)"
mkdir -p "$web_app"
printf '#!/bin/sh\n' >"$bin/ottospace-web"
printf 'channel=main\npath=%s\ncommand=%s\n' "$web_app" "$bin/ottospace-web" >"$state/web"
run "$osi" update
check "osi 4's web app is removed" [ ! -e "$web_app" ]
check "and its command" [ ! -e "$bin/ottospace-web" ]
check "and its record" [ ! -e "$state/web" ]
check "and says so" says "the web build is now Taloplex"

echo "# where a pull request's build comes from"
make_pr 77 "$(commit 7)" bryan-uipath/ottospace false bryan-uipath
publish_pr "$(commit 7)" W7
: >"$FAKE_GH_DIR/log"
run "$osi" install pr 77
check "from build-web.yml" grep -qE -- "--workflow build-web.yml .*--commit $(commit 7)" "$FAKE_GH_DIR/log"
check "its own artifact" grep -qF -- "-n ottospace-$target-web" "$FAKE_GH_DIR/log"
make_build "$main_dir" W6 "$(commit 6)"
run sh "$root/install.sh"
check "install.sh installs main over it" installed_is W6

echo "# worker"
# No worker inside W6.
run "$osi" worker
check "a build with no worker: refused" [ "$status" != 0 ]
check "and says to update" says "osi update, then osi worker"
# A program, not a script: osi finds the running worker by its command line. It answers from files in $HOME.
cat >"$work/worker.c" <<'EOF'
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
static FILE *at(const char *name, const char *mode) {
  char path[1024];
  snprintf(path, sizeof path, "%s/%s", getenv("HOME"), name);
  return fopen(path, mode);
}
static void show(const char *name) {
  FILE *f = at(name, "r");
  for (int c; f && (c = fgetc(f)) != EOF;) putchar(c);
}
int main(int argc, char **argv) {
  if (strstr(argv[0], "-window")) {
    FILE *f = at("window-path", "w");
    fprintf(f, "%s", getenv("PATH"));
    return fclose(f);
  }
  const char *cmd = argc > 1 ? argv[1] : "";
  if (!strcmp(cmd, "run")) {
    if (at("worker-breaks", "r")) return puts("no key"), 2;
    return at(getenv("FAKE_LOCK") ? getenv("FAKE_LOCK") : ".ottospace/worker/lock", "w") ? sleep(60) : 1;
  }
  if (!strcmp(cmd, "status")) return show("worker-status"), at("worker-mute", "r") ? 2 : 0;
  printf("worker got %s %s\n", cmd, argc > 2 ? argv[2] : "");
  return 0;
}
EOF
cc -o "$work/worker" "$work/worker.c"
with_worker=1
make_build "$main_dir" W7 "$(commit 7)"
run "$osi" update
check "the worker comes with an update" [ -x "$worker" ]
mkdir -p "$HOME/.ottospace/worker"
run env PATH="/caller/bin:$PATH" "$osi" worker
check "osi worker opens its window" says "Opened the worker's window"
for _ in $(seq 50); do [ -s "$HOME/window-path" ] && break; sleep 0.1; done
check "with the caller's PATH" grep -q "^/caller/bin:" "$HOME/window-path"
run "$osi" worker pair 192.0.2.10:7879
check "its other commands are the worker's" says "worker got pair 192.0.2.10:7879"
run "$osi" worker restart
check "restart with none running: refused" says "the worker is not running"
worker_pid() { pgrep -f "$HOME/Applications/.*/ottospace-worker run"; }
FAKE_LOCK=other-lock "$worker" run &
disown
run "$osi" worker restart --force
check "another home's worker is left alone" says "the worker is not running"
kill "$(worker_pid)"
"$worker" run &
disown
old="$(worker_pid)"
for _ in $(seq 50); do [ -f "$HOME/.ottospace/worker/lock" ] && break; sleep 0.1; done
make_build "$main_dir" W8 "$(commit 8)"
run "$osi" update
check "an update says the worker runs the old build" says "osi worker restart"
printf 'main studio: connected\njob 7: running, lease 9 s left\njob 8: exited\n' >"$HOME/worker-status"
run "$osi" worker restart
check "restart with a task running: refused" says "1 task(s) run on it"
check "and it goes on" [ "$(worker_pid)" = "$old" ]
run "$osi" worker restart --force
check "--force restarts it" says "Restarted the worker."
now="$(worker_pid || true)"
check "as another process" [ "${now:-$old}" != "$old" ]
printf 'job 8: exited\n' >"$HOME/worker-status"
run "$osi" worker restart
check "restart with no task running" says "Restarted the worker."
printf 'not running\n' >"$HOME/worker-status"
run "$osi" worker restart
check "restart of one whose socket is gone: refused" says "did not say what it runs"
run env OSI_WORKER_WAIT=0 "$osi" worker restart --force
check "one that does not answer is not called restarted" says "does not answer yet"
echo >"$HOME/worker-status"
touch "$HOME/worker-mute"
run env OTTOSPACE_HOME= OSI_WORKER_WAIT=0 "$osi" worker restart --force
check "nor one that refuses" says "does not answer yet"
rm "$HOME/worker-mute"
echo "not running" >"$HOME/worker-status"
touch "$HOME/worker-breaks"
run "$osi" worker restart --force
check "one that exits: its log's last line" says "the worker did not start: no key"
rm "$HOME/worker-breaks"
"$worker" run &
disown
# Uninstalled from a build with no worker inside, as after a rollback to an older one.
with_worker=""
make_build "$main_dir" W9 "$(commit 9)"
run "$osi" update
agent="$HOME/Library/LaunchAgents/com.ottospace.worker.plist"
mkdir -p "$(dirname "$agent")"
plutil -create xml1 "$agent"
plutil -insert ProgramArguments -json "[\"$worker\", \"run\"]" "$agent"

echo "# uninstall"
echo '{}' >"$HOME/.ottospace/settings.json"
mkdir -p "$HOME/.ottospace/tasks"
run "$osi" uninstall
check "removes the command" [ ! -e "$bin/ottospace" ]
check "and taloplex" [ ! -e "$bin/taloplex" ]
check "and taloplex-worker" [ ! -e "$bin/taloplex-worker" ]
check "removes osi" [ ! -e "$bin/osi" ]
check "removes the app" [ ! -e "$app" ]
check "stops the worker" eval '! worker_pid'
check "and its start at login" [ ! -e "$agent" ]
check "removes its state" [ ! -e "$state" ]
check "removes ottospace Web.app" [ ! -e "$web_app" ]
check "removes ottospace-web" [ ! -e "$bin/ottospace-web" ]
check "keeps settings.json" [ -f "$HOME/.ottospace/settings.json" ]
check "keeps tasks" [ -d "$HOME/.ottospace/tasks" ]

echo "# a command osi did not install"
osi="$root/scripts/osi"
mkdir -p "$bin"
printf '#!/bin/sh\necho mine\n' >"$bin/ottospace"
chmod 755 "$bin/ottospace"
run "$osi" install main
check "is not replaced" [ "$("$bin/ottospace")" = mine ]
check "nor an app installed" [ ! -e "$app" ]
check "osi says why" says "osi did not install it"
make_build "$main_dir" K "$(commit a)"
run "$osi" install main --force
check "--force replaces it" installed_is K
printf '#!/bin/sh\necho mine\n' >"$bin/osi"
run sh "$root/install.sh"
check "install.sh does not replace another osi" [ "$(sh "$bin/osi")" = mine ]
rm "$bin/osi"

echo "# an app osi did not install"
run "$osi" uninstall
mkdir -p "$app/Contents/Resources"
printf mine >"$app/Contents/Resources/id"
make_build "$main_dir" M "$(commit c)"
run "$osi" install main
check "is not replaced" app_is mine
check "osi says why" says "ottospace.app exists and osi did not install it"
check "the command is not installed either" [ ! -e "$bin/ottospace" ]
run "$osi" install main --force
check "--force replaces it" installed_is M
run "$osi" uninstall
check "then it is osi's to remove" [ ! -e "$app" ]

echo "# rollback with the command missing"
run "$osi" install main
make_build "$main_dir" N "$(commit d)"
run "$osi" update
rm "$bin/ottospace"
run "$osi" rollback
check "puts the previous build back" installed_is M
check "keeps no record of a build it has no copy of" [ ! -e "$state/previous" ]
check "nor a binary for it" [ ! -e "$state/previous.bin" ]
run "$osi" rollback
check "a second rollback has nothing to go back to" says "no previous build"

echo "# gh cannot be pointed at another host"
publish_pr "$(commit f)" PR30c
: >"$FAKE_GH_DIR/log"
run env GH_HOST=evil.example GH_REPO=evil/ottospace "$osi" install pr 30
check "the pull request build installs" installed_is PR30c
check "gh was called three times" [ "$(wc -l <"$FAKE_GH_DIR/log" | tr -d ' ')" = 3 ]
check "every call names github.com" [ "$(grep -c -- '-R github.com/bryan-uipath/ottospace' "$FAKE_GH_DIR/log")" = 3 ]
check "GH_HOST and GH_REPO do not reach gh" eval "! grep -q evil '$FAKE_GH_DIR/log'"

echo "# a build that is not finished"
make_pr 35 "$(commit 5)" bryan-uipath/ottospace false bryan-uipath
publish_pr "$(commit 5)" PR35
printf '77\tqueued\tnone\n77\tin_progress\tnone\n77\tcompleted\tsuccess\n' >"$FAKE_GH_DIR/run-$(commit 5)"
run env OSI_POLL=0 "$osi" install pr 35
check "a queued build is waited for and installed" installed_is PR35
check "it says the build was queued" says "Build queued; waiting"
check "then that it is running" says "Build running; waiting"
check "then that it finished" says "Build finished after"
printf '77\tin_progress\tnone\n' >"$FAKE_GH_DIR/run-$(commit 5)"
run "$osi" install pr 35 --no-wait
check "--no-wait stops at a running build" [ "$status" != 0 ]
check "and says its state with the run" says "is running: https://github.com/bryan-uipath/ottospace/actions/runs/77"
run env OSI_POLL=0 OSI_WAIT_MAX=2 "$osi" install pr 35
check "a build that never ends gives up" says "the build is still running after"
make_pr 36 "$(commit 6)" bryan-uipath/ottospace false bryan-uipath
printf '78\tcompleted\tfailure\n' >"$FAKE_GH_DIR/run-$(commit 6)"
run "$osi" install pr 36
printf '79\tcompleted\tcancelled\n' >"$FAKE_GH_DIR/run-$(commit 6)"
run "$osi" install pr 36
check "a cancelled build says a newer push replaces it" says "was cancelled (a newer push replaces it"
printf '78\tcompleted\tfailure\n' >"$FAKE_GH_DIR/run-$(commit 6)"
run "$osi" install pr 36
check "a failed build is named with its run" says "failed (failure): https://github.com/bryan-uipath/ottospace/actions/runs/78"
check "the old binary is still installed" installed_is PR35
rm -f "$FAKE_GH_DIR/run-$(commit 5)"

echo "# a pull request without the label pr-build-web"
make_pr 37 "$(commit 0)" bryan-uipath/ottospace false bryan-uipath
publish_pr "$(commit 0)" PR37
# The run appears two polls after the label.
printf '\n\n80\tqueued\tnone\n80\tcompleted\tsuccess\n' >"$FAKE_GH_DIR/run-$(commit 0)"
run env OSI_POLL=0 "$osi" install pr 37
check "adds the label" [ "$(cat "$FAKE_GH_DIR/edits")" = "37 pr-build-web" ]
check "says it asked for a build" says "Asked GitHub to build pull request 37 (label pr-build-web)"
check "waits for the run to appear" says "Build requested; waiting"
check "then for the build" says "Build queued; waiting"
check "and installs it" installed_is PR37
make_pr 37 "$(commit 8)" bryan-uipath/ottospace false bryan-uipath
publish_pr "$(commit 8)" PR37b
printf '\n81\tcompleted\tsuccess\n' >"$FAKE_GH_DIR/run-$(commit 8)"
run env OSI_POLL=0 "$osi" update
check "already labelled: the label is not added again" [ "$(wc -l <"$FAKE_GH_DIR/edits" | tr -d ' ')" = 1 ]
check "waits for the run of the new head and installs it" installed_is PR37b
make_pr 38 "$(commit 9)" bryan-uipath/ottospace false bryan-uipath
touch "$FAKE_GH_DIR/edit-fails"
: >"$FAKE_GH_DIR/log"
run env OSI_POLL=0 "$osi" install pr 38
rm "$FAKE_GH_DIR/edit-fails"
check "a label that cannot be added fails" [ "$status" != 0 ]
check "and says to ask a maintainer" says "ask a maintainer to add it"
check "it tries once" [ "$(grep -c '|pr edit 38' "$FAKE_GH_DIR/log")" = 1 ]
check "nothing was installed" installed_is PR37b
make_pr 39 "$(commit 9)" bryan-uipath/ottospace false bryan-uipath
run "$osi" install pr 39 --no-wait
check "--no-wait adds the label" [ -e "$FAKE_GH_DIR/label-39" ]
check "and says the build was requested" says "is requested: run this again in a few minutes"
check "and exits non-zero" [ "$status" != 0 ]
run "$osi" install pr 39 --no-wait
check "--no-wait, labelled, no run yet: says there is no build" says "no build for commit 999999999999"
# Back to pull request 35, which the list below marks as installed.
publish_pr "$(commit 5)" PR35
run "$osi" install pr 35

echo "# list"
printf '35\t%s\tfalse\ttrue\tA title\twith a tab\n36\t%s\tfalse\ttrue\tFails\n32\t%s\ttrue\ttrue\tFrom a fork\n41\t%s\tfalse\tfalse\tNot asked\n' \
  "$(commit 5)" "$(commit 6)" "$(commit 3)" "$(commit b)" >"$FAKE_GH_DIR/prs"
run "$osi" list
check "list shows main" says "osi install main"
check "list marks the installed build" says "pr 35     5555555  ready  (installed)"
check "list shows a failed build" says "pr 36     6666666  failed (failure)"
check "list marks a fork" says "ready, from a fork"
check "list shows titles" says "From a fork"
check "list says how to build an unlabelled pull request" says "pr 41     bbbbbbb  no build (to build it: osi install pr 41)"
printf '40\t%s\tfalse\ttrue\tBad \033[31m\302\233title \342\200\256x\n' "$(commit 6)" >"$FAKE_GH_DIR/prs"
out="$("$osi" list 2>&1)" || true
only_plain() { ! printf '%s' "$out" | LC_ALL=C grep -q '[^[:print:][:space:]]'; }
check "a title cannot send escape, C1 or bidi bytes to the terminal" only_plain
# No "[31m" left over; the C1 CSI takes "t" as its final byte, as a terminal would.
check "a title's escape sequences leave nothing behind" says "Bad itle x"
printf '42\t%s\tfalse\ttrue\tKeys \342\214\230\342\207\247R\n' "$(commit 6)" >"$FAKE_GH_DIR/prs"
run "$osi" list
check "a title keeps its UTF-8" says "Keys ⌘⇧R"
make_pr 35 "$(commit 7)" bryan-uipath/ottospace false bryan-uipath
printf '77\tin_progress\tnone\n' >"$FAKE_GH_DIR/run-$(commit 7)"
run "$osi" update --no-wait
check "update takes --no-wait" says "is running: https://github.com/bryan-uipath/ottospace/actions/runs/77"
check "and installs nothing" installed_is PR35

echo "# a running ottospace"
# The app writes `running` (pid, program); osi checks the pid lives and is that program. A live
# process stands in for the app; the fake OSI_PS says which program it is.
sleep 60 &
alive=$!
# The app records its resolved path. Here the app is under /var, a symlink to /private/var.
ours="$(cd -P "$HOME/Applications" && pwd)/ottospace.app/Contents/MacOS/ottospace"
printf '#!/bin/sh\necho %s\n' "$ours" >"$work/ps-ours"
printf '#!/bin/sh\necho /bin/sleep\n' >"$work/ps-other"
chmod 755 "$work/ps-ours" "$work/ps-other"
running_line="Taloplex is running the old build: quit it and start it again."
rm -f "$HOME/.ottospace/running"
run env OSI_PS="$work/ps-ours" "$osi" install main --force
check "no file (nothing running, or only \`ottospace ctl\`): not said" not_says "is running"
printf '%s\n%s\n' "$alive" "$ours" >"$HOME/.ottospace/running"
run env OSI_PS="$work/ps-ours" "$osi" install main --force
check "the installed app running: said in one line" says "$running_line"
# Moved aside by the update: lsof would name its new place.
rm -rf "$state/previous.app"
printf '#!/bin/sh\nif [ -e %s ]; then echo %s; else echo %s; fi\n' "$state/previous.app" \
  "$state/previous.app/Contents/MacOS/ottospace" "$ours" >"$work/ps-app"
chmod 755 "$work/ps-app"
printf '%s\n%s\n' "$alive" "$ours" >"$HOME/.ottospace/running"
make_build "$main_dir" P "$(commit e)"
run env OSI_PS="$work/ps-app" "$osi" update
check "the app running, moved aside by the update: said" says "$running_line"
check "and the app was set aside" [ -e "$state/previous.app" ]
printf '%s\n%s\n' "$alive" "$ours" >"$HOME/.ottospace/running"
run env OSI_PS="$work/ps-other" "$osi" install main --force
check "its pid now another program's: not said" not_says "is running"
run "$osi" install main --force
check "the real lister sees sleep, not ottospace: not said" not_says "is running"
printf '%s\n%s\n' "$alive" /somewhere/target/debug/ottospace >"$HOME/.ottospace/running"
run env OSI_PS="$work/ps-ours" "$osi" install main --force
check "an ottospace osi did not install: not said" not_says "is running"
kill "$alive"
wait "$alive" 2>/dev/null || true
printf '%s\n%s\n' "$alive" "$ours" >"$HOME/.ottospace/running"
run env OSI_PS="$work/ps-ours" "$osi" install main --force
check "a stale file (pid gone): not said" not_says "is running"
rm "$HOME/.ottospace/running"

echo "# macOS version"
make_build "$main_dir" M "$(commit f)"
run env OSI_MACOS_VERSION=14.6.1 "$osi" install main --force
check "macOS 14: install refused" [ "$status" != 0 ]
check "and says found and required" says "Taloplex needs macOS 15 or later; this Mac has 14.6.1."
check "and keeps the installed build" installed_is P
run env OSI_MACOS_VERSION=14.6.1 "$osi" update
check "macOS 14: update refused" [ "$status" != 0 ]
check "and says why" says "Taloplex needs macOS 15 or later; this Mac has 14.6.1."
check "and keeps the installed build" installed_is P
run env OSI_MACOS_VERSION=14.6.1 "$osi" update --check
check "macOS 14: update --check still reports" says "Run: osi update"
run env OSI_MACOS_VERSION=15.1 "$osi" install main --force
check "macOS 15.1: installs" installed_is M
make_build "$main_dir" N "$(commit 1)"
run env OSI_MACOS_VERSION=26.0 "$osi" update
check "macOS 26: updates" installed_is N

echo "# overrides"
run env OSI_BIN_DIR="$work/elsewhere/bin" OSI_APP_DIR="$work/elsewhere/apps" OTTOSPACE_HOME="$work/elsewhere/home" "$osi" install main
check "OSI_APP_DIR moves the app" [ -d "$work/elsewhere/apps/ottospace.app" ]
check "OSI_BIN_DIR moves the command" [ -x "$work/elsewhere/bin/ottospace" ]
check "OTTOSPACE_HOME moves the state" [ -f "$work/elsewhere/home/install/current" ]
run env OSI_RELEASES_URL="http://example.invalid" "$osi" install main
check "plain http is refused" says "refusing to download"

echo
echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
