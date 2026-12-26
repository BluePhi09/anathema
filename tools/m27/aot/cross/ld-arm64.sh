#!/bin/bash
# cargo's linker for aarch64-apple-darwin on Linux: ld64.lld with the stubs arm64-programs.sh wrote (ANATHEMA_STUBS).
# ANATHEMA_LOOKUP=1: `-undefined dynamic_lookup`, the first pass that lists the imports.
args=()
for a in "$@"; do case $a in -fuse-ld=* | -nodefaultlibs | -m64) ;; *) args+=("$a") ;; esac; done
[ -z "${ANATHEMA_LOOKUP:-}" ] || args+=(-undefined dynamic_lookup)
exec ld64.lld -L"$ANATHEMA_STUBS" -F"$ANATHEMA_STUBS" "${args[@]}"
