#!/bin/bash
# mark.sh covers every source in its folders, ignores what builds leave there, and sees every change.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../../.." && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
fail() { echo "mark: $*" >&2; exit 1; }
cd "$repo"
mapfile -t dirs < <(bash tools/m27/metal/mark.sh --dirs)
# the drivers are a submodule: without --recurse-submodules git names none of their files
git ls-files --recurse-submodules -- "${dirs[@]}" | LC_ALL=C sort >"$T/tracked"
grep -q '^tools/m27/kext/AnathemaAccel/' "$T/tracked" || fail "git names no file of the drivers"
grep -vE '\.md$|AnathemaAccel/test\.cpp$' "$T/tracked" >"$T/git"
bash tools/m27/metal/mark.sh --list | grep -Fxf "$T/tracked" >"$T/list"
diff "$T/git" "$T/list" || fail "a source is not covered (or a kind of file is new: add it in mark.sh)"
while IFS= read -r f; do mkdir -p "$T/r/$(dirname "$f")"; cp "$f" "$T/r/$f"; done <"$T/git"
cp tools/m27/metal/mark.sh "$T/r/tools/m27/metal/"
m() { bash "$T/r/tools/m27/metal/mark.sh"; }
a=$(m); [[ $a =~ ^[0-9a-f]{16}$ ]] || fail "not 16 hex digits: $a"
K=$T/r/tools/m27/kext/AnathemaAccel
mkdir -p "$K/AnathemaAccel.kext/Contents"; touch "$K/a.o" "$K/AnathemaAccel" "$K/AnathemaAccel.kext/Contents/Info.plist"
[ "$(m)" = "$a" ] || fail "what a build leaves changes the mark"
for f in tools/m27/kext/AnathemaAccel/AnathemaGA.cpp tools/m27/metal/runtime/gate.m tools/m27/virtio3d/build-vulkan.sh tools/m27/kext/NVClean/tools/nvk/build.sh; do
	b=$(m); echo "// x" >>"$T/r/$f"; [ "$(m)" != "$b" ] || fail "a change in $f doesn't change the mark"
done
echo "mark: ok ($a)"
