#!/bin/bash
# usage: XNU=/path/to/xnu tools/kext/AnathemaVoodooInputKick/build.sh
exec "$(dirname "$0")/../build.sh" "$(dirname "$0")"
