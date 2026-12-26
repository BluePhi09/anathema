// The native side of swift_native_tasks.swift: task groups and streams that native code makes and reads itself, with elements that
// are Optionals. "No more elements" is the outer nil of a T??, and this side's compiler compares it with x86_64's number, a 2.
public final class K: Sendable { public let n: Int; public init(_ n: Int) { self.n = n } }
public protocol P: Sendable { var id: Int { get } }
extension K: P { public var id: Int { n } }
public enum Bad: Error { case no }

// `slow`: the group is waited for before its child has ended (the child's end writes the element), else after
@inline(__always) func pause(_ n: Int) async { for _ in 0..<n { await Task.yield() } }
@inline(__always) func walk<T: Sendable>(_ v: T, _ slow: Bool, _ show: (T) -> String) async -> String {
    var o = ""
    await withTaskGroup(of: T?.self) { g in
        for i in 0..<3 { g.addTask { if slow { try? await Task.sleep(nanoseconds: 3_000_000) }; return i == 1 ? nil : v } }
        if !slow { try? await Task.sleep(nanoseconds: 3_000_000) }
        var a: [String] = []
        for await x in g { a.append(x.map(show) ?? "nil") }
        o = a.sorted().joined(separator: " ")
    }
    return o + " end"
}
@inline(__always) func walkThrowing<T: Sendable>(_ v: T, _ show: @Sendable (T) -> String) async throws -> String {
    try await withThrowingTaskGroup(of: T?.self) { g in
        g.addTask { v }
        var o = ""
        while let x = try await g.next() { o += (x.map(show) ?? "nil") + " " }
        return o + "end"
    }
}
@inline(__always) func walkStream<T: Sendable>(_ s: AsyncStream<T?>, _ show: (T) -> String) async -> String {
    var a: [String] = []
    for await x in s { a.append(x.map(show) ?? "nil") }
    return a.joined(separator: " ") + " end"
}
@inline(never) public func groupArray(_ slow: Bool) async -> String { await walk([1, 2], slow) { "\($0)" } }
@inline(never) public func groupString(_ slow: Bool) async -> String { await walk("a string that has no room in the words", slow) { $0 } }
@inline(never) public func groupClass(_ slow: Bool) async -> String { await walk(K(5), slow) { "\($0.n)" } }
@inline(never) public func groupP(_ slow: Bool) async -> String { await walk(K(6) as any P, slow) { "\($0.id)" } }
@inline(never) public func groupError(_ slow: Bool) async -> String { await walk(Bad.no as any Error, slow) { "\($0)" } }
@inline(never) public func groupDictionary(_ slow: Bool) async -> String { await walk(["a": 1], slow) { "\($0)" } }
@inline(never) public func throwing() async throws -> String {
    try await walkThrowing([3], { "\($0)" }) + ", " + walkThrowing(K(7), { "\($0.n)" }) + ", " + walkThrowing(K(8) as any P, { "\($0.id)" })
}
// the program makes the stream, fills it and ends it
@inline(never) public func readArrays(_ s: AsyncStream<[Int]?>) async -> String { await walkStream(s) { "\($0)" } }
@inline(never) public func readClasses(_ s: AsyncStream<K?>) async -> String { await walkStream(s) { "\($0.n)" } }
@inline(never) public func readP(_ s: AsyncStream<(any P)?>) async -> String { await walkStream(s) { "\($0.id)" } }
// a child of the program's in a group of this side
@inline(never) public func groupOf(_ f: @escaping @Sendable (Int) async -> [Int]?) async -> String {
    await withTaskGroup(of: [Int]?.self) { g in
        for i in 0..<3 { g.addTask { await f(i) } }
        var a: [String] = []
        for await x in g { a.append(x.map { "\($0)" } ?? "nil") }
        return a.sorted().joined(separator: " ") + " end"
    }
}
// a stream of this side, for the program to read
public func arrays() -> AsyncStream<[Int]?> { AsyncStream { c in c.yield([4]); c.yield(nil); c.finish() } }
public func classes() -> AsyncStream<K?> { AsyncStream { c in Task.detached { await pause(20); c.yield(K(4)); c.yield(nil); await pause(20); c.finish() } } }
