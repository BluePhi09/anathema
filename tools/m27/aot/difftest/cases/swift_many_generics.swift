// difftest: flags="-O -parse-as-library" lib=swift_many_generics_lib.swift:libManyGenerics.dylib
// A generic function with more stack words than its name was thought to allow: the last witness tables did not arrive, and
// Control Center died whenever an app used the camera.
import ManyGenerics

struct One: Shown { var n: Int; var text: String { "one\(n)" } }
struct Two: Shown { var s: String; var text: String { "two-\(s)" } }

@main struct Main {
    static func main() {
        let n = CommandLine.arguments.count
        let s = Session(
            a: { One(n: n) }, b: { Two(s: $0) }, c: { Two(s: "c") }, d: { Two(s: $0 + "!") }, e: { One(n: n + 4) }, f: { Two(s: $0) },
            g: { Two(s: "g") }, h: { Two(s: $0) }, i: { One(n: n + 8) }, j: { Two(s: $0) }, k: { Two(s: "k") }, l: { Two(s: $0) })
        print(s.show())
    }
}
