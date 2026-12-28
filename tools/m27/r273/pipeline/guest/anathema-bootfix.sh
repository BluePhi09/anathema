#!/bin/sh
# anathema-bootfix: run by com.anathema.bootfix (root) at boot, when loginwindow's preferences change
# (as at a login) and every five minutes.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
say() { echo "anathema-bootfix: $*" > /dev/console; }

# 1. Test builds with autologin only: never come up locked. loginwindow notes a locked screen in this key and locks
#    the auto-login session of every later boot ("loginUserIsAutoLoginUser ... screenWasLocked"). A machine without an
#    auto-login user (every shipped build) is left alone: its lock screen and login window stay as Apple has them.
P=/Library/Preferences/com.apple.loginwindow
defaults read $P autoLoginUser >/dev/null 2>&1 &&
[ "$(defaults read $P autoLoginUserScreenLocked 2>/dev/null)" = 1 ] && {
	defaults write $P autoLoginUserScreenLocked -bool false; say "cleared autoLoginUserScreenLocked"; }

# 2. Without Metal QuartzCore's software renderer draws the web pages of Safari, Mail, Tips and others, and it loses
#    groups: text with CSS opacity, images with a blend mode, some filters are missing. Apple's own fault, 27.3 on a Mac
#    has it too when Metal is refused. WebKit's own switch makes it draw into bitmaps instead: right, and no slower.
#    Whether there is Metal is the kernel's word at this moment: another card, a driver that gives up or a plain start
#    after a GPU fault all take MetalPluginName away. It is final only once WindowServer has looked at the card, so
#    nothing is done before that. (anametal=1 gives Metal to listed programs only, WebKit isn't one.) $M says that the
#    value is ours: one that somebody else set is neither changed nor removed.
#    An accelerator that also says "AnathemaMetalApps" names Metal only for the programs on the layer's list, drawn by the
#    processor (AnathemaAccel/MetalApps.cpp): WebKit isn't one of them, so that is no Metal here.
metal() { ioreg -rd1 -k MetalPluginName | awk '/\+-o /{ if (m && !a) f = 1; m = a = 0 } /"MetalPluginName" = /{ m = 1 }
	/"AnathemaMetalApps" = Yes/{ a = 1 } END { exit !(f || (m && !a)) }'; }
G=/Library/Preferences/.GlobalPreferences; K=WebKitDebugAcceleratedDrawingEnabled; M=/var/db/anathema-webkit-bitmaps
if pgrep -x WindowServer >/dev/null; then
	v=$(defaults read $G $K 2>/dev/null)
	if metal && ! sysctl -n kern.bootargs | grep -Eq '(^| )anametal=1( |$)'; then
		[ -e $M ] && { [ "$v" != 0 ] || defaults delete $G $K; rm -f $M; say "Metal: WebKit draws as Apple has it"; }
	elif [ -z "$v" ]; then
		: > $M && defaults write $G $K -bool false && chmod 644 $G.plist && say "no Metal: WebKit draws into bitmaps"
	fi
fi

# the rest once per boot
[ -e /var/run/anathema-bootfix.done ] && exit 0

# 3. No display, disk or system sleep by itself: the idle lock starts from them. Asked for (pmset sleepnow, the menu)
#    system sleep works where the drivers do. The kernel refuses it until it is told that the system has booted, which
#    loginwindow does; a headless machine has none.
#    Only at the first start: what the person chooses in System Settings afterwards stays.
S=/var/db/.anathema-sleep-off
[ -e $S ] || { pmset -a displaysleep 0 disksleep 0 sleep 0 >/dev/null 2>&1 && : > $S; }
launchctl print system/com.apple.loginwindow >/dev/null 2>&1 || pmset boot >/dev/null 2>&1

# 4. dyld looks for the x86_64 shared cache where a real 27 keeps it and prints "open() failed due to 2" at every
#    program start before it falls back to /System/Library/dyld.
L=/System/Cryptexes/Rosetta/System/Library
[ -e $L/dyld ] || { mkdir -p $L && ln -s /System/Library/dyld $L/dyld && say "linked $L/dyld"; }

# 5. The Data volume, if the boot task did not mount it (see anathema-datavol).
n=0; until diskutil list >/dev/null 2>&1 || [ $n -ge 60 ]; do n=$((n+1)); sleep 1; done
/Library/Anathema/anathema-datavol

# 6. macOS was given all there was room for, and the installer's working space lies empty behind it: grow into it
#    (#610). Only to the size the installer worked out, so nothing else behind is ever taken. The file goes once the
#    container has the size; a cut or a refusal leaves it for the next start.
G=/var/db/anathema-grow
if [ -s $G ]; then
	want=$(cat $G)
	size() { diskutil info / | sed -n 's/.*Container Total Space:.*(\([0-9]*\) Bytes).*/\1/p'; }
	s=$(diskutil info / | awk '/APFS Physical Store/ {print $NF}')
	have=$(size)
	if [ "${have:-0}" -lt $((want - 16777216)) ]; then
		diskutil apfs resizeContainer "$s" "${want}B" > /var/log/anathema-grow.log 2>&1
		have=$(size)
	fi
	if [ "${have:-0}" -ge $((want - 16777216)) ]; then rm -f $G; say "macOS has ${have} bytes"
	else say "macOS could not grow to ${want} bytes, see /var/log/anathema-grow.log"; fi
fi
: > /var/run/anathema-bootfix.done

# 7. FileVault can't protect this disk: the system and the files of its users lie on one volume, and
#    FileVault fails on the nearly empty one at /System/Volumes/Data (error 13, probably as it's no volume group). Its switch in System Settings doesn't say so. It goes on after
#    the password, offers no recovery key and encrypts nothing. macOS has a setting for a Mac that must not turn
#    FileVault on, dontAllowFDEEnable: the switch is off and dimmed, and fdesetup says why it refuses. A file in
#    /Library/Managed Preferences lasts until the next login only, so it is kept where macOS makes that folder from: a
#    record for this computer in the local directory, found by its hardware UUID. That changes when the drive moves to
#    another PC, so each start looks. It loosens nothing. Once FileVault works here,
#    replace this step with: dscl . -delete /Computers/anathema
C=/Computers/anathema
U=$(ioreg -rd1 -c IOPlatformExpertDevice | awk -F'"' '$2 == "IOPlatformUUID" { print $4 }')
if [ -n "$U" ]; then
	r=$(dscl . -read $C HardwareUUID MCXSettings 2>/dev/null)
	case $r in *"$U"*dontAllowFDEEnable* | *dontAllowFDEEnable*"$U"*) ;; *)
		dscl . -create $C HardwareUUID "$U" && dscl . -create $C RealName Anathema &&
			dscl . -mcxset $C com.apple.MCX dontAllowFDEEnable always -bool true &&
			say "FileVault's switch is off: it can't encrypt this disk" || say "could not turn FileVault's switch off" ;;
	esac
fi
exit 0
