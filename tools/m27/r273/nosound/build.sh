#!/bin/sh
# Builds ../pipeline/guest/anathema-nosound (the audio plug-in's program) and anathema-nosoundd (its watcher) with clang and ld64.lld; no SDK, no Mac.
# build.sh --check builds them aside and compares (compiled code, so a match depends on the clang version: 23).
# build.sh --sdk (on a Mac): both files with hal.h and with Apple's own headers must give the same code but for names.
set -e
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cc() { "${CC:-clang}" -target x86_64-apple-macos15 -fblocks -fvisibility=hidden -Os -Wall -Werror -Wno-multichar -Wno-four-char-constants "$@"; }
if [ "$1" = --sdk ]; then
	for f in nosound nosoundd; do
		cc -S -o "$tmp/a.s" $f.c
		cc -DSDK -isysroot "$(xcrun --show-sdk-path)" -S -o "$tmp/b.s" $f.c
		# names that differ without a difference in the code: the SDK's version, syslog's variant, a struct's name in a block's type string,
		# NULL written as kCFAllocatorSystemDefault
		for x in a b; do sed -e '/\.build_version/d' -e 's/_syslog\$DARWIN_EXTSN/_syslog/' -e 's/{AudioObjectPropertyAddress=/{?=/' -e '/_kCFAllocatorSystemDefault@GOTPCREL/,/movq/d' -e '/xorl	%edi, %edi/d' "$tmp/$x.s" > "$tmp/$x"; done
		diff "$tmp/a" "$tmp/b" && echo "$f: hal.h agrees with the SDK"
	done
	exit
fi
ld() { "${LD64_LLD:-ld64.lld}" -arch x86_64 -platform_version macos 15.0 15.0 -adhoc_codesign "$@" CoreFoundation.tbd libs.tbd; }
cc -c nosound.c -o "$tmp/p.o"; cc -c nosoundd.c -o "$tmp/d.o"
ld -bundle -o "$tmp/anathema-nosound" "$tmp/p.o"
ld -o "$tmp/anathema-nosoundd" "$tmp/d.o" CoreAudio.tbd
for f in anathema-nosound anathema-nosoundd; do
	out=../pipeline/guest/$f
	if [ "$1" = --check ]; then cmp "$tmp/$f" "$out" && echo "$f matches its source"
	else install -m 755 "$tmp/$f" "$out"; fi
done
