# Adding a driver

**You need** Anathema 0.1.3 or newer, the password of an administrator account (the account made during the installation is one), and a driver made for Intel Macs: a file ending in `.kext`, `.zip` or `.dmg`. Get it from the page of whoever makes it. A driver has full control of the PC, your files and passwords included, so only add one whose maker you trust. Save your work first.

**1. Add it for one start.** Open Terminal (in the Finder: Applications, then Utilities). Type `anathema-driver try ` with a space at the end, drag the driver from the Finder into that window and press Enter. If the answer is "command not found", your Anathema is older: update it first.
You now read what the driver is and whether it fits. Type `y` and press Enter, then type the password you log in with and press Enter; nothing appears while you type it. If it says that the driver can't be added, nothing was changed: please send us that sentence.

**2. Restart the PC.** This one start uses the driver. If Anathema has a driver of its own for the same device, the new one goes first. After you log in, a small window says that you are trying it, and which line keeps it.

**If the PC doesn't start, stands still, or keyboard, mouse or network are dead:** hold the power button until the PC is off, then switch it on again. That's all, the next start is without the driver. If the PC restarts on its own, just let it. To try once more, begin at step 1.

**3. Look whether it works.** Type `anathema-driver list` in Terminal. It shows the driver's name and "being tried now". If it adds that no device uses it, or that another driver runs the device, then the new one started but does nothing: please tell us that too.

**4. Keep it or not.** It works: type `anathema-driver keep` and the name from the list. No restart is needed. It doesn't work: do nothing, the next restart is without it.
To take out a driver you kept: `anathema-driver remove` and its name, then restart. A driver you kept is switched off by itself if the PC fails to start with it twice in a row.

**Not solved in this version:** a driver for a laptop's built-in keyboard or touchpad (often with PS2 in its name, for example VoodooPS2) runs at the same time as Anathema's own instead of in its place. Keys may come twice or not at all. Have a USB keyboard ready, or leave such drivers out for now.

**Tell us how it went, also if it went well:** on Discord, https://discord.gg/ZSQxYC8RT7, or at https://github.com/summythq/anathema/issues. Type `anathema-driver report ~/Desktop/driver-report.txt`, which puts a file on your desktop, and send it with the driver's name, where you got it, which device it is for, and what happened. The file holds no names of people, serial numbers or addresses; have a look at it before you send it.
