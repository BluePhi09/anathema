// difftest: flags="-O -parse-as-library" sdkmin=15
// Values of the program's types that native generic code (Dictionary, Array, tuples, tasks ...) writes into the program's own memory
// or reads from it. The nil of a `Record?` lies in a field of the record: extra inhabitant 1 of its Optional reference, a 1 on
// arm64 and a 2 on x86_64. The callers here are generic code that isn't specialised (a cache in a framework of the program),
// what they return is read by specialised code, which has the arm64 rule built in.
import Combine
import Foundation
import Synchronization

protocol Named { var name: String { get } }
final class Node: Named, @unchecked Sendable { let name: String; init(_ n: String) { name = n } }

struct Plain: Sendable { var id: Int; var node: Node? }                 // nil of a Plain? = second nil of the reference
struct Record: @unchecked Sendable { var data: Data?; var node: NSNumber?; var when: Double } // the shape of NetNewsWire's
struct Deep: @unchecked Sendable { var id: Int; var late: (any Named)??; var text: String?? }  // with outer nils inside
enum Kind: @unchecked Sendable { case none, other, node(Node), text([Int]) }

func say(_ p: Plain?) -> String { guard let p else { return "nil" }; return "\(p.id)\(p.node?.name ?? "-")" }
func say(_ r: Record?) -> String { guard let r else { return "nil" }; return "\(r.data?.count ?? -1)/\(r.node?.intValue ?? -1)/\(r.when)" }
func say(_ d: Deep?) -> String {
    guard let d else { return "nil" }
    let a: String, b: String
    switch d.late { case .none: a = "unread"; case .some(.none): a = "no"; case .some(.some(let n)): a = n.name }
    switch d.text { case .none: b = "unread"; case .some(.none): b = "no"; case .some(.some(let s)): b = s }
    return "\(d.id):\(a):\(b)"
}
func say(_ k: Kind?) -> String {
    switch k { case nil: return "nil"; case .some(.none): return "none"; case .other: return "other"; case .node(let n): return n.name; case .text(let t): return "\(t)" }
}
func plain(_ i: Int) -> Plain { Plain(id: i, node: i % 3 == 1 ? nil : Node("n\(i)")) }
func record(_ i: Int) -> Record { Record(data: i % 2 == 1 ? nil : Data(repeating: 7, count: i + 20), node: i % 3 == 1 ? nil : NSNumber(value: i), when: Double(i)) }
func deep(_ i: Int) -> Deep {
    Deep(id: i, late: i % 3 == 0 ? .none : i % 3 == 1 ? .some(nil) : .some(Node("d\(i)")), text: i % 3 == 2 ? .none : i % 3 == 0 ? .some(nil) : .some("text that is not small \(i)"))
}
func kind(_ i: Int) -> Kind { i % 4 == 0 ? .none : i % 4 == 1 ? .other : i % 4 == 2 ? .node(Node("k\(i)")) : .text([i]) }

