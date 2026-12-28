import Foundation
import XCTest
@testable import AnathemaEngine

final class HandoverTests: XCTestCase {
    func testOnlyTheVersionThatIsAwaitedSaysItStarted() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("handover-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let pending = folder.appendingPathComponent("app-pending.json"), marker = folder.appendingPathComponent(".launched")

        Handover.confirmLaunch(version: "0.2.0", pending: pending, marker: marker)
        XCTAssertFalse(FileManager.default.fileExists(atPath: marker.path), "nothing is waiting")
        try Data(#"{"version":"0.3.0","previous":"0.2.0"}"#.utf8).write(to: pending)
        Handover.confirmLaunch(version: "0.2.0", pending: pending, marker: marker)
        XCTAssertFalse(FileManager.default.fileExists(atPath: marker.path), "another version is awaited")
        Handover.confirmLaunch(version: "0.3.0", pending: pending, marker: marker)
        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), "0.3.0")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path).sorted(), [".launched", "app-pending.json"])
    }

    func testSelfCheckFindsWhatCameWithTheApp() {
        XCTAssertTrue(Handover.selfCheck())
    }
}
