#!/bin/bash
# films-callback.sh films.o: the library callback in films.m runs with the ObjC runtime's lock held: no call into the runtime there
set -euo pipefail
code=$(llvm-objdump -dr --disassemble-symbols=_loaded "$1")
grep -q '_dispatch_async_f\|_async' <<<"$code" || { echo "FAIL: _loaded not found or schedules nothing"; exit 1; }
if grep -E '_objc_|objc_msgSend|OBJC_' <<<"$code"; then echo "FAIL: a call into the runtime in _loaded"; exit 1; fi
echo "ok: _loaded calls no runtime function"
