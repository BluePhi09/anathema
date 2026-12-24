# Adding a driver

You need Anathema 0.1.3 or newer, a driver file (`.kext`, or a `.zip` or `.dmg` with one in it) made for Intel Macs, and the password of an administrator account. A driver has full control of the PC: only add one whose maker you trust.

**1. Try it.** Open Terminal. Type `anathema-driver try ` with a space at the end, drag the driver file from the Finder into the window, press Enter. You don't need `sudo`.
It says whether the driver fits, asks `y` or `N`, then for your password (nothing appears while you type). If it says that the driver can't be added, nothing was changed: please send us that sentence.

**2. Restart.** This one start uses the driver.

**3. Does it work?** Then type `anathema-driver keep NAME` (the name is in the text you saw, without `.kext`). If not, do nothing: the next restart is without it.

**Take it out again later:** `anathema-driver remove NAME`, then restart. **See what you added:** `anathema-driver list`.

**If the PC doesn't come up, or keyboard, mouse or network don't work:** hold the power button until the PC is off, switch it on again. The driver is off by itself, you don't have to press anything.
With a driver you already kept: switch it off and on again up to three times, the third start is without it.

**Tell us:** the name of the driver and where it is from, your device, what happened, and the text of
`anathema-driver report ~/Desktop/driver-report.txt`. It holds no names, serial numbers or addresses; read it before you send it.
