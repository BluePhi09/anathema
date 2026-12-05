# TODO

Open work, roughly in order. Pick one and say so in `dev-talk`.

## Getting to the installer
- [ ] **WindowServer on real hardware.** The current blocker: launchd's `posix_spawn` of WindowServer fails with errno 2 (`ENOENT`). Suspected cause: the macOS 27 kernel running with a userspace from a different build. Not confirmed. In QEMU WindowServer now starts and stays up; those fixes have not been tried on the real PC.
- [ ] **Real Sandbox policy (weakens security).** A stand-in Sandbox policy in the loader now keeps launchd's service lookups working. It enforces nothing: it remembers which pids entered a sandbox (calls 0 and 1) so it can answer "is this pid sandboxed" (call 2), gives every sandboxed pid the same `/tmp` as its container (call 4), and hands out one fixed extension token for every `sandbox_extension_issue_*` (call 5). Loading Apple's Sandbox kext still panics ("shenanigans", `evaluate.c`): it needs the platform sandbox profile.
- [ ] **Trusted services.** launchd rejects plists with `_Conclave` (for example WindowServer) because there is no trust cache. We strip the key for now; a proper trust-cache story is better.
- [ ] **Code signature status without AMFI (weakens security).** `CSOPS_PATCHES` make `csops` hand out identity, blob and entitlements of processes that are not `CS_VALID`/`CS_SIGNED`, and report `CS_VALID | CS_SIGNED | CS_PLATFORM_BINARY` for every process that has a code signature blob. Nothing verifies those signatures, so every program's entitlements are trusted as written. A real AMFI or trust cache should replace this.
- [ ] **Power management.** `pmset`/powerd have nothing to talk to, so the recovery system reboots. We stub `pmset` for now.
- [ ] **Graphics.** The kext collection now includes the graphics kexts it was missing (IONDRVSupport, AppleGPUWrangler with AppleGraphicsDeviceControl, IOSurface), and Apple's generic framebuffer driver lets WindowServer draw in QEMU. Next is the NVIDIA driver (built on NullMoth's macOS 27 driver) for real hardware.
- [x] **Kext daemon and LiveFS.** The loader no longer holds the IOKit registry root busy while waiting for the kext daemon, and the LiveFS kext (lifs) is added to the collection and loaded at boot. work_interval_ctl can now create work intervals without the PRIV_WORK_INTERVAL grant.
- [ ] **USB keyboard and mouse** (HID) in the recovery environment. In QEMU, with `IOUSBHostHIDDeviceSafeBoot`, `IOHIDEventDriverSafeBoot` and `IOHIDEventDriver` in the collection and `gIOServiceMatchDeferred` kept NULL, QEMU's `usb-kbd` and `usb-mouse` get `IOHIDEventDriver`s and work. Not tried on real hardware.
- [ ] **Installer app** launching on top of the above.

## Platform
- [ ] **AMD multi-core.** Update 2026-12-01: in QEMU (WHPX, EPYC-Rome, `-smp 4`) dropping `cpus=1` already works with the current patches: cpus 1 to 3 start and the boot reaches the Language Chooser. Each core shows up as its own package; real topology and the Ryzen are still open. Before: In QEMU the kernel divides by zero while sizing the CPU topology on the EPYC model. The AMD patches avoid it by reporting one core and one thread (`cpus=1`, MSR 0x35 and two topology patches), so real Ryzen runs on one core too. See `docs/notes/amd-patches-review-ee87577.md`.
- [ ] **Real hardware.** First tests on an AMD Ryzen PC: the kernel and launchd boot, WindowServer doesn't (see above). More boards, NVMe and USB wanted, with notes in `hardware-support`.
- [ ] **AMFI (weakens security).** The AMFI stand-in returns 0 everywhere except two slots. Slot `0x1e8` looks entitlements up in the process's XML entitlements blob as written, without checking its signature (`tools/amfi_entitlement.c`), and slot `0x1a8` puts every code signature in the platform validation category. A more faithful stub or the real thing would help.
- [ ] **Signature check stand-in (weakens security).** The Sandbox stand-in's `mpo_vnode_check_signature` hook (`tools/loadkexts.c`) marks every code signature `CS_VALID | CS_SIGNED | CS_PLATFORM_BINARY` without checking it, so every binary with a signature blob, valid or not, counts as an Apple platform binary.
- [ ] **Launch constraints (weakens security).** The `"AMFI"` stand-in policy in `xcp3.bin` (`tools/loadkexts.c`) answers every launch-constraint match (`__mac_syscall("AMFI", 0x66)`, used by libxpc for its peers) with `AICMR_MATCH` without evaluating the constraint.
- [ ] **NVRAM and EFI runtime.** Proper runtime services instead of the stub table.
- [ ] **Wi-Fi, audio, Bluetooth.** Not started.

## Tooling
- [x] Rust port of `tools/kcbuild.py` (`crates/anathema-kc`).
- [x] An installer/setup tool (`crates/anathema-setup`) that downloads KDKs, links `xkc.bin`, and writes the `anathema-xboot` ESP on Windows (full root/payload image staging stays in `tools/`).
- [x] Unit tests for the `anathema-xboot` loader (`crates/anathema-xboot`).
- [x] Faster test loop: parallel emulator runs, disk snapshots.

## Good first issues
- [x] **GitHub Actions CI.** Added `.github/workflows/ci.yml` building `anathema-xboot`/`anathema-boot` for UEFI and running host unit/integration tests on Linux, macOS, and Windows.
- [x] **Fix `anathema-setup` Windows debug/test builds.** `crates/anathema-setup/build.rs` now falls back to the placeholder loader when `ANATHEMA_EFI` is unset in debug/test builds (release still requires it).
- [x] **Clean up Cargo & clippy warnings.** Removed the ignored `[profile.release]` in `crates/anathema-setup/Cargo.toml`, fixed the `unreachable pattern` in `anathema-xlat`, and fixed `f32` fallback warnings in `anathema-setup`.
- [x] **Triage `tools/` scripts.** Added `tools/README.md` summarizing the scripts by role (obsolete script archival/removal is still open).
- [x] **Expand `CONTRIBUTING.md`.** Added a quick-start guide covering Rust toolchain setup, running unit tests, building `anathema-xboot`, and a crate overview.
- [ ] **Port remaining `tools/` staging scripts to `anathema-setup`.** `crates/anathema-setup/src/gpt.rs` and `anathema-esp --gpt-out` now handle GPT disk image assembly (porting `tools/mkdisk*.sh`). Root/payload image staging (`mkroot.sh`, `patchroot*.sh`) is still open.
- [x] **Hardware summary for `#hardware-support`.** Added `anathema-test hwinfo` to output a copy-pasteable Markdown summary of host CPU, board, memory, GPUs, storage, and USB controllers (`anathema-hwcheck` is for the ARM64 translator).
- [x] **Unit tests for pure-Rust crates.** Added unit tests for `anathema-setup` (`stick.rs`, `gpt.rs`) and `anathema-test` (`hwinfo.rs`), complementing existing suites in `anathema-kc`, `anathema-media`, and `anathema-xlat`.
