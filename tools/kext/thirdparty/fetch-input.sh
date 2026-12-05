#!/bin/bash
# Downloads the open-source PS/2 and I2C-HID input kexts (pinned release, checked sha256) into OUT and prints the
# anathema-kc arguments that add them to a collection. Nothing here is committed: the binaries stay in OUT.
#   VoodooPS2Controller 2.3.7 (acidanthera, APSL 2.0): PS/2 keyboard, mouse, touchpad; bundles VoodooInput
#   VoodooI2C 2.9.1 (VoodooI2C, GPL-3.0): DesignWare I2C incl. AMD (AMDI0010), VoodooGPIO incl. AMD (AMDI0030),
#   VoodooI2CHID for PNP0C50 HID-over-I2C touchpads; bundles VoodooInput
# Neither needs Lilu.
# usage: tools/kext/thirdparty/fetch-input.sh OUT [RELEASE|DEBUG]
#   then: anathema-kc ... --ext OUT/ext-VARIANT ...the usual --ext folders... $(cat OUT/kc-args-VARIANT)
set -euo pipefail
[ $# -ge 1 ] || { echo "usage: $0 OUT [RELEASE|DEBUG]" >&2; exit 2; }
out=$1 variant=${2:-RELEASE}
case $variant in RELEASE|DEBUG) ;; *) echo "variant must be RELEASE or DEBUG" >&2; exit 2 ;; esac

ps2=https://github.com/acidanthera/VoodooPS2/releases/download/2.3.7/VoodooPS2Controller-2.3.7-$variant.zip
i2c=https://github.com/VoodooI2C/VoodooI2C/releases/download/v2.9.1/VoodooI2C-2.9.1-$variant.zip
declare -A sum=(
  [VoodooPS2Controller-2.3.7-RELEASE.zip]=d5483298736ba4b3b82c7203d9a46968c668fb7af732b8b22c2096deb0acf83f
  [VoodooPS2Controller-2.3.7-DEBUG.zip]=634814848a9e05bf1d9c10d106977a849393c37e80c2f8beb81ade0691bc803c
  [VoodooI2C-2.9.1-RELEASE.zip]=368e5eb60794583c340764813bd7e8244e94d3d3c06ea5b67034addd539487f4
  [VoodooI2C-2.9.1-DEBUG.zip]=4f050e48eb2444c31cb3c27a7180b4b3fea250f19a5b6cdcac4579004754fc64
)

mkdir -p "$out/zip"
ext=$out/ext-$variant
rm -rf "$ext" "$out/unpack-$variant" && mkdir -p "$ext" "$out/unpack-$variant"
for url in "$ps2" "$i2c"; do
  zip=$out/zip/${url##*/}
  [ -f "$zip" ] || curl -fsSL -o "$zip" "$url"
  echo "${sum[${url##*/}]}  $zip" | sha256sum -c --quiet
  bsdtar -xf "$zip" -C "$out/unpack-$variant"
done
# only the bundles we link; the zips also hold dSYMs and other touchpad drivers (ELAN, Synaptics, Atmel, FTE)
for k in VoodooPS2Controller.kext VoodooI2C.kext VoodooI2CHID.kext; do cp -a "$out/unpack-$variant/$k" "$ext/"; done
rm -rf "$out/unpack-$variant"

# roots: what no other kext pulls in through OSBundleLibraries; --patch-vtables: every kext from these zips,
# they are built against older IOHIDFamily headers (see docs/input-devices.md)
roots=(as.acidanthera.voodoo.driver.PS2Controller as.acidanthera.voodoo.driver.PS2Keyboard
       as.acidanthera.voodoo.driver.PS2Mouse as.acidanthera.voodoo.driver.PS2Trackpad me.kishorprins.VoodooInput
       com.alexandred.VoodooI2C com.alexandred.VoodooI2CHID)
patch=("${roots[@]}" com.alexandred.VoodooI2CServices org.coolstar.VoodooGPIO)
{ printf -- '--patch-vtables %s ' "${patch[@]}"; printf '%s ' "${roots[@]}"; echo; } > "$out/kc-args-$variant"
echo "kexts in $ext"
echo "anathema-kc args in $out/kc-args-$variant: $(cat "$out/kc-args-$variant")"
