import AppKit
import AnathemaKit
import AnathemaUI

/// --mock and --mock-update=none|available|fail|installing|installed|failed|undo. Mock mode never touches the network.
/// --snapshots DIR (with --mock) writes every screen as a PNG and quits.
struct LaunchOptions {
    var mock: MockUpdateVariant?
    var snapshotDir: String?
    /// `--large` draws the snapshots at the biggest text size, `--dark` with the Mac in Dark Mode.
    var large = false
    var dark = false

    init(_ arguments: [String]) {
        if arguments.contains("--mock") { mock = .available }
        for a in arguments where a.hasPrefix("--mock-update=") {
            mock = MockUpdateVariant(rawValue: String(a.dropFirst("--mock-update=".count))) ?? .available
        }
        if let i = arguments.firstIndex(of: "--snapshots"), i + 1 < arguments.count { snapshotDir = arguments[i + 1] }
        large = arguments.contains("--large")
        dark = arguments.contains("--dark")
    }
}

// Before anything else: the updater runs this as root, with no screen.
if CommandLine.arguments.contains("--self-check") { exit(SelfCheck.run() ? 0 : 1) }

// A person quit while the app was being updated: the old app asks the new one to report to the helper, no window.
if CommandLine.arguments.contains(ConfirmUpdate.argument) {
    if let version = AppVersion.current { ConfirmUpdate.write(paths: .system, version: version) }
    exit(0)
}

let options = LaunchOptions(CommandLine.arguments)

// CoreText through the shared UI library: the brand fonts ship inside the app and SwiftUI cannot register font files.
AppFonts.register()

if CommandLine.arguments.contains(DailyCheck.argument) {
    CheckProgram.run(CheckProgram { DailyCheck.real(show: $0) })
} else if let dir = options.snapshotDir {
    guard options.mock != nil else {
        FileHandle.standardError.write(Data("--snapshots only works together with --mock\n".utf8))
        exit(2)
    }
    Task { @MainActor in
        // AppKit: ImageRenderer needs an application object to exist before it can draw.
        _ = NSApplication.shared
        if options.dark { NSApp.appearance = NSAppearance(named: .darkAqua) }
        Snapshots.large = options.large
        Snapshots.dark = options.dark
        await Snapshots.renderAll(to: dir)
        exit(0)
    }
    RunLoop.main.run()
} else {
    AppContext.model = CompanionBuild.make(mock: options.mock)
    if CommandLine.arguments.contains(ShowUpdates.argument) { AppContext.model.section = .updates }
    ShowUpdates.listen()
    CompanionApp.main()
}
