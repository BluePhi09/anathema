# Icons without a graphics driver

macOS draws the layered icons of its apps with Metal. A PC without a working Metal driver has to do that on the processor,
which takes from a fraction of a second to several seconds for each icon, and the first login asks for about 800 at once.
So Anathema changes how macOS makes icons, in five places. This page says what is changed, how to turn it off and what stays macOS' own.

All of it is for macOS 27.3 (26C62). On a PC where macOS finds a Metal device, our drawing steps aside; that check hasn't been run on a real card yet.

## What is different from a Mac

| Change | What it does | Where |
|---|---|---|
| Icons prepared by the installer | The new volume gets a store of finished pictures, made on your PC from your own copy of macOS. An icon that can't be made is left to macOS and never stops an installation. | `crates/anathema-media/src/icons` |
| Our own drawing | Inside macOS' icon service, one step is replaced: turning an icon's layers into a picture. Finding icons, badges, storing and handing out stay macOS'. The installer uses the same drawing. | `crates/anathema-icondraw`, `tools/m27/r273/icondraw` |
| Order of the queue | About 700 requests at the first login are for hidden data folders. They now wait until nobody else is in line, so the Dock and Finder come first. | `tools/m27/r273/iconqueue` |
| Crash of the icon service | The service could read an app's icon catalogue after closing it, and quit. It now closes a catalogue a minute after its last use. | `tools/m27/r273/icondraw/whole.m` |
| Icons in System Settings | Without a graphics card, Core Image translated a new OpenGL shader for each of these small icons, 1.5 to 6 seconds apiece. The icon service now uses Core Image's own software drawing for them. With a card that has Metal nothing changes. | `tools/m27/r273/iconqueue/symbols.c` |
| Faster small icons | Up to 128 pixels, macOS' own drawing makes the masks of an icon's edge lines at the size needed, not at full size. In QEMU a typical 32-pixel icon took 54 ms, down from 155 ms. | shared cache patch `fix273im` in `tools/m27/r273/pipeline/gen_cache.py` |

## What it means for security

- Apple's `iconservicesagent` is changed on the disk: it loads our `/usr/lib/libIconQueue.dylib`. The changed program has a new code hash, and that hash is in the trust list next to the unchanged one.
- Our library itself is in no trust list.
- Library and changed program are installed together or not at all. If the program isn't the one we expect, it stays as Apple made it.
- Our drawing reads icon files that come with any app. It has limits for memory and time. In the final test it made about 3.8 million runs on made-up and damaged icons, on two Linux PCs for two hours each: it never crashed or hung, no single picture took more than 4 seconds, and memory stayed under 768 MB, not counting the icon file itself. That test ran the drawing on its own, not inside macOS.

## When macOS draws instead

macOS draws an icon itself when it uses something our drawing doesn't know, when our picture isn't close enough to a real Mac's in that size or look,
when it would cost too much, or when the service quit while we drew it. After two such ends in a row, or four in all, macOS draws everything.

Finished pictures, which most apps from other makers have, are handled by macOS as before.

Our pictures are compared with those of macOS 27.3 on a Mac. They are very close, not identical.
We draw a size or look only where the comparison is good enough. Everything else goes to macOS:

- The usual light look: all sizes.
- Dark and clear: from 128 points, or 64 points on a high-resolution screen. Smaller dark icons are ours only if the app brings a finished dark picture.
- Tinted with one of macOS' named colors: from 256 pixels. Tinted with a color of your own: always macOS.

"Good enough" means that a picture differs by no more than 6 of 255 brightness steps on average over six sizes, and that no more than 5 % of its pixels
differ by more than 25 steps (10 % for 32-pixel icons). Of the 68 apps that come with macOS 27.3, the installer draws 67. The one left to macOS is
Anathema's own app. Two known icons are over these limits at 32 pixels: Image Capture, and Google Chrome on average (6.7).

## Turning our drawing off

```
sudo mkdir -p "/Library/Application Support/Anathema"
sudo touch "/Library/Application Support/Anathema/icondraw.off"
```

Log out and in again. macOS then draws every new icon itself. Pictures that are already stored stay. Delete the file and log in again to turn it back on.
The order of the queue and the crash fix are not affected by this switch.

## How much faster

QEMU, no Metal, test builds before the final image. Not measured on a real PC.

| | Before | With the change |
|---|---|---|
| All icons in Applications, after opening it at the first login (one login each) | about 16 s | about 4 s |
| First logins in which the icon service quit (crash fix alone, macOS drawing the icons) | 4 of 10 | 0 of 24 |
| A made-up, extremely complex icon, 64 and 128 points | 153 s and 302 s | 2 s and 3 s |

The Dock waits for its icons before it shows. With the folder pictures prepared by the installer it was complete 57 s after the first login's password, 225 s without (one pair on a laptop, an earlier test build). Preparing the Dock's own icons and our own drawing gave no measurable gain on top of that. Icons in a disk image opened right after logging in can still take about 17 s, because a request that macOS draws itself is ahead of them.

## Where it comes from

The drawing, the reader for icon catalogues and the crash fix are our own code. The work was split: one group studied macOS 27.3 and wrote down in plain words
how something works; another group wrote the code from those descriptions and from comparing pictures, without seeing Apple's code.

Once, on 2026-12-25, a note with details from Apple's code reached someone in the second group by mistake, while the crash fix was being worked on.
It wasn't used, and we recorded it.
