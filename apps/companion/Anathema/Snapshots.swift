#if DEBUG
import SwiftUI

/// `Anathema -snapshots FOLDER` draws pages without showing a window, saves them as PNG and quits. For tests.
/// It draws the made up PC. With `-real YES` it draws this one.
enum Snapshots {
    static var folder: URL? {
        guard let i = CommandLine.arguments.firstIndex(of: "-snapshots"), i + 1 < CommandLine.arguments.count else { return nil }
        return URL(filePath: CommandLine.arguments[i + 1])
    }

    static func take() async {
        guard let folder else { return }
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let log = PerformanceLog(file: folder.appending(path: "test.log"))
        let real = UserDefaults.standard.bool(forKey: "real")
        let model = real ? PCModel(source: RealSource()) : PCModel.preview
        if real {
            await model.load()
            await model.openDrivers()
        }
        let only = UserDefaults.standard.string(forKey: "only")     // -only Performance
        for page in [Page.yourPC] + model.sidebar.flatMap(\.self) + [.updates, .startup, .menuBar] + model.questions.map({ .question($0.title) }) {
            if let only, only != page.title { continue }
            model.go(page)
            await save(RootView().environment(model).environment(log), CGSize(width: Look.window, height: 1000), after: page == .performance ? 12 : 0.6, folder, page.title)
        }
        if only == nil || only == "Drivers" {
            let pc = Demo(), files = DemoSource.driverFiles
            func picture(_ name: String) async {
                await save(DriversPage().formStyle(.grouped).environment(pc).environment(log), CGSize(width: 508, height: 900), after: 0.5, folder, name)
            }
            pc.go(.drivers)
            await picture("Drivers empty")
            pc.tryDriver(files[0]); await picture("Drivers waiting")
            pc.restartForDrivers(); await picture("Drivers trying")
            pc.keepDriver(pc.facts.addedDrivers[0]); pc.tryDriver(files[1]); pc.driverStartedBadly()
            await picture("Drivers kept and left out")
            UserDefaults.standard.set(true, forKey: "showTestDrivers")
            let other = Demo(); other.go(.drivers)
            await save(DriversPage().formStyle(.grouped).environment(other).environment(log), CGSize(width: 508, height: 900), after: 0.5, folder, "Drivers with test")
            UserDefaults.standard.removeObject(forKey: "showTestDrivers")
            other.look(at: other.needs(withTest: true)[0].drivers[0], for: other.needs(withTest: true)[0].part)
            for (i, looking) in [other.lookingAt!, .found(files[2]), .found(files[4])].enumerated() {
                await save(DriverSheet(looking: looking).environment(other), nil, after: 0.4, folder, "Drivers sheet \(i + 1)")
            }
        }
        await save(MenuBarView().environment(model).environment(log), nil, after: 3, folder, "menu")
        NSApp.terminate(nil)
    }

    private static func save(_ view: some View, _ size: CGSize?, after seconds: Double, _ folder: URL, _ name: String) async {
        let host = NSHostingView(rootView: AnyView(view.environment(\.scenePhase, .active).background(Color(nsColor: .windowBackgroundColor))))
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size ?? host.fittingSize), styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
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
#endif
