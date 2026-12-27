import Foundation
import Testing

/// Measurements against this Mac's own tools. Only when asked for: `TEST_RUNNER_MEASURE=1`.
@Suite(.serialized) struct MeasureTests {
    nonisolated static let asked = ProcessInfo.processInfo.environment["MEASURE"] != nil

    private func run(_ tool: String, _ arguments: [String]) -> Task<String, Never> {
        Task.detached {
            let process = Process(), pipe = Pipe()
            process.executableURL = URL(filePath: tool); process.arguments = arguments; process.standardOutput = pipe
            try? process.run()
            let data = pipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            return String(decoding: data, as: UTF8.self)
        }
    }

    @Test(.enabled(if: asked)) func theNumbersAgainstTheSystemsOwnTools() async throws {
        let reader = LoadReader()
        for round in 1...3 {
            _ = reader.read()
            let top = run("/usr/bin/top", ["-l", "2", "-s", "5", "-n", "0"])
            let iostat = run("/usr/sbin/iostat", ["-d", "-K", "-w", "5", "-c", "2"])
            try await Task.sleep(for: .seconds(5.4))
            let load = try #require(reader.read())
            let vm = await run("/usr/bin/vm_stat", []).value
            print("MEASURE round \(round): app processor \(Int(load.processor * 100))%, memory \(load.memoryUsed / 1_048_576) MB, swap \(load.swap / 1_048_576) MB, disk \(Int((load.diskRead + load.diskWrite) / 1024)) KB/s")
            for line in await top.value.split(separator: "\n") where line.hasPrefix("CPU usage") || line.hasPrefix("PhysMem") { print("MEASURE top: \(line)") }
            for line in await iostat.value.split(separator: "\n") { print("MEASURE iostat: \(line)") }
            func pages(_ key: String) -> Int64 {
                Int64(vm.split(separator: "\n").first { $0.hasPrefix(key) }?.split(separator: ":").last?.trimmingCharacters(in: CharacterSet(charactersIn: " .")) ?? "") ?? 0
            }
            let used = (pages("Anonymous pages") - pages("Pages purgeable") + pages("Pages wired down") + pages("Pages occupied by compressor")) * Int64(getpagesize())
            print("MEASURE vm_stat: used \(used / 1_048_576) MB")
        }
    }

    private func processorSeconds() -> Double {
        var use = rusage(); getrusage(RUSAGE_SELF, &use)
        return Double(use.ru_utime.tv_sec + use.ru_stime.tv_sec) + Double(use.ru_utime.tv_usec + use.ru_stime.tv_usec) / 1e6
    }

    /// The log on and nothing else, for two minutes, then the same two minutes with it off.
    @Test(.enabled(if: asked), .timeLimit(.minutes(6))) func whatTheLogCosts() async throws {
        let file = URL.temporaryDirectory.appending(path: "cost-\(UUID().uuidString).log")
        UserDefaults.standard.removeObject(forKey: "performanceLog")
        let log = PerformanceLog(file: file)
        for on in [false, true, false, true] {
            log.on = on
            let before = processorSeconds()
            try await Task.sleep(for: .seconds(60))
            print("MEASURE cost, log \(on ? "on" : "off"): \(String(format: "%.4f", (processorSeconds() - before) / 60 * 100))% of one core")
        }
        // and one reading with the list of busy programs, as when the PC is slow
        let reader = LoadReader()
        _ = reader.read()
        var before = processorSeconds()
        for _ in 0..<200 { _ = reader.read() }
        print("MEASURE one reading: \(String(format: "%.2f", (processorSeconds() - before) / 200 * 1000)) ms")
        before = processorSeconds()
        for _ in 0..<50 { _ = reader.busiest() }
        print("MEASURE busiest programs: \(String(format: "%.2f", (processorSeconds() - before) / 50 * 1000)) ms")
        log.on = false
        try? FileManager.default.removeItem(at: file)
    }
}
