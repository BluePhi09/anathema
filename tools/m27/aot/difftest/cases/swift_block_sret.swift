// difftest: flags="-O -parse-as-library" lib=swift_block_sret_lib.swift:libBlockSret.dylib hide=_$s
// Blocks and @objc methods that a Swift library made, with a result in memory: their functions have no name either (or a
// Swift one), but the C convention, with the block or self as the first argument after the result's address.
import Foundation
import BlockSret

@inline(never) func same<T>(_ v: T) -> T { v }
func show(_ m: CGAffineTransform) { print(m.a, m.b, m.c, m.d, m.tx, m.ty) }
typealias Turn = @convention(c) (AnyObject, Selector, Int, Int) -> CGAffineTransform
@inline(never) func through(_ p: UnsafeRawPointer, _ o: AnyObject, _ s: Selector, _ a: Int, _ b: Int) {
    show(unsafeBitCast(p, to: Turn.self)(o, s, a, b))
}

@main struct Main {
    static func main() {
        setvbuf(stdout, nil, _IOLBF, 0)
        for i in 1...3 {
            show(same(capturing(i))(same(7), same(8)))
            show(same(plain)(same(5), same(6)))
            // a Swift function of the same library in between, and a closure whose first argument is a block
            print(same(wide)(same(capturing(i)), same(2)))
            print(same(small)(same(4)).x)
        }
        let o = same(Turner(9)), s = #selector(Turner.turn(_:_:))
        show(o.turn(same(1), same(2)))
        through(unsafeBitCast(class_getMethodImplementation(Turner.self, s)!, to: UnsafeRawPointer.self), o, s, same(3), same(4))
        through(unsafeBitCast(o.method(for: s)!, to: UnsafeRawPointer.self), o, s, same(5), same(6))
    }
}
