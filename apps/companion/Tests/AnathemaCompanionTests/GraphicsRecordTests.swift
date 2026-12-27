import XCTest
import AnathemaKit
@testable import AnathemaCompanion

@MainActor
final class GraphicsRecordTests: XCTestCase {
    /// As persist.cpp writes it: a few lines, filled up with newlines to 512 bytes.
    func record(_ state: String, first: String = "nvclean-accel 1", hung: Int = 0) throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("accel-\(UUID().uuidString)")
        let text = "\(first)\nbuild 0123456789ab\nstate \(state)\nbad 1\nhung \(hung)\nlate 0\nwhy no picture came from the card\n"
        try Data(text.padding(toLength: 512, withPad: "\n", startingAt: 0).utf8).write(to: url)
        return url
    }

    func launch(_ url: URL, _ suite: String) async -> CompanionModel {
        let defaults = UserDefaults(suiteName: suite)!
        defaults.set(false, forKey: Preferences.autoCheckKey)
        let m = CompanionModel(appVersion: "0.1.0", provider: FixedInfo(install: InstallInfo(system: "0.1.0")),
                               compatProvider: CompatProvider(fetch: { _ in throw URLError(.notConnectedToInternet) }, cacheFile: nil),
                               checker: nil, prefs: Preferences(defaults: defaults))
        m.graphicsRecords = [url]
        await m.launch()
        return m
    }

    func testOnlyStatesTheUserWouldNoticeAreTold() throws {
        for s in ["new", "trying", "good", "ended", "", "rubbish"] { XCTAssertNil(GraphicsRecord(contentsOf: try record(s)), s) }
        for s in ["failed", "rest", "off"] { XCTAssertEqual(GraphicsRecord(contentsOf: try record(s))?.state.rawValue, s) }
        XCTAssertNil(GraphicsRecord(contentsOf: try record("off", first: "nvclean-accel 2")))
        XCTAssertNil(GraphicsRecord(contentsOf: URL(fileURLWithPath: "/nonexistent/accel")))
    }

    func testEveryDriversRecordIsRead() throws {
        XCTAssertEqual(GraphicsRecord.files.map(\.path), ["/private/var/db/nvclean.accel", "/private/var/db/anathema-hsw.accel"])
        let intel = try record("off", first: "anathema-hsw-accel 1"), nvidia = try record("failed"), missing = URL(fileURLWithPath: "/nonexistent/accel")
        XCTAssertEqual(GraphicsRecord(contentsOf: intel)?.state, .off)
        XCTAssertEqual(GraphicsRecord(contentsOf: intel)?.builtIn, true)
        XCTAssertTrue(try XCTUnwrap(GraphicsRecord(contentsOf: intel)).message.contains("logged out"))
        XCTAssertEqual(GraphicsRecord(contentsOf: nvidia)?.builtIn, false)
        // the one that stays off has a button, whichever is newer
        try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSinceNow: 60)], ofItemAtPath: nvidia.path)
        XCTAssertEqual(GraphicsRecord.worst(of: [nvidia, intel])?.state, .off)
        XCTAssertEqual(GraphicsRecord.worst(of: [missing, nvidia])?.state, .failed)
        XCTAssertNil(GraphicsRecord.worst(of: [missing]))
    }

    func testToldOncePerChange() async throws {
        let url = try record("rest"), suite = "t-\(UUID().uuidString)"
        let first = await launch(url, suite)
        XCTAssertEqual(first.graphicsNotice, GraphicsRecord(contentsOf: url)?.message)
        XCTAssertEqual(first.section, .thisMac)
        let second = await launch(url, suite)
        XCTAssertNil(second.graphicsNotice)
        try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSinceNow: 60)], ofItemAtPath: url.path)
        let third = await launch(url, suite)
        XCTAssertNotNil(third.graphicsNotice)
    }

    func testACardThatStaysOffIsShownAsLongAsItLasts() async throws {
        let url = try record("off"), suite = "t-\(UUID().uuidString)"
        for _ in 0..<2 { let m = await launch(url, suite); XCTAssertNotNil(m.graphicsNotice) }
        XCTAssertFalse(try XCTUnwrap(GraphicsRecord(contentsOf: url)).leftAlone)
        XCTAssertTrue(try XCTUnwrap(GraphicsRecord(contentsOf: try record("off", hung: 2))).leftAlone)
        XCTAssertFalse(try XCTUnwrap(GraphicsRecord(contentsOf: try record("failed", hung: 1))).leftAlone)
    }

    func testACardThatWasLostIsSaidInTheStartAfterTheRestart() throws {
        XCTAssertNil(GraphicsRecord(contentsOf: try record("lost")))        // the driver is restarting the PC
        XCTAssertEqual(GraphicsRecord(contentsOf: try record("gone"))?.state, .gone)
        // off for that reason: only the user turns it on again, so nothing may promise that an update does
        let url = try record("off")
        XCTAssertFalse(try XCTUnwrap(GraphicsRecord(contentsOf: url)).stopped)
        try (String(contentsOf: url, encoding: .utf8) + "lostoff 1\n").write(to: url, atomically: true, encoding: .utf8)
        let r = try XCTUnwrap(GraphicsRecord(contentsOf: url))
        XCTAssertTrue(r.stopped && r.message.contains("Try again"))
        XCTAssertFalse(r.hint.contains("update"))
    }

    func testTheWordsAreForPeople() {
        for s in [GraphicsRecord.State.failed, .rest, .gone, .off] { for builtIn in [false, true] {
            let r = GraphicsRecord(state: s, changed: .distantPast, builtIn: builtIn), m = r.message
            // nobody can check the power cable of the graphics in a processor
            if builtIn { for t in [m, r.hint, r.ready] { XCTAssertFalse(t.contains("card"), t) } }
            for word in ["NVClean", "Metal", "Vulkan", "WindowServer", "GPU", "acceleration", "kext"] { XCTAssertFalse(m.contains(word), "\(s): \(word)") }
        } }
    }
}
