#!/bin/bash
# Fetches the open-source headers of IOPCIFamily and IONetworkingFamily (APSL 2.0, pinned commits) and lays them
# out as OUT/include/IOKit/{pci,network}/*.h for kexts that talk to a PCI device or publish a network interface.
# Nothing here is committed: the headers stay in OUT.
# usage: tools/kext/thirdparty/fetch-iokit-headers.sh OUT
#   then: KEXT_CFLAGS=-IOUT/include tools/kext/build.sh DIR
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: $0 OUT" >&2; exit 2; }
out=$1
fetch() { # repo tag commit
  local d=$out/src/$1
  [ -d "$d" ] || git clone -q --depth 1 -b "$2" "https://github.com/apple-oss-distributions/$1" "$d" 2>/dev/null
  [ "$(git -C "$d" rev-parse HEAD)" = "$3" ] || { echo "$1: not at $3" >&2; exit 1; }
}
fetch IOPCIFamily IOPCIFamily-726.100.6 503b7da7c8d67bc2dedecd83dd07b72f4644ec4b
fetch IONetworkingFamily IONetworkingFamily-188 bb910e2b458939f6b1f53c0fa6907f258b431ea4
rm -rf "$out/include" && mkdir -p "$out/include/IOKit/pci" "$out/include/IOKit/network"
cp "$out"/src/IOPCIFamily/IOKit/pci/*.h "$out/include/IOKit/pci/"
cp "$out"/src/IONetworkingFamily/*.h "$out/include/IOKit/network/"
echo "$out/include"
