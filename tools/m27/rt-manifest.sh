#!/bin/bash
# Builds m27aot's runtime objects and pins them: tools/m27/rt-manifest.sh OUTDIR
# Writes OUTDIR/{*.o,rt.stamp,rt.manifest}; anathema-core refuses a runtime without that manifest (crates/anathema-core/src/rt.rs).
# On Linux with clang, rt/sdkfree and LLVM's libc++ headers (M27AOT_LIBCXX_INC, from tools/m27/aot/rt/sdkfree/fetch-libcxx.sh),
# on a Mac with Apple's SDK. Where it is built is not what counts: `m27aot --check-rt-release` looks at the objects (symbols,
# stack probes, unwind frames, paths), and a second build must give the same bytes.
set -euo pipefail
# what this builds may run on another PC: never FMA3, whatever the environment says
export M27AOT_X86_FMA=0
if [ "$(uname -s)" != Darwin ]; then
	[ -f "${M27AOT_LIBCXX_INC:-}/__config_site" ] || { echo "rt-manifest.sh: set M27AOT_LIBCXX_INC to LLVM's libc++ headers (tools/m27/aot/rt/sdkfree/fetch-libcxx.sh DIR): without them the C++ part would be missing" >&2; exit 1; }
fi
out=${1:?usage: rt-manifest.sh OUTDIR}
case $out in /*) ;; *) out=$PWD/$out;; esac
root=$(cd "$(dirname "$0")/../.." && pwd)
commit=$(git -C "$root" rev-parse HEAD)
if [ -n "$(git -C "$root" status --porcelain -- tools/m27/aot)" ]; then
	echo "tools/m27/aot has uncommitted changes: the manifest would pin a commit that does not match" >&2
	exit 1
fi
(cd "$root/tools/m27/aot" && cargo build --release --locked 2>/dev/null || cargo build --release)
[ ! -e "$out" ] || { echo "$out exists: name a new folder" >&2; exit 1; }
# cargo puts the program where CARGO_TARGET_DIR says: the one in the tree may be an old one that lacks a file of today's runtime
target=${CARGO_TARGET_DIR:-$root/tools/m27/aot/target}
tool=$target/release/m27aot
"$tool" --build-rt "$out"
"$tool" --rt-same "$out" || { echo "no manifest" >&2; exit 1; }
files=(aot_rt.c.o aot_abi.c.o aot_eh.c.o aot_x86.s.o aot_cxx.cpp.o aot_swlayout.c.o aot_swhook.c.o aot_addm.c.o aot_spatial.s.o rt.stamp)
for f in "${files[@]}"; do [ -s "$out/$f" ] || { echo "$out/$f was not built: no manifest" >&2; exit 1; }; done
"$tool" --check-rt-release "$out" >&2 || { echo "no manifest" >&2; exit 1; }
sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
{
	echo "format 2"
	# for people only: nothing is decided by it
	echo "# compiler: $("${M27AOT_CC:-clang}" --version | head -1)"
	echo "commit $commit"
	for f in "${files[@]}"; do echo "sha256 $(sum "$out/$f") $f"; done
} >"$out/rt.manifest"
echo "pinned $out at $commit"
