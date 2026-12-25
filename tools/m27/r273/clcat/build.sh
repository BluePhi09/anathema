#!/bin/sh
# Builds ../pipeline/guest/libxldcpuengine.dylib from clcat.c with clang and ld64.lld; no SDK, no Mac.
# build.sh --check builds it aside and compares (compiled code, so a match depends on the clang version: 23).
set -e
cd "$(dirname "$0")"
out=../pipeline/guest/libxldcpuengine.dylib
name=/System/iOSSupport/System/Library/Frameworks/OpenCL.framework/Libraries/libxldcpuengine.dylib
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
"${CC:-clang}" -target x86_64-apple-ios17.0-macabi -Os -Wall -Werror -c clcat.c -o "$tmp/clcat.o"
"${LD64_LLD:-ld64.lld}" -arch x86_64 -platform_version mac-catalyst 17.0 17.0 -dylib -adhoc_codesign -install_name "$name" \
	-o "$tmp/libxldcpuengine.dylib" "$tmp/clcat.o" -reexport_library engine.tbd
if [ "$1" = --check ]; then
	cmp "$tmp/libxldcpuengine.dylib" "$out" && echo "libxldcpuengine.dylib matches clcat.c"
else
	install -m 755 "$tmp/libxldcpuengine.dylib" "$out"
fi
