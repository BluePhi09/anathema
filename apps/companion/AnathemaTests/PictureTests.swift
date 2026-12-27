import SwiftUI
import Testing

/// Pages drawn without showing a window, for looking at. Only when a folder is given:
/// `TEST_RUNNER_PICTURES=/some/folder xcodebuild … test -only-testing:AnathemaTests/PictureTests`
@Suite struct PictureTests {
    nonisolated static let folder = ProcessInfo.processInfo.environment["PICTURES"].map { URL(filePath: $0) }
    static let pcs = ["Dell OptiPlex 9020", "ASUSTeK", "Nothing Works", "Everything Works", "PC with no cards", "Three systems", "ASUS ROG Flow", "HP Pavilion", "Lenovo IdeaCentre"]

    @Test(.enabled(if: folder != nil)) func everyPage() async throws {
        let folder = Self.folder!
        for name in Self.pcs {
            for (look, type) in [("light", DynamicTypeSize.large), ("dark", .large), ("largest", .accessibility5)] {
                let demo = Demo(Preset.named(name)), log = PerformanceLog(file: folder.appending(path: "test.log"))
                let out = folder.appending(path: "\(name.prefix(12))/\(look)")
                try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
                let parts = demo.sidebar[0]
                var pages: [Page] = [.yourPC] + parts + [.general, .updates, .startup, .menuBar, .usbInstaller, .help]
                pages.append(.question(demo.questions[0].title))
                for page in pages {
                    demo.go(page)
                    await save(RootView().environment(demo).environment(log), CGSize(width: Look.window, height: 1000), look, type, page == .performance ? 2.5 : 0.25, out, page.title)
                }
                await save(MenuBarView().environment(demo).environment(log), nil, look, type, 1.5, out, "menu")
            }
        }
    }

    /// The states that come from doing something.
    @Test(.enabled(if: folder != nil)) func everyState() async throws {
        let out = Self.folder!.appending(path: "states")
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        let log = PerformanceLog(file: out.appending(path: "test.log"))
        func draw(_ demo: Demo, _ page: Page, _ name: String) async {
            demo.go(page)
            await save(RootView().environment(demo).environment(log), CGSize(width: Look.window, height: 1000), "light", .large, 0.25, out, name)
        }
        var demo = Demo()
        demo.startUpdate(demo.updates); try await Task.sleep(for: .seconds(1)); await draw(demo, .updates, "installing")
        await until("ready") { demo.updateStep == .ready }
        await draw(demo, .updates, "restart to finish")
        demo.situation = .offline; await draw(demo, .updates, "restart to finish, offline")
        demo = Demo(); demo.situation = .offline
        for page in [Page.yourPC, .updates, .usbInstaller] { await draw(demo, page, "offline \(page.title)") }
        demo = Demo(); demo.situation = .loading
        for page in [Page.yourPC, .updates] { await draw(demo, page, "loading \(page.title)") }
        demo = Demo(); demo.situation = .problem
        for page in [Page.yourPC, .part("Sound")] { await draw(demo, page, "broken \(page.title)") }
        demo = Demo(); demo.saves = []; demo.usbDrives = []
        for page in [Page.updates, .usbInstaller] { await draw(demo, page, "empty \(page.title)") }
        demo = Demo(); demo.driversOff = ["Sound"]; await draw(demo, .part("Sound"), "driver off before restart")
        demo.restarted(); await draw(demo, .part("Sound"), "driver off after restart")
        demo = Demo(); demo.usbDrives = [USBDrive("SanDisk Ultra", bytes: 32_000_000_000, holds: "Nothing"), USBDrive("SanDisk Ultra", bytes: 8_000_000_000, holds: "Photos")]
        demo.makeInstaller(onto: demo.usbDrives[0], version: "0.1.3"); try await Task.sleep(for: .seconds(2.5)); await draw(demo, .usbInstaller, "writing")
        await until("done") { demo.flashStep == .done }
        await draw(demo, .usbInstaller, "written")
        demo = Demo(); demo.startWith = Demo.ask; await draw(demo, .startup, "ask every time")
    }

    private func save(_ view: some View, _ size: CGSize?, _ look: String, _ type: DynamicTypeSize, _ seconds: Double, _ folder: URL, _ name: String) async {
        let host = NSHostingView(rootView: AnyView(view.environment(\.scenePhase, .active).dynamicTypeSize(type).background(Color(nsColor: .windowBackgroundColor))))
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size ?? host.fittingSize), styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: look == "dark" ? .darkAqua : .aqua)
        window.contentView = host
        window.setFrameOrigin(CGPoint(x: -20_000, y: 0))
        window.orderBack(nil)
        try? await Task.sleep(for: .seconds(seconds))
        host.layoutSubtreeIfNeeded()
        if let picture = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
            host.cacheDisplay(in: host.bounds, to: picture)
            try? picture.representation(using: .png, properties: [:])?.write(to: folder.appending(path: name.replacing("/", with: "-") + ".png"))
        }
        window.orderOut(nil)
    }
}
