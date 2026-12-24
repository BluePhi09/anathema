#!/bin/bash
# build.sh OUT: anathema-brightness for x86_64 macOS, on Linux with LLVM clang and ld64.lld. SDK: a full MacOSX.sdk
set -euo pipefail
cd "$(dirname "$0")"; out=$1; mkdir -p "$out"
clang --target=x86_64-apple-macos15 -isysroot "$SDK" -O2 -Wall -c anathema-brightness.c -o "$out/anathema-brightness.o"
ld64.lld -arch x86_64 -platform_version macos 15.0 27.2 -syslibroot "$SDK" -adhoc_codesign -F"$SDK/System/Library/PrivateFrameworks" \
	-lSystem -framework CoreFoundation -framework CoreGraphics -framework IOKit -framework DisplayServices "$out/anathema-brightness.o" -o "$out/anathema-brightness"
rm "$out/anathema-brightness.o"
