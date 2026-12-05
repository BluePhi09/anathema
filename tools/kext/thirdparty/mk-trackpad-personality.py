#!/usr/bin/env python3
"""Codeless kext with only the AppleTopCaseDriverV2 personalities that match VoodooInput's
simulator/actuator device (VendorID 0x5ac, ProductID 641). The full Info.plist (1.4 MB) does not fit
the plist reserve of an anathema-kc collection.  usage: mk-trackpad-personality.py KDK_EXTENSIONS OUT_EXT_DIR"""
import plistlib, sys, pathlib
src = pathlib.Path(sys.argv[1]) / "AppleTopCase.kext/Contents/PlugIns/AppleTopCaseDriverV2.kext/Contents/Info.plist"
all_p = plistlib.load(open(src, "rb"))["IOKitPersonalities"]
names = ["Mac SPI MT - TopCase - 641", "Actuator Event Driver - TopCase - 641"]
info = {
    "CFBundleIdentifier": "com.anathema.kext.trackpad-personality",
    "CFBundleName": "AnathemaTrackpadPersonality", "CFBundlePackageType": "KEXT",
    "CFBundleVersion": "1.0", "CFBundleShortVersionString": "1.0", "CFBundleInfoDictionaryVersion": "6.0",
    "OSBundleRequired": "Root",
    "OSBundleLibraries": {"com.apple.driver.AppleTopCaseHIDEventDriver": "1.0", "com.apple.driver.AppleActuatorDriver": "1.0"},
    "IOKitPersonalities": {n: all_p[n] for n in names},  # KeyError = KDK changed, look again
}
out = pathlib.Path(sys.argv[2]) / "AnathemaTrackpadPersonality.kext/Contents"
out.mkdir(parents=True, exist_ok=True)
plistlib.dump(info, open(out / "Info.plist", "wb"))
print(out / "Info.plist", (out / "Info.plist").stat().st_size, "bytes")
