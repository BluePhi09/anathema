#!/bin/sh
# Builds ../pipeline/guest/libIconQueue.dylib from iconqueue.c with clang and ld64.lld; no SDK, no Mac.
# build.sh --check builds it aside and compares (compiled code, so a match depends on the clang version: 23).
# $EXTRA goes to the linker as it is: objects, libraries and .tbd files that are linked in as well.
# build.sh --test runs the gate's test on this computer; build.sh --lab OUT is the library with switches and a line for every drawing.
set -e
cd "$(dirname "$0")"
out=../pipeline/guest/libIconQueue.dylib
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [ "$1" = --test ]; then
	"${CC:-clang}" -O1 -g -Wall -Werror -pthread gate_test.c -o "$tmp/t"
	exec timeout 20 "$tmp/t"
fi
[ "$1" = --lab ] && lab=-DTEST && out=$2
"${CC:-clang}" -target x86_64-apple-macos27.0 -Os -Wall -Werror -fvisibility=hidden -ffreestanding $lab -c iconqueue.c -o "$tmp/o"
"${LD64_LLD:-ld64.lld}" -arch x86_64 -platform_version macos 27.0 27.0 -dylib -adhoc_codesign -install_name /usr/lib/libIconQueue.dylib -compatibility_version 1 -current_version 1 \
	-o "$tmp/libIconQueue.dylib" "$tmp/o" $EXTRA -reexport_library libSystem.tbd
if [ "$1" = --check ]; then
	cmp "$tmp/libIconQueue.dylib" "$out" && echo "libIconQueue.dylib matches iconqueue.c"
else
	install -m 755 "$tmp/libIconQueue.dylib" "$out"
fi
