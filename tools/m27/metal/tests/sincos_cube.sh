#!/bin/bash
# SPDX-License-Identifier: MIT
# sincos_cube.sh AIR2SPV: sincos is a sine and a stored cosine, and a write to a cube takes (x, y, face). Needs llvm-as
# and the SPIR-V tools. Calls of sincos with other arguments are refused with a message.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd) t=$(mktemp -d); tr=$1; trap 'rm -rf "$t"' EXIT
llvm-as "$here/sincos_cube.ll" -o "$t/k.air"
"$1" "$t/k.air" k -o "$t/k.spv"
spirv-val --target-env vulkan1.3 "$t/k.spv"; spirv-dis --no-color "$t/k.spv" > "$t/k.txt"
grep -qE 'OpExtInst %float %[0-9]+ Sin ' "$t/k.txt"
grep -qE 'OpExtInst %float %[0-9]+ Cos ' "$t/k.txt"
grep -qE 'OpCompositeConstruct %v3uint ' "$t/k.txt"
refused() { # NAME SED-EXPRESSION: the kernel with that change ends with status 1 and a message that names sincos
	sed "$2" "$here/sincos_cube.ll" > "$t/$1.ll"
	if cmp -s "$here/sincos_cube.ll" "$t/$1.ll"; then echo "$1: nothing changed"; exit 1; fi
	llvm-as "$t/$1.ll" -o "$t/$1.air"
	local rc=0
	"$tr" "$t/$1.air" k -o "$t/$1.spv" 2> "$t/$1.txt" || rc=$?
	if [ $rc != 1 ] || ! grep -q '^air2spv: k: .*sincos' "$t/$1.txt"; then echo "$1: status $rc"; head -5 "$t/$1.txt"; exit 1; fi
}
refused callee 's/float %x, ptr %c)/float %x, ptr @air.fast_sincos.f32)/'
refused integer 's/float %x, ptr %c)/float %x, i32 %face)/; s/sincos.f32(float, ptr)/sincos.f32(float, i32)/'
echo "sincos and cube writes: ok"
