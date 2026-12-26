// difftest: flags="-O -parse-as-library" lib=swift_nameless_lib.swift:libNameless.dylib hide=_$s
// Swift functions with a result in memory, called through a pointer, in a library whose symbol table has no Swift names
// (all of Apple's): taken for C functions they got every argument one place late. Reminders crashed at each Command-Q.
import Foundation
import Nameless

typealias Matrix = @convention(c) (Int, Int) -> CGAffineTransform
@inline(never) func same<T>(_ v: T) -> T { v }
// as the program's @objc thunks do: one helper for several methods, which gets the function to call
@inline(never) func ask(_ o: NSObject, _ a: Selector, _ s: Any?, _ f: (NSObject, Selector, Any?) -> Any?) -> String { f(o, a, s).map { "\($0)" } ?? "nil" }
@inline(never) func own(_ o: NSObject, _ a: Selector, _ s: Any?) -> Any? { s.map { "own \($0)" } }
final class Mine: Finder {
    override func target(_ action: Selector, _ sender: Any?) -> Any? { super.target(action, sender).map { "mine \($0)" } }
}

@main struct Main {
    static func main() {
        setvbuf(stdout, nil, _IOLBF, 0)
        let o = NSObject(), sel = same(NSSelectorFromString("toggleAutomaticallyFillTheWindow:"))
        for s in [same(nil), same("text"), same(42)] as [Any?] {
            print(ask(o, sel, s) { $0.childTarget(forAction: $1, sender: $2) }, "|", ask(o, sel, s, own))
            for f in same([Finder(1), Mine(2)]) { print(f.target(sel, s) ?? "nil") }
        }
        print(anyWide().wide(same(7), same(3)))
        let m = unsafeBitCast(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "plain_matrix"), to: Matrix.self)(same(5), same(6))
        print(m.a, m.b, m.c, m.d, m.tx, m.ty)
    }
}
