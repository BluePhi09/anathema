#!/bin/bash
# Layout/constant check of rt/sdkfree. check.c and check_cxx.cpp are compiled against the SDK (on a Mac, or on Linux
# with SDKROOT=<a MacOSX.sdk>: this proves the expected numbers) and against rt/sdkfree (this proves the headers; the numbers don't change, so on Linux that is enough).
# check_cxx.cpp also needs LLVM libc++ headers for the sdkfree run: M27AOT_LIBCXX_INC (rt/sdkfree/fetch-libcxx.sh).
set -e
D=$(cd "$(dirname "$0")" && pwd)
RI=$(clang -print-resource-dir)/include
T=(-target x86_64-apple-macos14.0 -fsyntax-only)
mac=; [ "$(uname -s)" != Darwin ] || mac=1
S=(); X=(); [ -n "$mac" ] || [ -z "$SDKROOT" ] || { mac=1; S=(-isysroot "$SDKROOT"); X=(-nostdinc++ -isystem "$SDKROOT/usr/include/c++/v1"); }
[ -z "$mac" ] || { clang "${T[@]}" "${S[@]}" "$D/check.c"; echo "check.c: SDK ok"; }
clang "${T[@]}" -nostdinc -isystem "$RI" -isystem "$D" "$D/check.c"; echo "check.c: sdkfree ok"
[ -z "$mac" ] || { clang++ "${T[@]}" "${S[@]}" "${X[@]}" -std=c++17 "$D/check_cxx.cpp"; echo "check_cxx.cpp: SDK ok"; }
if [ -n "$M27AOT_LIBCXX_INC" ]; then
	clang++ "${T[@]}" -std=c++17 -nostdinc -nostdinc++ -isystem "$M27AOT_LIBCXX_INC" -isystem "$RI" -isystem "$D" "$D/check_cxx.cpp"; echo "check_cxx.cpp: sdkfree ok"
fi
