# Building kexts on Linux

Our own kexts for the x86_64 macOS 27 kernel can be built without a Mac, Xcode or Apple's SDK: clang compiles them
against xnu's open-source headers, `anathema-mkkext` turns the objects into a kext executable, and `anathema-kc`
(or `tools/kcbuild.py`) links it into `xkc.bin` like any of Apple's kexts.

## Why a separate step and not a linker change

Apple builds kexts with `ld -kext`. Its output (`MH_KEXT_BUNDLE`) has 64-bit pointers and calls into other kexts as
external relocations and pointers into itself as local relocations. That is all `anathema-kc` and `kcbuild.py`
read. `ld64.lld` cannot make it: it has no `-kext`, `-static` or `-r`, and a `-bundle` gets dyld fixups instead of
relocation records. Teaching `anathema-kc` to link raw objects would have meant teaching `kcbuild.py` the same to
keep the two byte-identical (`tools/kc_parity.sh`). So `anathema-mkkext` (`crates/anathema-kc/src/kext_object.rs`)
does what `ld -kext` does, and both collection linkers stay as they are.

What it accepts from `clang -c`:

| Relocation | Becomes |
| --- | --- |
| `UNSIGNED` 64-bit to another kext or the kernel | external relocation (`ext64` in the link report) |
| `UNSIGNED` 64-bit into the kext | local relocation (`rebase`) |
| `BRANCH` to another kext or the kernel | external relocation (`branch`) |
| `BRANCH`, `SIGNED`, `SIGNED_1/2/4` inside the kext | resolved, no relocation left |
| `GOT_LOAD`, `GOT` | a `__DATA,__got` slot per target, filled by one of the above |

A `SUBTRACTOR` + `UNSIGNED` pair between two of the kext's own addresses (Rust's relative lookup tables) is
resolved. A pc-relative reference to another kext's data without the GOT, a difference with a symbol outside the
kext or thread-local variables are refused with a message. Unwind and debug sections (`__LD`, `__eh_frame`,
`__DWARF`) and embedded LLVM bitcode are dropped. Several
objects can go into one kext; they resolve each other's symbols.

## Building one

```sh
XNU=/path/to/xnu tools/kext/AnathemaHello/build.sh
```

`XNU` is an xnu source tree (`github.com/apple-oss-distributions/xnu`); only its headers are used. The kext lands
in `tools/kext/AnathemaHello/build/AnathemaHello.kext`. `tools/kext/build.sh DIR` builds any folder with `.c`/`.cpp`
files and an `Info.plist`; `KEXT_CFLAGS` adds compiler flags.

The flags follow Apple's kext build (`-mkernel -fapple-kext -fno-rtti -fno-exceptions -DKERNEL -DAPPLE -DNeXT`), plus:

- `-fno-use-cxa-atexit -mllvm -disable-atexit-based-global-dtor-lowering`: static destructors go to
  `__mod_term_func` as in Apple's kexts. Without them clang 23 registers them through `__cxa_atexit`, which the
  kernel does not export.
- No `-DKERNEL_PRIVATE`: the raw xnu tree, unlike the SDK's installed headers, then pulls in xnu-internal headers.

`tools/kext/include` holds what Apple's SDK build generates and xnu does not ship:

- `DriverKit/<Class>.h`: iig's `<Class>_Methods` / `<Class>_KernelMethods`. Only their `Dispatch` override is
  virtual, so it is the only member declared; it fills an existing `OSMetaClassBase` slot and the vtables keep the
  kernel's layout.
- `mach/mach_interface.h`: empty, it only collects MIG user-side stubs.
- `TargetConditionals.h`: the x86_64 macOS values.

Instead of `libkmod`, each kext has an `info.c` with its `kmod_info` (`KMOD_EXPLICIT_DECL`) and start/stop
functions. `libkmodc++` is not needed: the kernel runs `__mod_init_func`/`__mod_term_func` itself. `libcc_kext`
(compiler helper functions) is not replaced; if code needs one of its functions, the link report lists it as
unresolved.

## Putting it in the collection