// ---- generic code of the program, never specialised ----
final class Box<V> { var v: V; init(_ v: V) { self.v = v } }
struct Pair<V> { var n: Int; var v: V }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func get<V>(_ d: [String: V], _ k: String) -> V? { d[k] }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func put<V>(_ d: inout [String: V], _ k: String, _ v: V?) { d[k] = v }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func update<V>(_ d: inout [String: V], _ k: String, _ v: V) -> V? { d.updateValue(v, forKey: k) }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func remove<V>(_ d: inout [String: V], _ k: String) -> V? { d.removeValue(forKey: k) }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func values<V>(_ d: [String: V]) -> [V] { d.keys.sorted().map { d[$0]! } }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func merged<V>(_ d: [String: V], _ e: [String: V]) -> [String: V] { d.merging(e) { _, b in b } }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func mapped<V>(_ d: [String: V]) -> [String: V?] { d.mapValues { Optional($0) } }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func last<V>(_ a: inout [V]) -> V? { a.popLast() }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func insert<V>(_ a: inout [V], _ v: V, _ i: Int) { a.insert(v, at: i) }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func copied<V>(_ a: [V]) -> [V] { var b = a; b.append(a[0]); b.swapAt(0, 1); return b }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func first<V>(_ a: [V], _ f: (V) -> Bool) -> V? { a.lazy.filter(f).first }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func pairs<V>(_ v: V, _ n: Int) -> [(V, Int)] { Array(repeating: (v, n), count: 2) }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func maybe<V>(_ v: V, _ yes: Bool) -> (V?, Int)? { yes ? (v, 1) : nil }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func boxed<V>(_ v: V) -> Any { v }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func cast<V>(_ a: Any, _ t: V.Type) -> V? { a as? V }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func next<V>(_ i: AnyIterator<V>) -> V? { i.next() }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func at<R, V>(_ r: R, _ k: KeyPath<R, V>) -> V { r[keyPath: k] }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func set<R, V>(_ r: inout R, _ k: WritableKeyPath<R, V>, _ v: V) { r[keyPath: k] = v }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func current<V>(_ s: CurrentValueSubject<V, Never>) -> V { s.value }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func child<V>(_ v: V?) -> V? { Mirror(reflecting: Pair(n: 1, v: v)).descendant("v") as? V }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func task<V: Sendable>(_ v: V?) async -> V? { await Task.detached { v }.value }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func group<V: Sendable>(_ v: V, _ n: Int) async -> [V?] {
    await withTaskGroup(of: V?.self) { g in
        for i in 0..<n { g.addTask { i == 0 ? nil : v } }
        var out: [V?] = []
        while let x = await g.next() { out.append(x) }
        return out
    }
}
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func resumed<V: Sendable>(_ v: V?) async -> V? { await withCheckedContinuation { $0.resume(returning: v) } }
@_semantics("optimize.sil.specialize.generic.never") @inline(never) func locked<V: Sendable>(_ d: [String: V], _ k: String) -> V? { let m = Mutex(d); return m.withLock { $0[k] } }

