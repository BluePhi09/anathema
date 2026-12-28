import AnathemaKit
import Foundation
import XCTest
@testable import AnathemaEngine

final class HandoverTests: XCTestCase {
    func testOnlyTheVersionThatIsAwaitedSaysItStarted() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("handover-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let pending = folder.appendingPathComponent("app-pending.json"), marker = folder.appendingPathComponent(".launched")

        XCTAssertEqual(Handover.confirmLaunch(version: "0.2.0", pending: pending, marker: marker), .notThisStart)
        XCTAssertFalse(FileManager.default.fileExists(atPath: marker.path), "nothing is waiting")
        try Data(#"{"version":"0.3.0","previous":"0.2.0"}"#.utf8).write(to: pending)
        Handover.confirmLaunch(version: "0.2.0", pending: pending, marker: marker)
        XCTAssertFalse(FileManager.default.fileExists(atPath: marker.path), "another version is awaited")
        XCTAssertEqual(Handover.confirmLaunch(version: "0.3.0", pending: pending, marker: folder.appendingPathComponent("gone/.launched")), .failed)
        XCTAssertEqual(Handover.confirmLaunch(version: "0.3.0", pending: pending, marker: marker), .written)
        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), "0.3.0")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path).sorted(), [".launched", "app-pending.json"])
    }

    func testTheNewHelperIsStartedOnceTheOldOneIsDone() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("handover-\(UUID().uuidString)", isDirectory: true)
        let paths = HelperPaths(requests: folder.appendingPathComponent("requests"), status: folder.appendingPathComponent("status.json"),
                                installJSON: folder.appendingPathComponent("install.json"), preinstalledDaemon: folder.appendingPathComponent("daemon.plist"))
        let fm = FileManager.default
        try fm.createDirectory(at: paths.requests, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: folder) }
        try Data("{}".utf8).write(to: paths.appPending)
        func files() -> [String] { (try? fm.contentsOfDirectory(atPath: paths.requests.path)) ?? [] }

        var waits: [Double] = []
        await Handover.startNewHelper(paths: paths) { waits.append($0) }
        XCTAssertEqual(waits.reduce(0, +), 60, "the old helper never came to an end")
        XCTAssertEqual(files().filter { $0.hasSuffix(".tmp") }, [])

        waits = []
        await Handover.startNewHelper(paths: paths) {
            waits.append($0)
            if waits.count == 2 { try? fm.removeItem(at: paths.appPending) }
            if $0 == 15 { XCTAssertTrue(files().contains { $0.hasPrefix(".") && $0.hasSuffix(".tmp") }, "nothing for launchd to see") }
        }
        XCTAssertEqual(waits, [0.5, 0.5, 15])
        XCTAssertEqual(files(), [], "cleaned up")
    }

    func testSelfCheckFindsWhatCameWithTheApp() {
        XCTAssertTrue(Handover.selfCheck())
    }
}
