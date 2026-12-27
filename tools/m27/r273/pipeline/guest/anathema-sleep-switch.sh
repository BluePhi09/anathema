#!/bin/bash
# anathema-sleep-switch: runs once at every start. Where a display cannot bring the picture back after a sleep, its driver
# refuses the sleep so late that choosing Sleep does nothing at all, without a word. This switches sleep off there
# (pmset disablesleep), which greys Sleep in the Apple menu, and takes that back when the display can sleep again.
# It undoes only its own setting. The mark says whose it is: "setting" (about to), "set BUILD" (ours, made under that
# macOS build), "user" (they switched ours off again: theirs from then on). No mark: the setting is not ours.
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
MARK=/Library/Anathema/anathema-sleep-switch.mark
say() { logger -t anathema-sleep "$1"; echo "anathema-sleep: $1"; }
# Our drivers say it themselves (AnathemaSystemSleep); IONDRVFramebuffer is macOS showing the firmware's picture, which
# never comes back. Its subclasses are real drivers, hence the whole class name.
framebuffers() { ioreg -rc IOFramebuffer -d1 -l; }
refuses() { framebuffers | grep -qE '"AnathemaSystemSleep" = No|<class IONDRVFramebuffer,'; }
setting() {
    local o
    o=$(pmset -g) || return 1
    echo "$o" | awk '$1 == "SleepDisabled" { v = $2 } END { print v + 0 }'
}
mark() { (umask 022; echo "$1" > "$MARK.new") && mv -f "$MARK.new" "$MARK"; }
build() { sw_vers -buildVersion; }

# the drivers may still be starting: wait for a display, then for any that comes after the first
n=0
until framebuffers | grep -q '<class '; do
    [ $n -lt 60 ] || { say "no display, nothing changed"; exit 0; }
    sleep 2; n=$((n + 1))
done
sleep 30

now=$(setting) || { say "pmset does not answer, nothing changed"; exit 1; }
read -r whose made < "$MARK" 2>/dev/null || whose=

if refuses; then
    case "$whose" in
    user) exit 0 ;;
    set)
        if [ "$now" = 1 ]; then
            [ "$made" = "$(build)" ] || mark "set $(build)"
            exit 0
        fi
        # gone since the last start: by their hand, unless a macOS update lost it
        if [ "$made" = "$(build)" ]; then
            mark user
            say "sleep was switched on again by hand: left so"
            exit 0
        fi ;;
    setting)
        [ "$now" = 0 ] || { mark "set $(build)"; exit 0; } ;;
    *)
        [ "$now" = 0 ] || exit 0 ;;
    esac
    mark setting || exit 1
    if pmset -a disablesleep 1; then
        mark "set $(build)"
        say "this display cannot come back from sleep: sleep is switched off"
    else
        rm -f "$MARK"
        say "pmset failed, nothing changed"
        exit 1
    fi
elif [ -n "$whose" ]; then
    if [ "$whose" != user ] && [ "$now" = 1 ]; then
        pmset -a disablesleep 0 || exit 1
        say "the display can sleep: sleep is switched on again"
    fi
    rm -f "$MARK"
fi
exit 0
