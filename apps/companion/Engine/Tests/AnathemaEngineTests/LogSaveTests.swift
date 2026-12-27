import XCTest
import AnathemaKit
@testable import AnathemaEngine

/// The logs on the boot partition are root's: the helper hands over cleaned copies, the app zips them.
final class LogSaveTests: XCTestCase {
    func testTheHelpersCopiesEndUpInTheZipAndAreRemoved() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("logs-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let requests = root.appendingPathComponent("requests"), logs = root.appendingPathComponent("logs")
        for dir in [requests, logs] { try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true) }
        let paths = HelperPaths(requests: requests, status: root.appendingPathComponent("status.json"),
                                installJSON: root.appendingPathComponent("install.json"), preinstalledDaemon: root.appendingPathComponent("d"))
        let channel = HelperChannel(paths: paths, sleep: { _ in
            guard let name = (try? FileManager.default.contentsOfDirectory(atPath: requests.path))?.first(where: { $0.hasSuffix(".json") }) else { return }
            try? Data("the start log".utf8).write(to: logs.appendingPathComponent("boot.log"))
            try? Data(#"{"request":"\#(name)","read":true,"files":["boot.log"]}"#.utf8).write(to: logs.appendingPathComponent("index.json"))
        })
        let zip = try await PCLogs.save(report: "the report", into: root, channel: channel, crashFolders: [])
        let bytes = String(decoding: try Data(contentsOf: zip), as: UTF8.self)
        XCTAssertEqual(zip.pathExtension, "zip")
        XCTAssertTrue(bytes.contains("hardware-report.txt") && bytes.contains("the report"))
        XCTAssertTrue(bytes.contains("start-log.txt") && bytes.contains("the start log"))
        XCTAssertFalse(FileManager.default.fileExists(atPath: logs.appendingPathComponent("boot.log").path))
    }
}