Add the kext's `build` folder as the **first** `--ext` (`--prefer-last` takes bundles from the last folder, which
must stay the macOS 27 KDK) and its bundle id as a root:

```sh
anathema-kc --kernel .../26B131/System/Library/Kernels/kernel \
  --ext tools/kext/AnathemaHello/build --ext .../25G342/System/Library/Extensions --ext .../26B131/System/Library/Extensions \
  ...the usual options... com.anathema.kext.hello
```

Roots are linked in order, so a kext added at the end leaves every other kext at its address.

## Checking the vtable layout

The headers come from whatever xnu release `XNU` points at, the kernel is xnu-13432. If a class gained or lost a
virtual method between the two, every later slot of a subclass is off by one and calls land in the wrong method.
`tools/kext/vtcheck.py` compares a kext's vtable with its parent's in the kernel or in an Apple kext, slot by slot:

```sh
tools/kext/vtcheck.py tools/kext/AnathemaHello/build/AnathemaHello.kext/Contents/MacOS/AnathemaHello \
  __ZTV13AnathemaHello .../26B131/System/Library/Kernels/kernel __ZTV9IOService
```

With the xnu-12377 headers, `IOService` (266 slots) and `OSMetaClass` (26 slots) match the 27 kernel. The one
note it prints, `OSMetaClassBase::Dispatch` where the kernel's `OSMetaClass` keeps a reserved slot, is harmless:
nothing calls `Dispatch` on a metaclass.

## Subclassing a class from Apple's kexts

`tools/kext/AnathemaSMCProbe` subclasses `AppleSMCFamily` from `AppleSMC.kext`, which has no header. Its
`AppleSMCFamily.h` is a stand-in built from the Tahoe AppleSMC binary: the instance size (0xc0, from its
`MetaClass` constructor), the IOService slots it overrides and its 32 own slots in vtable order. A subclass must:

- declare every override of the parent, or its vtable falls back to the grandparent's method (vtcheck shows it);
- list the parent's library in `OSBundleLibraries` (`com.apple.driver.AppleSMC`), so the linker searches it;
- implement the parent's pure virtual slots;
- reach methods the parent's vtable holds but its symbol table does not export (seven in AppleSMCFamily)
  through the exported `__ZTV14AppleSMCFamily`: the stand-in forwards those from inline methods, otherwise they
  end up unresolved and point at the loader's do-nothing stub.

## Verified

Booted in QEMU (q35, EPYC-Rome, 4 vCPUs) with the QEMU desktop's collection plus both kexts and `serial=3` in
`xargs.txt`; the boot went on to launchd and the recovery userspace as without them. Serial log:

```
AnathemaHello: kmod start, com.anathema.kext.hello 1.0.0
AnathemaSMCProbe: kmod start, com.anathema.kext.smcprobe 1.0.0
AnathemaHello: start on IOResources, class AnathemaHello (super IOService), 136 bytes
AnathemaSMCProbe: class AnathemaSMCProbe, super AppleSMCFamily, super's super IOService, 192 bytes; is an AppleSMCFamily: yes; smcMakeKey("OSK0") = 0x4f534b30; handleIsOpen(null) = 0
```

and `ioreg -rc AnathemaHello` in the guest shows the property its `start()` set. That covers `kmod_info` start,
static constructors (the metaclasses register), a C++ class with its own vtable and metaclass, an IOService
subclass matched from its personality, calls into the kernel (`IOLog`, `OSString`, `setProperty`,
`registerService`), and a subclass of an Apple kext's class: its constructor, `init` and destructor run through
Apple's code, a virtual call (`handleIsOpen`) reaches Apple's slot, and a plain call (`smcMakeKey`) links to
AppleSMC. The probe refuses to start, so IOKit offers it IOResources again whenever a resource is published (about
twenty times per boot).

Not tested: `__mod_term_func` (boot collection kexts are not unloaded), `libcc_kext` functions, other kexts
linking against one of ours, the forwarded AppleSMCFamily methods (none was called), and a subclass that
actually starts as an SMC.
