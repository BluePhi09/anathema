#!/bin/bash
# mark.sh: the mark of the Metal layer in this checkout, 16 hex digits. AnathemaAccel.kext and the layer are two halves
# of one thing in two places (the boot partition and the system volume), and nothing replaces both at one moment. So
# both halves carry this mark in their names: AnathemaMetal-MARK.bundle, /Library/Anathema/Vulkan-MARK. Both builds ask here,
# each kext looks only for its own half, and an older pair can stay beside a newer one.
#   usage: mark.sh           the mark: a hash over names and contents of the sources, the same on every machine
#          mark.sh --list    the files it covers
#          mark.sh --dirs    the folders and files to watch, relative to the repository (tools/release/engine-bundle.sh)
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/../../.."
dirs=(tools/m27/metal/runtime tools/m27/metal/air2spv tools/m27/metal/build-macos.sh tools/m27/virtio3d
	tools/m27/kext/AnathemaAccel tools/m27/kext/NVClean/tools/nvk/build.sh tools/m27/kext/NVClean/tools/nvk/debian.lock
	tools/m27/kext/NVClean/tools/nvk/patches)
for d in "${dirs[@]}"; do [ -e "$d" ] || { echo "mark.sh: no $d" >&2; exit 1; }; done
[ "${1:-}" != --dirs ] || { printf '%s\n' "${dirs[@]}"; exit 0; }
# only kinds of files that are sources: AnathemaAccel is built in its own folder. No git: helpers get the files without it.
list=$(find "${dirs[@]}" -name '*.kext' -prune -o -type f \( -name '*.c' -o -name '*.cpp' -o -name '*.m' -o -name '*.mm' -o -name '*.h' \
	-o -name '*.comp' -o -name '*.vert' -o -name '*.frag' -o -name '*.patch' -o -name '*.sh' -o -name '*.lock' -o -name Info.plist -o -name 'net.summyt.*.plist' -o -name pipelines.txt \) \
	! -path tools/m27/kext/AnathemaAccel/test.cpp -print | sort)
[ "${1:-}" != --list ] || { printf '%s\n' "$list"; exit 0; }
sum() { if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1; }
# a build for tests or for recording (build-macos.sh) is another build: nobody's kext or list fits it by accident
{ while IFS= read -r f; do printf '%s %s\n' "$(sum <"$f")" "$f"; done <<<"$list"; printf '%s' "${SHARED_TEST:+SHARED_TEST}${RECORD:+RECORD}"; } | sum | cut -c1-16
