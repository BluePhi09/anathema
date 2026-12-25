#!/bin/bash
# locmap.sh OUTDIR [CC...]: builds locmap; CC = compiler with its flags (default cc -O1 -g -w)
set -e
s=$(cd "$(dirname "$0")" && pwd); o=$1; shift; mkdir -p "$o"; : > "$o/locmap.h"
for f in vert frag; do glslangValidator -V --quiet --target-env vulkan1.3 --vn "sh_$f" -o "$o/one.h" "$s/locmap.$f"; grep -v pragma "$o/one.h" >> "$o/locmap.h"; done
[ $# -gt 0 ] || set -- cc -O1 -g -w
"$@" -I"$o" -o "$o/locmap" "$s/locmap.c" ${LIBVK:--lvulkan}
