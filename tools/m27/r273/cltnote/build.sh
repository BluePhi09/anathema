#!/bin/sh
# Builds ../pipeline/guest/anathema-cltnote from cltnote.c with clang and ld64.lld; no SDK, no Mac.
# build.sh --check builds it aside and compares (compiled code, so a match depends on the clang version: 23).
set -e
cd "$(dirname "$0")"
out=../pipeline/guest/anathema-cltnote
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
"${CC:-clang}" -target x86_64-apple-macos15 -Os -Wall -Werror -c cltnote.c -o "$tmp/cltnote.o"
"${LD64_LLD:-ld64.lld}" -arch x86_64 -platform_version macos 15.0 15.0 -adhoc_codesign -o "$tmp/anathema-cltnote" "$tmp/cltnote.o" *.tbd
if [ "$1" = --check ]; then
	cmp "$tmp/anathema-cltnote" "$out" && echo "anathema-cltnote matches cltnote.c"
else
	install -m 755 "$tmp/anathema-cltnote" "$out"
fi
