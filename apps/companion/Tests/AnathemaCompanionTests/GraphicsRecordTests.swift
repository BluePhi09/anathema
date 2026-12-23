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
        m.graphicsRecord = url
        await m.launch()
        return m
    }

    func testOnlyStatesTheUserWouldNoticeAreTold() throws {
        for s in ["new", "trying", "good", "ended", "", "rubbish"] { XCTAssertNil(GraphicsRecord(contentsOf: try record(s)), s) }
        for s in ["failed", "rest", "off"] { XCTAssertEqual(GraphicsRecord(contentsOf: try record(s))?.state.rawValue, s) }
        XCTAssertNil(GraphicsRecord(contentsOf: try record("off", first: "nvclean-accel 2")))
        XCTAssertNil(GraphicsRecord(contentsOf: URL(fileURLWithPath: "/nonexistent/accel")))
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

    func testTheWordsAreForPeople() {
        for s in [GraphicsRecord.State.failed, .rest, .off] {
            let m = GraphicsRecord(state: s, changed: .distantPast).message
            for word in ["NVClean", "Metal", "Vulkan", "WindowServer", "GPU", "acceleration", "kext"] { XCTAssertFalse(m.contains(word), "\(s): \(word)") }
        }
    }
}
