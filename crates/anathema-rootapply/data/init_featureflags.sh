#!/bin/sh
/usr/libexec/init_featureflags.real "$@"
echo "m27: init_featureflags exited $? (ignored)" > /dev/console
/usr/bin/timeout -k 5 30 /Library/Anathema/anathema-datavol early
exit 0
