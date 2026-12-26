#!/bin/sh
# Builds ../pipeline/guest/libIconQueue.dylib from iconqueue.c and symbols.c with clang and ld64.lld; no SDK, no Mac.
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
"${CC:-clang}" -target x86_64-apple-macos27.0 -Os -Wall -Werror -fvisibility=hidden -ffreestanding -c symbols.c -o "$tmp/s"
"${LD64_LLD:-ld64.lld}" -arch x86_64 -platform_version macos 27.0 27.0 -dylib -adhoc_codesign -install_name /usr/lib/libIconQueue.dylib -compatibility_version 1 -current_version 1 \
	-o "$tmp/libIconQueue.dylib" "$tmp/o" "$tmp/s" $EXTRA -reexport_library libSystem.tbd
# A second libSystem.tbd in $EXTRA, linked as a plain library, makes the linker load libSystem without re-exporting it.
# The icon service would then find no libSystem function and there would be no icons at all. Anything else we export would hide the real one.
cmds=$("${OBJDUMP:-llvm-objdump}" --macho -p "$tmp/libIconQueue.dylib")
printf '%s\n' "$cmds" | awk '$1 == "cmd" { re = $2 == "LC_REEXPORT_DYLIB" } re && $1 == "name" && $2 == "/usr/lib/libSystem.B.dylib" { ok = 1 } END { exit !ok }' ||
	{ echo "build.sh: the library does not re-export libSystem" >&2; exit 1; }
syms=$("${NM:-llvm-nm}" -gU "$tmp/libIconQueue.dylib")
syms=$(printf '%s\n' "$syms" | awk 'NF { print $NF }' | sort | tr '\n' ' ')
[ "$syms" = "_dispatch_sync _os_transaction_create " ] || { echo "build.sh: the library exports $syms" >&2; exit 1; }
if [ "$1" = --check ]; then
	cmp "$tmp/libIconQueue.dylib" "$out" && echo "libIconQueue.dylib matches iconqueue.c"
else
	install -m 755 "$tmp/libIconQueue.dylib" "$out"
fi