// the elements of an async sequence, walked by code that doesn't know its type
@inline(never) func each<S: AsyncSequence, T>(_ s: S, _ show: (T?) -> String) async -> String where S.Element == T? {
    var o = "", i = s.makeAsyncIterator()
    while let x = try? await i.next() { o += show(x) + " " }
    return o + "end"
}
// Known to be wrong (KNOWN-ISSUES E11): Combine passes on a struct that has a `T??` field itself. Named on the command line
// ("deep sunk") they still run.
let open: Set = ["deep sunk", "deep published", "deep wrapped", "deep operated"]
// ---- specialised for each type ----
@inline(__always) func drive<T: Sendable>(_ what: String, _ make: (Int) -> T, _ show: @escaping (T?) -> String) async {
    func wanted(_ step: String) -> Bool { only == nil ? !open.contains(what + " " + step) : only == step }
    func run(_ step: String, _ f: () -> String) { if wanted(step) { print(what, step, f()); fflush(stdout) } }
    func arun(_ step: String, _ f: () async -> String) async { if wanted(step) { print(what, step, await f()); fflush(stdout) } }
    var d: [String: T] = [:]
    for i in 0..<5 { d["k\(i)"] = make(i) } // the program's own code fills it
    let list = { (a: [T]) -> String in a.map { show($0) }.joined(separator: " ") }
    run("get") { ["k0", "k1", "k4", "none"].map { show(get(d, $0)) }.joined(separator: " ") }
    run("put") { var e = d; put(&e, "k1", nil); put(&e, "k9", make(1)); put(&e, "x", nil); return "\(e.count) \(show(e["k1"])) \(show(e["k9"])) \(show(get(e, "k1")))" }
    run("update") { var e = d; return "\(show(update(&e, "k1", make(7)))) \(show(update(&e, "new", make(4)))) \(show(e["k1"]))" }
    run("remove") { var e = d; return "\(show(remove(&e, "k2"))) \(show(remove(&e, "k2"))) \(e.count)" }
    run("values") { list(values(d)) }
    run("merged") { let e = merged(d, ["k0": make(8), "z": make(1)]); return ["k0", "k1", "z", "no"].map { show(e[$0]) }.joined(separator: " ") }
    run("mapped") { let e = mapped(d); return ["k0", "k1", "no"].map { if let x = e[$0] { show(x) } else { "absent" } }.joined(separator: " ") }
    let a = (0..<5).map(make)
    run("last") { var b = a, s = ""; while let x = last(&b) { s += show(x) + " " }; return s }
    run("insert") { var b = a; insert(&b, make(1), 2); insert(&b, make(6), 0); return list(b) }
    run("copied") { list(copied(a)) }
    run("first") { var n = 0; let x = first(a) { _ in n += 1; return n == 2 }; return "\(show(x)) \(show(first(a) { _ in false }))" }
    run("pairs") { pairs(a[1], 5).map { show($0.0) + "\($0.1)" }.joined(separator: " ") }
    run("maybe") { [maybe(a[1], true), maybe(a[1], false)].map { if let x = $0 { show(x.0) } else { "absent" } }.joined(separator: " ") }
    run("cast") { [boxed(a[1]), boxed(a[2]), boxed("a string")].map { show(cast($0, T.self)) }.joined(separator: " ") }
    run("next") { let i = AnyIterator(a.makeIterator()); var s = ""; while let x = next(i) { s += show(x) + " " }; return s }
    run("at") { let p = Pair<T?>(n: 1, v: nil), q = Pair<T?>(n: 1, v: a[1]), r = Box<T?>(nil); return "\(show(at(p, \.v))) \(show(at(q, \.v))) \(show(at(r, \.v)))" }
    run("set") { var p = Pair<T?>(n: 1, v: a[0]); let r = Pair<T?>(n: 1, v: a[1]); set(&p, \.v, nil); let one = show(p.v); set(&p, \.v, r.v); return "\(one) \(show(p.v))" }
    run("current") { let s = CurrentValueSubject<T?, Never>(nil); let x = show(current(s)); s.value = a[1]; return "\(x) \(show(current(s))) \(show(s.value))" }
    run("sunk") { var o = ""; let c = a.publisher.map { $0 }.sink { o += show($0) + " " }; c.cancel(); return o }
    run("sent") { let p = PassthroughSubject<T?, Never>(); var o = ""; let c = p.filter { _ in true }.sink { o += show($0) + " " }; p.send(a[1]); p.send(nil); p.send(a[0]); c.cancel(); return o }
    run("child") { "\(show(child(a[1]))) \(show(child(T?.none)))" }
    run("locked") { "\(show(locked(d, "k1"))) \(show(locked(d, "no")))" }
    await arun("task") { "\(show(await task(a[1]))) \(show(await task(T?.none)))" }
    await arun("group") { (await group(a[1], 3)).map(show).sorted().joined(separator: " ") }
    await arun("published") { await each([a[1], nil, a[0]].publisher.values, show) }
    await arun("wrapped") { await each(a.publisher.values.map { $0 as T? }, show) }
    await arun("operated") { await each([a[1], nil, a[0]].publisher.values.map { $0 }, show) }
    await arun("streamed") { await each(AsyncStream(T?.self) { c in c.yield(a[1]); c.yield(nil); c.finish() }.map { $0 }, show) }
    await arun("resumed") { "\(show(await resumed(a[1]))) \(show(await resumed(T?.none)))" }
}
nonisolated(unsafe) var only = CommandLine.arguments.count > 2 ? CommandLine.arguments[2] : nil

@main struct Main {
    static func main() async {
        let t = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : ""
        if t == "" || t == "plain" { await drive("plain", plain) { say($0) } }
        if t == "" || t == "record" { await drive("record", record) { say($0) } }
        if t == "" || t == "deep" { await drive("deep", deep) { say($0) } }
        if t == "" || t == "kind" { await drive("kind", kind) { say($0) } }
        if t == "" || t == "string" { await drive("string", { i -> String? in i % 3 == 1 ? nil : "s\(i)" }) { $0 == nil ? "nil" : ($0! ?? "-") } }
        if t == "" || t == "object" { await drive("object", { i -> Node? in i % 3 == 1 ? nil : Node("o\(i)") }) { $0 == nil ? "nil" : ($0!?.name ?? "-") } }
    }
}
