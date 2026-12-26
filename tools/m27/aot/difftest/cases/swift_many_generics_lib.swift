// The native side of swift_many_generics.swift: 12 closures, 12 types and 12 witness tables, 40 words on arm64's stack.
public protocol Shown { var text: String { get } }
public final class Session {
    var parts: [() -> String] = []
    public init<A: Shown, B: Shown, C: Shown, D: Shown, E: Shown, F: Shown, G: Shown, H: Shown, I: Shown, J: Shown, K: Shown, L: Shown>(
        a: @escaping () -> A, b: @escaping (String) -> B, c: @escaping () -> C, d: @escaping (String) -> D,
        e: @escaping () -> E, f: @escaping (String) -> F, g: @escaping () -> G, h: @escaping (String) -> H,
        i: @escaping () -> I, j: @escaping (String) -> J, k: @escaping () -> K, l: @escaping (String) -> L
    ) {
        parts = [
            { a().text }, { b("b").text }, { c().text }, { d("d").text }, { e().text }, { f("f").text },
            { g().text }, { h("h").text }, { i().text }, { j("j").text }, { k().text }, { l("l").text },
        ]
    }
    public func show() -> String { parts.map { $0() }.joined(separator: " ") }
}
