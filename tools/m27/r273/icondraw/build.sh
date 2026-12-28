#!/bin/sh
# build.sh LIB.a [--check]: ../pipeline/guest/libIconQueue.dylib with our drawing linked in, through ../iconqueue/build.sh; needs clang and ld64.lld, no SDK.
# build.sh - [--check]: without our drawing, the queue and whole.m only. ../iconqueue/build.sh alone makes the library with the queue only.
# LIB.a is crates/anathema-iconservice for x86 macOS, icondraw.o and whole.o are icondraw.m and whole.m made where Apple's headers are: all three come from mac.sh, with this tree's release settings and lock file
# (the workspace's release builds abort at a panic, that would end the icon service: icon_draw is missing in such a library, mac.sh turns that off)
# The library in the repository was linked from a libanathema_iconservice.a that mac.sh made on a Mac. The same steps with cargo on Linux (--target x86_64-apple-darwin,
# mac.sh's settings) give a library of the same size with the same section sizes but another order inside, so --check fails there. That one has not been run in macOS.
set -e
[ "$1" = - ] || [ -f "$1" ] || { echo "build.sh: which libanathema_iconservice.a?" >&2; exit 1; }
lib=-; [ "$1" = - ] || lib=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")"
here=$(pwd)
# $EXTRA is split at spaces
case "$here$lib" in *" "*) echo "build.sh: no spaces in the paths, please" >&2; exit 1;; esac
# libSystem.tbd (what our part needs of it) is re-exported here too: as a plain library it would take the re-export away from the whole
ours="$here/icondraw.o -load_hidden $lib"; [ "$lib" != - ] || ours=
# whole.o and icondraw.o are independent of each other: either one works without the other
EXTRA="$here/whole.o $ours -dead_strip -S -x $here/libobjc.tbd $here/Foundation.tbd $here/CoreFoundation.tbd $here/CoreGraphics.tbd -reexport_library $here/libSystem.tbd"
export EXTRA
sh ../iconqueue/build.sh $2
# this answer to a panic is only in a library that unwinds
[ "$lib" = - ] || grep -a -q "the drawing gave up" ../pipeline/guest/libIconQueue.dylib || { echo "build.sh: a panic in this library would end the icon service" >&2; exit 1; }
