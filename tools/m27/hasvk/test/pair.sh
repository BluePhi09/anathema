#!/bin/bash
# pair.sh OUTDIR [CC...]: builds pair; CC = compiler with its flags (default cc -O1 -g -w)
set -e
s=$(cd "$(dirname "$0")" && pwd); o=$1; shift; mkdir -p "$o"; : > "$o/pair.h"
for f in none.vert push.vert used.vert quarter.frag one.frag bda.vert; do
	glslangValidator -V --quiet --target-env vulkan1.3 --vn "${f/./_}" -o "$o/one.h" "$s/pair_$f"; grep -v pragma "$o/one.h" >> "$o/pair.h"
done
[ $# -gt 0 ] || set -- cc -O1 -g -w
"$@" -I"$o" -o "$o/pair" "$s/pair.c" ${LIBVK:--lvulkan}
