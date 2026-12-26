#!/bin/sh
/usr/libexec/init_featureflags.real "$@"
echo "m27: init_featureflags exited $? (ignored)" > /dev/console
/usr/bin/timeout -k 5 30 /Library/Anathema/anathema-datavol early
r=/private/var/db/anathema-migration.reserve
[ -e $r ] || /usr/bin/head -c 16777216 /dev/zero > $r || /bin/rm -f $r
for f in /Library/SystemMigration/Queue/In-Flight /private/var/db/anathema-migration-*.try*; do
[ -e "$f" ] || continue
/usr/bin/timeout -k 5 900 /Library/Anathema/anathema-driver migrate > /dev/console 2>&1
break
done
exit 0
