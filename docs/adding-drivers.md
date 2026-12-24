# Adding a driver

**You need** Anathema 0.1.3 or newer (download: https://anathema.summyt.net), the password of an administrator account, and a driver made for Intel Macs: a `.kext`, or a `.zip` or `.dmg` with one in it. A driver has full control of the PC, your files and passwords included. Only add one whose maker you trust, and save your work first.

**1. Add it for one start.** Open Terminal, type `anathema-driver try ` with a space at the end, drag the driver from the Finder into the window and press Enter. No `sudo`.
You read what the driver is and whether it fits. Type `y`, then your password (nothing appears while you type). If it says that the driver can't be added, nothing was changed: please send us that sentence.

**2. Restart.** This one start uses the driver. If Anathema has a driver of its own for the same device, the new one goes first. After you log in, a small window reminds you that you are trying it.

**3. Look whether it is at work:** `anathema-driver list`. "Being tried now" is good. If it says that another driver runs the device, or that no device uses it, then yours was loaded but did nothing: please tell us that too.

**4. Keep it or not.** It works: `anathema-driver keep NAME` (the exact line is in the text from step 1). It doesn't: do nothing, the next restart is without it.
Later: `anathema-driver remove NAME`, then restart.

**If the PC doesn't come up, stands still, or keyboard, mouse or network are dead:** hold the power button until the PC is off, then switch it on again. That's all: the driver is off by itself. If the PC restarts on its own during the start, just let it.
With a driver you have already kept it can take two such starts, the third one is without it.

**Not solved in this version:** a driver for a built-in keyboard or touchpad (PS/2, for example VoodooPS2) runs at the same time as Anathema's own instead of in its place. Keys may come twice or not at all. Have a USB keyboard ready, or leave such drivers out for now.

**Tell us:** type `anathema-driver report ~/Desktop/driver-report.txt` and send us that file, with the name of the driver, where you got it, which device it is for, and what happened. The file holds no names, serial numbers or addresses; have a look at it before you send it.
