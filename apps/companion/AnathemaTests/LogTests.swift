import Foundation
import Testing

@Suite(.serialized) struct LogTests {
    let folder = URL.temporaryDirectory.appending(path: "anathema-log-tests-\(UUID().uuidString)")

    func log(_ name: String = "performance.log") -> PerformanceLog {
        UserDefaults.standard.removeObject(forKey: "performanceLog")
        return PerformanceLog(file: folder.appending(path: name))
    }
    func lines(_ log: PerformanceLog) -> [String] {
        ((try? String(contentsOf: log.file, encoding: .utf8)) ?? "").split(separator: "\n").map(String.init)
    }
    func load(_ processor: Double = 0.2, pressure: Int = 1) -> Load {
        var load = Load()
        load.processor = processor; load.pressure = pressure; load.memoryUsed = 8 << 30
        return load
    }

    @Test func offByItselfThenOnOffOn() {
        let log = log()
        #expect(!log.on && log.size == 0)
        log.on = true; log.on = false; log.on = true; log.on = false
        let written = lines(log)
        #expect(written.filter { $0.hasPrefix("# started") }.count == 2 && written.filter { $0 == "# stopped" }.count == 2)
        #expect(log.size > 0)
    }

    @Test func oneLineAReadingWrittenOnceAMinute() {
        let log = log()
        log.on = true
        for _ in 0..<3 { log.record(load()) }
        #expect(lines(log).isEmpty, "kept in memory first")
        for _ in 0..<3 { log.record(load()) }
        #expect(lines(log).filter { !$0.hasPrefix("#") }.count >= 4, "written without being asked")
        log.write()
        #expect(lines(log).filter { !$0.hasPrefix("#") }.count == 6)
        #expect(lines(log).last!.split(separator: ",").count == 11)
        log.on = false
    }

    @Test func slowMomentsAreCountedOnceEach() {
        let log = log()
        log.on = true
        for processor in [0.2, 0.95, 0.96, 0.97, 0.1, 0.99, 0.1] { log.record(load(processor)) }
        log.write()
        #expect(log.slowMoments == 2)
        #expect(lines(log).filter { $0.hasPrefix("! slow") }.count == 2)
        log.on = false
    }

    @Test func marking() async {
        let log = log()
        log.on = true
        log.mark()
        await until("marked") { log.slowMoments == 1 }
        #expect(lines(log).contains { $0.hasPrefix("! marked by the person at ") })
        log.on = false
    }

    @Test func deletedWhileOnItStartsAgainWithItsColumnNames() {
        let log = log()
        log.on = true
        log.record(load()); log.write()
        log.delete()
        #expect(log.slowMoments == 0)
        log.record(load()); log.write()
        #expect(lines(log).contains { $0.hasPrefix("# time, processor %") }, "numbers without names: \(lines(log))")
        log.on = false
        log.delete()
        #expect(log.size == 0 && !FileManager.default.fileExists(atPath: log.file.path))
    }

    @Test func overTheLimitTheNewestWholeLinesAndTheColumnNamesStay() throws {
        let log = log()
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var old = "# time, processor %, memory MB\n"
        var n = 0
        while old.utf8.count <= PerformanceLog.keep { old += "2026-12-01T00:00:00Z, \(n), 8000, 0, 1, 10, 1, 2, 3, 4, no\n"; n += 1 }
        try old.write(to: log.file, atomically: true, encoding: .utf8)
        log.on = true
        log.record(load()); log.write()
        let kept = lines(log)
        #expect(log.size < PerformanceLog.keep * 6 / 10)
        #expect(kept.first?.hasPrefix("# time, processor %") == true, "first line: \(kept.first ?? "")")
        #expect(kept.dropFirst().allSatisfy { $0.hasPrefix("#") || $0.split(separator: ",").count == 11 }, "a cut line")
        #expect(kept.contains { $0.hasPrefix("2026-12-01T00:00:00Z, \(n - 1),") }, "the newest old line")
        #expect(kept.last!.split(separator: ",")[1].trimmingCharacters(in: .whitespaces) == "20")
        log.on = false
    }

    @Test func aFolderThatIsMissingIsMade() {
        let log = log("deep/er/performance.log")
        log.on = true; log.write()
        #expect(!lines(log).isEmpty)
        log.on = false
    }

    @Test func aFolderThatCannotBeWrittenLosesNothing() throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: folder.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path) }
        let log = log()
        log.on = true
        log.record(load()); log.write()
        #expect(log.size == 0)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path)
        log.write()
        #expect(lines(log).contains { !$0.hasPrefix("#") }, "the lines of the time it could not write are gone")
        log.on = false
    }

    /// The clock going back changes only the dates written: the rates come from the time since the PC started.
    @Test func theFirstReadingAndAClockThatJumps() async {
        let reader = LoadReader()
        #expect(reader.read() == nil)
        try? await Task.sleep(for: .seconds(1))
        let now = reader.read()
        #expect(now != nil)
        if let now {
            #expect((0...1).contains(now.processor) && now.memoryUsed > 0 && now.memoryUsed < LoadReader.memoryTotal)
            #expect(now.diskRead >= 0 && now.diskWrite >= 0 && now.received >= 0 && now.sent >= 0)
        }
        var old = load()
        old.date = .distantPast
        #expect(PerformanceLog.line(old).split(separator: ",").count == 11)
    }
}
