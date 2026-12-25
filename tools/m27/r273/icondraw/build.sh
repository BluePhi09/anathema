#!/bin/sh
# build.sh LIB.a [--check]: ../pipeline/guest/libIconQueue.dylib with our drawing linked in, through ../iconqueue/build.sh; needs clang and ld64.lld, no SDK.
# Without our drawing: run ../iconqueue/build.sh alone, it makes the library with the queue only.
# LIB.a is crates/anathema-iconservice for x86 macOS: RUSTFLAGS="--remap-path-prefix $HOME=/build --remap-path-prefix $PWD=/build" cargo build --release --config 'profile.release.panic="unwind"' --target x86_64-apple-darwin -p anathema-iconservice
# (the workspace's release builds abort at a panic, that would end the icon service: icon_draw is missing in such a library)
# icondraw.o is icondraw.m, made where Apple's headers are: clang -arch x86_64 -mmacosx-version-min=27.0 -O2 -Wall -fobjc-arc -fvisibility=hidden -c tools/m27/r273/icondraw/icondraw.m -o icondraw.o
set -e
[ -f "$1" ] || { echo "build.sh: which libanathema_iconservice.a?" >&2; exit 1; }
lib=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")"
here=$(pwd)
# $EXTRA is split at spaces
case "$here$lib" in *" "*) echo "build.sh: no spaces in the paths, please" >&2; exit 1;; esac
# libSystem.tbd (what our part needs of it) is re-exported here too: as a plain library it would take the re-export away from the whole
EXTRA="$here/icondraw.o -load_hidden $lib -dead_strip -S -x $here/libobjc.tbd $here/Foundation.tbd $here/CoreFoundation.tbd $here/CoreGraphics.tbd -reexport_library $here/libSystem.tbd"
export EXTRA
sh ../iconqueue/build.sh $2
# this answer to a panic is only in a library that unwinds
grep -a -q "the drawing gave up" ../pipeline/guest/libIconQueue.dylib || { echo "build.sh: a panic in this library would end the icon service" >&2; exit 1; }
