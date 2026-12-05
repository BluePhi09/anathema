#!/usr/bin/env bash
# Build an xkc.bin with the base desktop kexts plus USB networking roots
# (tools/kc-roots-net.txt), omitting Dont_Steal_Mac_OS_X by default so
# AnathemaSMC can be used without Apple OSK keys.
#
# Usage:
#   KDK25=/path/to/25G342 KDK26=/path/to/26B131 KC=/path/to/anathema-kc \
#     tools/mkkc-net.sh OUT [--ext DIR ROOT_ID]...
#
# Optional env vars:
#   ROOTS        base roots file (default: tools/kc-roots.txt)
#   NET_ROOTS    USB network roots file (default: tools/kc-roots-net.txt)
#   DROP_NVME=1  exclude IONVMeFamily (keeps macOS off internal NVMe disks)
#   KEEP_DSMOS=1 keep com.apple.Dont_Steal_Mac_OS_X (requires real/emulated OSK)
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
REPO_DIR=$(cd "$SCRIPT_DIR/.." && pwd)

KC=${KC:-$REPO_DIR/target/debug/anathema-kc}
KDK25=${KDK25:?set KDK25 to the macOS 26 KDK root (containing System/Library/Extensions)}
KDK26=${KDK26:?set KDK26 to the macOS 27 KDK root (containing System/Library/Kernels/kernel)}
ROOTS=${ROOTS:-$SCRIPT_DIR/kc-roots.txt}
NET_ROOTS=${NET_ROOTS:-$SCRIPT_DIR/kc-roots-net.txt}

[ $# -ge 1 ] || { echo "usage: $0 OUT [--ext DIR ROOT_ID]..." >&2; exit 2; }
out=$1; shift

pre=(); extra=()
while [ $# -gt 0 ]; do
  [ "$1" = "--ext" ] && [ $# -ge 3 ] || { echo "expected: --ext DIR ROOT_ID" >&2; exit 2; }
  pre+=(--ext "$2")
  extra+=("$3")
  shift 3
done

filter_args=(-v -e '^#' -e '^[[:space:]]*$')
[ "${KEEP_DSMOS:-0}" = "1" ] || filter_args+=(-e '^com\.apple\.Dont_Steal_Mac_OS_X$')
[ "${DROP_NVME:-0}" = "1" ] && filter_args+=(-e '^com\.apple\.iokit\.IONVMeFamily$')

mapfile -t base_roots < <(grep "${filter_args[@]}" "$ROOTS")
mapfile -t net_roots  < <(grep -v -e '^#' -e '^[[:space:]]*$' "$NET_ROOTS")

exec "$KC" --kernel "$KDK26/System/Library/Kernels/kernel" "${pre[@]}" \
  --ext "$KDK25/System/Library/Extensions" --ext "$KDK26/System/Library/Extensions" \
  --prefer-last com.apple.kec.corecrypto --prefer-last com.apple.kec.Compression --prefer-last com.apple.kec.pthread \
  --prefer-last com.apple.kec.Libm --prefer-last com.apple.kec.AppleEncryptedArchive --prefer-last com.apple.kec.XrtHostedXnu \
  --prefer-last com.apple.security.AppleImage4 \
  --strip com.apple.security.AppleImage4:AppleSecurityExtension --strip com.apple.kext.CoreTrust:AppleSecurityExtension \
  --drop-personality com.apple.iokit.IOUSBHostFamily:AppleUSBHostResourcesTypeC \
  --drop-personality com.apple.iokit.IOUSBHostFamily:AppleUSBHostResourcesTypeCBPC \
  --drop-personality com.apple.driver.AppleBusPowerController:AppleBusPowerController \
  --codeless com.apple.driver.AppleMobileFileIntegrity \
  --base 0xffffff8002000000 --out "$out" \
  com.apple.driver.AppleACPIPlatform com.apple.kec.corecrypto com.apple.kec.AppleEncryptedArchive \
  com.apple.kec.XrtHostedXnu com.apple.kec.Libm com.apple.kec.Compression com.apple.kec.pthread \
  com.apple.security.AppleImage4 com.apple.kext.CoreTrust \
  "${base_roots[@]}" "${net_roots[@]}" "${extra[@]}"
