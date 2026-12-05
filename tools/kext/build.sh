#!/bin/bash
# builds the kext in DIR (its .c and .cpp files and Info.plist) into DIR/build/NAME.kext with clang and
# anathema-mkkext, without macOS or Apple's SDK. XNU is an xnu source tree (apple-oss-distributions/xnu).
# KEXT_SRCS: more source files, KEXT_OBJS: objects built elsewhere (a Rust driver), KEXT_CFLAGS: compiler flags.
# usage: XNU=/path/to/xnu tools/kext/build.sh DIR
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: XNU=/path/to/xnu $0 DIR" >&2; exit 2; }
: "${XNU:?set XNU to an xnu source tree}"
dir=$(cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
name=$(basename "$dir")
out=$dir/build
rm -rf "$out" && mkdir -p "$out/$name.kext/Contents/MacOS"

# libsa last: it supplies string.h, and its machine/ headers must not shadow bsd's
inc=(-I"$here/include" -I"$XNU/EXTERNAL_HEADERS" -I"$XNU/bsd" -I"$XNU/osfmk" -I"$XNU/libkern" -I"$XNU/iokit"
     -I"$XNU/pexpert" -I"$XNU/osfmk/libsa")
cflags=(-target x86_64-apple-macos12 -mkernel -nostdinc -fno-builtin -fno-common -fno-asynchronous-unwind-tables
        -DKERNEL -DAPPLE -DNeXT -O2 -Wall "${inc[@]}" ${KEXT_CFLAGS:-})
# static destructors go to __mod_term_func, as Apple's toolchain does for kexts, not through __cxa_atexit
cxxflags=(-fapple-kext -std=gnu++17 -fno-rtti -fno-exceptions -fno-use-cxa-atexit -mllvm -disable-atexit-based-global-dtor-lowering)

objs=()
for f in "$dir"/*.c "$dir"/*.cpp ${KEXT_SRCS:-}; do
  [ -e "$f" ] || continue
  o=$out/$(basename "$f").o
  case $f in
    *.c) clang "${cflags[@]}" -c "$f" -o "$o" ;;
    *) clang++ "${cflags[@]}" "${cxxflags[@]}" -c "$f" -o "$o" ;;
  esac
  objs+=("$o")
done
cargo run -q --manifest-path "$here/../../Cargo.toml" -p anathema-kc --bin anathema-mkkext -- \
  -o "$out/$name.kext/Contents/MacOS/$name" "${objs[@]}" ${KEXT_OBJS:-}
cp "$dir/Info.plist" "$out/$name.kext/Contents/"
echo "$out/$name.kext"
