# Zenbook S16 Radeon 880M: what the all-drivers stick's logs say, and the next GPU test

Source: the first all-drivers stick boot (first boot, 8 cores, kernel-prev.log, report.txt, boot.log). The only GPU
code on that stick was AnathemaRadeonProbe (`anradeonprobe=3`, read-only, 77 lines). No amdgpu code has run.

## What the logs show
- Identity: 1002:150e, subsystem 1043:1df3, rev c4, class 0x038000 (display, "other"), command 0006 (memory + bus master on), as planned.
- Config space BARs as macOS sees them: BAR0 64-bit prefetchable `0x8000000c:0` (= 0x0000_0000_8000_0000), BAR2 64-bit prefetchable
  `0x9080000c:0` (= 0x9080_0000), BAR4 I/O 0x1000, BAR5 memory 0xdc100000 (mapped fine, 512 KiB). Windows had BAR0 at 0x80_0000_0000, BAR2/5 at
  0xDC000000/0xDC500000, and xboot's framebuffer is "2880x1800 at 0x8000000000". So BAR0 does not sit where the boot framebuffer says it does.
  **Open question 1**: did the firmware or IOPCIFamily move BAR0 below 4 GiB (log shows a moved BAR, not a mis-print: the high dword is 0)?
  AnathemaRadeonP0 prints each BAR's real address and length (`BAR 0x10: 0x..., N KiB`), which answers it. If BAR0 moved, the old framebuffer
  address is dangling and the display guard's plan (VRAM kept over the boot framebuffer) has to use the new aperture.
- VRAM: MMHUB FB_LOCATION_BASE 0x8000, TOP 0x801f in 16 MiB units = MC 0x80_0000_0000 to 0x80_1FFF_FFFF = **512 MiB**, the smallest UMA
  setting. FB_OFFSET 0x660 = 0x6_6000_0000 = 25.5 GiB: the carve-out sits at the top of RAM (24 GiB + MMIO hole), which fits "Physical memory 23804 MB".
  A 2880x1800x4 framebuffer is 20 MiB, so the guard's rule (at least 8 MiB of VRAM left after the reservation) holds. BIOS UMA is still worth raising.
- Link: PCIe max code 4 x16, trained code 4 x16 (an internal link; nothing to tune).
- Interrupts: MSI cap at 0xa0 (64-bit, 4 vectors capable, not enabled), MSI-X cap at 0xc0 (4 vectors, not enabled). amdgpu asks for one vector.
  **Open question 2**: the kext's irq path (`aks_irq_is_msi`) was written against MSI; whether it also takes this function's MSI-X is untested.
- IOMMU: `iommu-parent absent`, and an IVRS table exists (AMD-Vi declared by the firmware); the extended caps at 0x2b0 ATS, 0x2c0 PRI, 0x2d0 PASID are
  present. macOS has no mapper for it (`dart=0`), so DMA is by physical address (the kext handles a missing IOMapper). If the firmware left AMD-Vi
  translating, GPU reads of system memory would fail and look like a PSP or ring timeout.
  **Open question 3**: nothing in these logs says whether AMD-Vi is on. A PSP/ring failure with sane registers is the sign.
- VBIOS: ACPI table VFCT is present (0x5484 bytes at 0x6E253000), so amdgpu's VFCT path has something to read (P0 checks that it holds an image
  for this function and that ATOM validates).
- ACPI platform: on this stick it is ours (`net.summyt.anathema.acpi`, "27.3 has no x86 AppleACPIPlatform"). PR 343's two Info.plists named
  `com.apple.driver.AppleACPIPlatform`, which is not in the collection (the collection linker drops a missing library silently). First fix tried
  (depend on `net.summyt.anathema.acpi` 1.0.0) failed on the stick: that kext has no OSBundleCompatibleVersion, so IOKit refuses it as a library
  ("not compatible with requested version 1.0.0", load error 0xdc00800e). **Now**: the plists declare no ACPI dependency at all. `AcpiGetTable` is
  still resolved at collection link time (the linker searches every kext's exports after the declared libraries), and the kexts only start when
  a PCI device matches, long after the platform is up.
- Not GPU, same run: the stick ended with launchd's own reboot at 545 s and a reset with no hook (report.txt). Nothing in the Radeon lines is near it.

## Next GPU test, in order (each needs a stick write and the owner's typed go; one boot each)
0. Build: `M27_RADEON_AMDGPU=1 M27_RADEON_ARGS=` (probe only, no amdgpu stage) with `RADEON_*` paths set (an opt-in in the laptop stick recipe, which is not part of this PR).
   The big kext (8 MB with firmware) is in the collection but inert without `radeon=`. Check the collection's 512 KB plist budget first.
1. **P0, default (read-only)**. Reads BAR5 only, logs the true BAR list, VRAM size, VFCT. Answers open question 1. Expect: `VRAM 512 MiB`,
   `no discovery table (beyond the BAR0 aperture)` if BAR0 is 256 MiB.
2. **`radeonprobe=mmindex`**. Writes two index registers (restored). Expect `discovery table via MM_INDEX`, GC 11.5.0, PSP 14.0.0, SMU 14.0.0,
   SDMA 6.1.0, VCN 4.0.5, VPE 6.1.0, DCN 3.5.0, 13 firmware names, VBIOS "ATOM ok". Any other version means the firmware set or `supported[]` is wrong.
3. **`radeon=discovery`**. amdgpu probes and stops with -EBUSY by design, only MM_INDEX written. Good: `stage discovery stops here`, `probe returned -16`,
   `radeon=discovery finished`. 
4. `radeon=gmc`, then `psp`, `smu`, `gfx`, `sdma`, each its own boot, only after the previous one's log is read. Add `,unload` once a stage is green.

## What a failed stage looks like
- Safe refusal: `stage X stops before any hardware init: the panel would not be protected` (the guard; nothing was written), or the guard line after the stage.
- Clean error: `amdgpu probe returned <negative errno>` then `finished: <n>`. -22 early means VBIOS/discovery unreadable (all-ones register reads = GPU asleep or wrong BAR).
- Contained panic: `xkpi: PANIC ...` then `stopped by a contained panic ... reboot before using the GPU`. Only the amdgpu thread stops; read the line, reboot.
- Hang: no more GPU lines, then the 900 s watchdog; next boot's report.txt shows "No reset hook ran" and the last checkpoint. A PSP, MES or ring timeout that
  retries for a long time looks like this. Expect gmc to be the first stage that can blank the screen.

## Risks to say plainly
- PR 343's stages gmc to sdma have never run on any hardware; discovery ran only on the 860M. The 880M is the same code with other firmware.
- First write to the GPU is MM_INDEX in step 2; step 4 writes much more. Keep the watchdog on and USB console/log capture working.
- 512 MiB VRAM leaves little room for amdgpu's own allocations; GTT (system RAM) takes the rest. Raise the UMA setting if gfx/sdma stages report VRAM allocation failures.
