// difftest: flags="-O -parse-as-library" sdkmin=15 lib=swift_native_tasks_lib.swift:libNativeTasks.dylib
// Task groups and async streams of native code, while the program's runtime is in the process: the end of such a sequence, the
// outer nil of a T??, has to stay as x86_64 numbers it. Finder died of a 1 there (swift_retain(1) in DesktopServicesUI's task
// group, when Spotlight's panel opened). The same sequences read by the program are here too: those need arm64's number.
import Foundation
import NativeTasks

func stream<T: Sendable>(_ v: T, late: Bool) -> AsyncStream<T?> { // late: the reader waits already when the end comes
    AsyncStream { c in
        let fill: @Sendable () -> Void = { c.yield(v); c.yield(nil); c.finish() }
        if late { Task.detached { try? await Task.sleep(nanoseconds: 3_000_000); fill() } } else { fill() }
    }
}
@inline(never) func own<T: Sendable>(_ s: AsyncStream<T?>, _ show: (T) -> String) async -> String {
    var a: [String] = []
    for await x in s { a.append(x.map(show) ?? "nil") }
    return a.joined(separator: " ") + " end"
}
@inline(never) func ownGroup(_ slow: Bool) async -> String {
    await withTaskGroup(of: [Int]?.self) { g in
        for i in 0..<3 { g.addTask { if slow { try? await Task.sleep(nanoseconds: 3_000_000) }; return i == 1 ? nil : [i] } }
        if !slow { try? await Task.sleep(nanoseconds: 3_000_000) }
        var a: [String] = []
        for await x in g { a.append(x.map { "\($0)" } ?? "nil") }
        return a.sorted().joined(separator: " ") + " end"
    }
}
@main struct Main {
    static func main() async {
        setvbuf(stdout, nil, _IOLBF, 0)
        for slow in [false, true] {
            print("own group", slow, await ownGroup(slow))
            print("own stream", slow, await own(stream([1], late: slow)) { "\($0)" }, await own(stream(K(2), late: slow)) { "\($0.n)" })
            print("array", slow, await groupArray(slow))
            print("string", slow, await groupString(slow))
            print("class", slow, await groupClass(slow))
            print("any P", slow, await groupP(slow))
            print("error", slow, await groupError(slow))
            print("dictionary", slow, await groupDictionary(slow))
            print("streams", slow, await readArrays(stream([1], late: slow)), await readClasses(stream(K(2), late: slow)), await readP(stream(K(3) as any P, late: slow)))
        }
        print("throwing", (try? await throwing()) ?? "threw")
        print("child of the program", await groupOf { i in await Task.yield(); return i == 0 ? nil : [i] })
        print("native streams", await own(arrays()) { "\($0)" }, await own(classes()) { "\($0.n)" })
    }
}
