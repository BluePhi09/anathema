//! Stand-ins for what the runtime imports and DriverKit's libraries don't have. A dext gets its libraries from
//! /System/DriverKit, where there is no unwinder, no dlopen and no backtrace_symbols_fd: with these names left
//! undefined dyld ends every translated dext before main ("Symbol not found: __Unwind_GetGR"). They are linked into
//! DriverKit programs only; everything else gets the real functions from macOS's libraries.

/// What a stand-in does when it is called.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Does {
    /// returns: the call has no effect the program could see
    Nothing,
    /// returns a null pointer, the function's own way to say it failed
    Null,
    /// writes which function was called to the crash note and aborts: going on would mean made-up values
    Stop,
}

/// The names with their Mach-O underscore, sorted.
/// - `___register_frame` tells the unwinder of the translated code's unwind rules at start: nobody is there to read them.
/// - `_backtrace_symbols_fd` only adds names to the crash report, which has the addresses itself.
/// - `_dlopen` fails. The runtime's two callers: aot_stay_loaded returns before it in a program (and only keeps an image
///   from being unloaded otherwise), aot_cxx.cpp aborts with a message.
/// - The unwinder's own functions are reached only while a C++ exception is thrown or passed on. DriverKit's libraries
///   can't throw one, so a call means something is badly wrong.
const MISSING: [(&str, Does); 9] = [
    ("__Unwind_GetGR", Does::Stop),
    ("__Unwind_Resume", Does::Stop),
    ("__Unwind_SetGR", Does::Stop),
    ("__Unwind_SetIP", Does::Stop),
    ("___register_frame", Does::Nothing),
    ("_backtrace_symbols_fd", Does::Nothing),
    ("_dlopen", Does::Null),
    ("_unw_get_proc_info", Does::Stop),
    ("_unw_step", Does::Stop),
];

/// The stand-ins a DriverKit program needs: not those it imports itself (its libraries have them then).
pub fn missing(imported: impl Fn(&str) -> bool) -> Vec<(&'static str, Does)> {
    MISSING.into_iter().filter(|(n, _)| !imported(n)).collect()
}

/// `m27aot[` at the start makes aot_err keep the line for the crash report.
pub fn message(name: &str, prog: &str) -> String {
    format!("m27aot[{prog}]: {} called, but DriverKit has no unwinder: stopping\n", &name[1..])
}

/// The stand-ins for builds whose glue a C compiler makes (glue::dkit_object makes the same ones without).
pub fn c_source(which: &[(&'static str, Does)], prog: &str) -> String {
    let mut s = String::from("void aot_err(const char *fmt, ...);\n_Noreturn void abort(void);\n#define HID __attribute__((visibility(\"hidden\")))\n");
    for (name, does) in which {
        let n = &name[1..];
        // under a name of its own in C: some of these are builtins with another type
        s += &match does {
            Does::Nothing => format!("HID void dkit_{n}(void) __asm__(\"{name}\");\nvoid dkit_{n}(void) {{}}\n"),
            Does::Null => format!("HID void *dkit_{n}(void) __asm__(\"{name}\");\nvoid *dkit_{n}(void) {{ return 0; }}\n"),
            Does::Stop => format!("HID void dkit_{n}(void) __asm__(\"{name}\");\nvoid dkit_{n}(void) {{ aot_err(\"%s\", {:?}); abort(); }}\n", message(name, prog)),
        };
    }
    s
}

/// The program's own functions that take an `IORPC` by value, with their signature: `X::Dispatch(IORPC)`, a virtual method
/// DriverKit's `OSMetaClassBase::Invoke` calls for every message, and `X::_Dispatch(X *, IORPC)`, whose address the program
/// hands to DriverKit. Its 24 bytes come on the stack on x86_64 and as a pointer in x1 on arm64, so the plain entry gives
/// such a method whatever rsi holds as its message (IOUserDockChannelSerial: SIGSEGV at 0x14 in IORPCMessageFromMach).
/// `syms`: (name, address, n_type); dexts keep their local symbols, nothing else in the file tells these functions apart.
pub fn iorpc_entries(syms: &[(String, u64, u8)], is_entry: impl Fn(u64) -> bool) -> Vec<(u64, String)> {
    let mut out: Vec<_> = syms
        .iter()
        .filter(|(_, a, ty)| ty & 0xe0 == 0 && ty & 0xe == 0xe && is_entry(*a)) // no debugging entry, defined in a section
        .filter_map(|(n, a, _)| Some((*a, crate::bridge::iorpc_sig(n)?)))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_the_program_imports_is_left_to_its_library() {
        assert_eq!(missing(|_| false).len(), 9);
        let v = missing(|n| n == "_dlopen");
        assert!(v.len() == 8 && v.iter().all(|(n, _)| *n != "_dlopen"));
    }

    /// Both forms define exactly the stand-ins and need nothing but the runtime's aot_err and abort.
    #[cfg(feature = "cranelift")]
    #[test]
    fn the_object_defines_all_of_them() {
        use object::read::{Object, ObjectSymbol};
        let all = missing(|_| false);
        let o = crate::glue::dkit_object(&all, "a 100% dext").unwrap();
        crate::link::Obj::parse(o.clone()).unwrap();
        let o = object::File::parse(&*o).unwrap();
        let mut undef: Vec<_> = o.symbols().filter(|s| s.is_undefined()).map(|s| s.name().unwrap().to_string()).collect();
        undef.sort();
        assert_eq!(undef, ["_abort", "_aot_err"]);
        let c = c_source(&all, "a 100% dext");
        for (n, _) in all {
            assert!(o.symbols().any(|s| s.name() == Ok(n) && s.is_definition()), "{n}");
            assert!(c.contains(&format!("__asm__(\"{n}\")")), "{n}");
        }
    }

    #[test]
    fn methods_that_take_an_iorpc_are_entered_by_signature() {
        const RPC: &str = "{IORPC=^v^vII}";
        let syms: Vec<(String, u64, u8)> = [
            ("__ZN23IOUserDockChannelSerial8DispatchE5IORPC", 0x100, 0xe),
            ("__ZN23IOUserDockChannelSerial9_DispatchEPS_5IORPC", 0x200, 0xe),
            ("__ZN9IOService9_DispatchEPS_5IORPC", 0, 0x1), // imported
            ("__ZN9IOService5StartEPS_PFiP15OSMetaClassBase5IORPCE", 0x300, 0xe), // a pointer to such a function
            ("__ZN23IOUserDockChannelSerial4initEv", 0x400, 0xe),
            ("__ZN23IOUserDockChannelSerial8DispatchE5IORPC", 0x100, 0x24), // N_FUN
            ("__ZN1A8DispatchE5IORPC", 0x500, 0xe), // not a function start
        ]
        .map(|(n, a, t)| (n.to_string(), a, t))
        .into();
        let e = iorpc_entries(&syms, |a| a != 0x500);
        assert_eq!(e, [(0x100, format!("i^v{RPC}")), (0x200, format!("i^v{RPC}"))]);
        assert!(e.iter().all(|(_, s)| crate::objc::needs_typed(s)));
    }
}
