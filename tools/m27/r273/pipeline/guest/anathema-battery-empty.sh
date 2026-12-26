#!/bin/bash
# anathema-battery-empty: launchd starts this when the battery driver says the battery is empty (AnathemaPlatform's
# AnathemaBatteryEmpty is there: running on battery, 3 % or less, for at least 20 s). Nothing else would shut the PC down:
# macOS only warns, and the power would simply fail.
# One minute's warning, then an orderly shutdown. The driver takes its notice back when the charger comes, when the PC
# goes to sleep or when the battery stops answering, and that calls the shutdown off; while the notice is up it also
# keeps a closing lid from sleeping the PC.
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
empty() { [ -n "$(ioreg -rc AnathemaBatteryEmpty -d1)" ]; }
say() { logger -t anathema-battery "$1"; echo "anathema-battery: $1" > /dev/console; }
warn() {
    u=$(stat -f %u /dev/console)
    [ "$u" = 0 ] || launchctl asuser "$u" sudo -u "#$u" osascript -e 'display dialog "The battery is empty. This PC shuts down in one minute. Connect the charger to keep working, or save your work now." with title "Battery empty" with icon caution buttons {"OK"} default button 1 giving up after 55' >/dev/null 2>&1 &
}
# Once started it stays: launchd takes the driver's announcement as unanswered (only a program with an XPC handler can
# answer it) and would start this again every 10 seconds, even with the charger connected.
while :; do
    if empty; then
        say "the battery is empty, shutting down in one minute"
        warn
        # no idle sleep in the middle of the minute; the time limit ends it even if this script dies
        caffeinate -i -t 90 &
        awake=$!
        n=0
        while [ $n -lt 30 ] && empty; do sleep 2; n=$((n + 1)); done
        kill $awake 2>/dev/null
        wait $awake 2>/dev/null
        if empty; then
            say "shutting down"
            shutdown -h now
            sleep 300
        else
            say "the notice is gone, no shutdown"
        fi
    fi
    sleep 20
done
