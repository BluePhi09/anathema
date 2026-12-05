#!/bin/bash
# Builds the Rust driver for x86_64-anathema-kext and links it with the C++ services into AnathemaRustEdu.kext.
# usage: XNU=/path/to/xnu IOKIT_HEADERS=OUT/include tools/kext/AnathemaRustEdu/build.sh
#   IOKIT_HEADERS: what tools/kext/thirdparty/fetch-iokit-headers.sh printed
set -euo pipefail
: "${IOKIT_HEADERS:?set IOKIT_HEADERS to the include folder from thirdparty/fetch-iokit-headers.sh}"
here=$(cd "$(dirname "$0")" && pwd)
kext=$here/..
# build-std and a target file are unstable cargo features; RUSTC_BOOTSTRAP lets the pinned stable toolchain use them
(cd "$kext/rust" && RUSTC_BOOTSTRAP=1 cargo build -q --release -Z json-target-spec \
  -Z build-std=core,alloc,compiler_builtins --target x86_64-anathema-kext.json -p anathema-rust-edu)
lib=$kext/rust/target/x86_64-anathema-kext/release/libanathema_rust_edu.a
objs=$kext/rust/target/x86_64-anathema-kext/release/objs
rm -rf "$objs" && mkdir -p "$objs" && (cd "$objs" && llvm-ar x "$lib")
KEXT_SRCS="$kext/services/aks.cpp $kext/services/AnathemaRustEthernet.cpp" KEXT_OBJS="$(echo "$objs"/*.o)" \
  KEXT_CFLAGS="-I$IOKIT_HEADERS -I$kext/services -Wno-deprecated-declarations -Wno-inconsistent-missing-override ${KEXT_CFLAGS:-}" exec "$kext/build.sh" "$here"
