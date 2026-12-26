#!/bin/bash
# cargo's linker for aarch64-apple-darwin on Linux: ld64.lld with the stubs arm64-programs.sh wrote (ANATHEMA_STUBS).
# (rustc tells from the name "ld" that it can speak ld64 to it.) ANATHEMA_LOOKUP=1: `-undefined dynamic_lookup`, the first pass that lists the imports.
# 26.5 is the SDK version the Mac wrote into these programs: macOS picks old or new behaviour by it.
args=(); n=-1
for a in "$@"; do
	[ "$a" != -platform_version ] || n=0
	[ $n -lt 0 ] || { [ $n != 3 ] || a=26.5; n=$((n + 1)); }
	case $a in -fuse-ld=* | -nodefaultlibs | -m64) ;; *) args+=("$a") ;; esac
done
[ -z "${ANATHEMA_LOOKUP:-}" ] || args+=(-undefined dynamic_lookup)
# -S: no debug map. It names the target folder, and the program's UUID is a hash over it: another folder, other bytes.
exec ld64.lld -S -L"$ANATHEMA_STUBS" -F"$ANATHEMA_STUBS" "${args[@]}"
