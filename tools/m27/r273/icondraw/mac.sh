#!/bin/sh
# mac.sh OUTDIR [cargo arguments]: the Mac's part of ../pipeline/guest/libIconQueue.dylib from this tree: OUTDIR/lib.a, icondraw.o and whole.o; build.sh links them.
# The only way to build them, for tests as for a release: with settings or crate versions of one's own the library that was tested isn't the one that ships.
# SYSROOT: a rust sysroot that has x86_64-apple-darwin's std, if the installed one has none. CFLAGS: test builds of the two objects only.
set -e
[ -n "$1" ] || { echo "mac.sh: where to?" >&2; exit 1; }
mkdir -p "$1"; out=$(cd "$1" && pwd); shift
cd "$(dirname "$0")/../../../.."
root=$(pwd); up=$(dirname "$root"); target=${CARGO_TARGET_DIR:-$root/target}; x=x86_64-apple-darwin
# unwinding, unlike the workspace: a panic would end the icon service
RUSTFLAGS="${SYSROOT:+--sysroot $SYSROOT }--remap-path-prefix $HOME=/build --remap-path-prefix $up=/build" cargo build --locked --release --config 'profile.release.panic="unwind"' --target $x -p anathema-iconservice "$@"
cp "$target/$x/release/libanathema_iconservice.a" "$out/lib.a"
for o in icondraw whole; do
	clang -arch x86_64 -mmacosx-version-min=27.0 -O2 -Wall -fobjc-arc -fvisibility=hidden $CFLAGS -c tools/m27/r273/icondraw/$o.m -o "$out/$o.o"
done
