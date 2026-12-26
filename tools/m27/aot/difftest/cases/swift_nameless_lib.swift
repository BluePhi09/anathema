// The native side of swift_nameless.swift. Any? has no fixed layout for the caller, so it comes back in memory.
import Foundation
open class Finder {
    let n: Int
    public init(_ n: Int) { self.n = n }
    @inline(never) open func target(_ action: Selector, _ sender: Any?) -> Any? {
        sender.map { "\(n) \(NSStringFromSelector(action)) \($0)" }
    }
}
extension NSObject {
    @inline(never) public final func childTarget(forAction a: Selector, sender: Any?) -> Any? { sender.map { "child \(NSStringFromSelector(a)) \($0)" } }
}
public protocol Wide { func wide(_ a: Int, _ b: Int) -> (Int, Int, Int, Int, Int, Int) }
public struct Six: Wide {
    public init() {}
    @inline(never) public func wide(_ a: Int, _ b: Int) -> (Int, Int, Int, Int, Int, Int) { (a, b, a + b, a - b, a * b, 6) }
}
public func anyWide() -> any Wide { Six() }
// a C function in the same library keeps its name and its own convention
@_cdecl("plain_matrix") public func plainMatrix(_ a: Int, _ b: Int) -> CGAffineTransform {
    CGAffineTransform(a: CGFloat(a), b: CGFloat(b), c: 3, d: 4, tx: CGFloat(a + b), ty: CGFloat(a * b))
}
