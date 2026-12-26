// The native side of swift_block_sret.swift.
import Foundation
public typealias Make = @convention(block) (Int, Int) -> CGAffineTransform
@inline(never) func matrix(_ n: Int, _ a: Int, _ b: Int) -> CGAffineTransform {
    CGAffineTransform(a: CGFloat(n), b: CGFloat(a), c: CGFloat(b), d: 4, tx: CGFloat(a + b), ty: CGFloat(a * b))
}
@inline(never) public func capturing(_ n: Int) -> Make { { matrix(n, $0, $1) } }
public let plain: Make = { matrix(0, $0, $1) }
public let small: @convention(block) (Int) -> CGPoint = { CGPoint(x: CGFloat($0), y: 1) }
public let wide: (Make, Int) -> (Int, Int, Int, Int, Int, CGFloat) = { ($1, $1 + 1, $1 + 2, $1 + 3, $1 + 4, $0($1, 1).a) }
public final class Turner: NSObject {
    let n: Int
    public init(_ n: Int) { self.n = n }
    @inline(never) @objc public dynamic func turn(_ a: Int, _ b: Int) -> CGAffineTransform { matrix(n, a, b) }
}
