import AppKit
import ServiceManagement
import AnathemaKit
import AnathemaUI

enum HelperAvailability: Equatable, Sendable {
    case ready
    /// The user has to switch the helper on in System Settings, Login Items.
    case needsApproval
    case unavailable(String)
}

/// The root helper's registration, behind a protocol so tests and mock mode fake it.
protocol UpdateHelper: Sendable {
    /// Registers the helper if that has not happened yet and says whether it can be used now.
    func prepare() -> HelperAvailability
    func openApprovalSettings()
}

/// ServiceManagement: the launch daemon's plist is inside the app, registered only when an update is installed. It runs
/// the root owned helper in /Library/Anathema, never one inside /Applications.
struct SMAppServiceHelper: UpdateHelper {
    static let plistName = "net.summyt.anathema.updater.plist"
    /// An image may preinstall the daemon. Then there is nothing to register.
    var preinstalled: URL = HelperPaths.system.preinstalledDaemon
    var installed: URL = HelperPaths.system.installedHelper
    /// Where installations up to 0.1.3 have the job until the helper moves it. Registering then would make a second job of one label.
    var legacy = URL(fileURLWithPath: "/Library/LaunchDaemons/net.summyt.anathema.updater.plist")

    func prepare() -> HelperAvailability {
        if [preinstalled, legacy].contains(where: { FileManager.default.fileExists(atPath: $0.path) }) { return .ready }
        // registering a daemon with nothing to run would only end in a ten minute wait
        guard FileManager.default.fileExists(atPath: installed.path) else { return .unavailable("the installer service is not installed on this Mac") }
        let service = SMAppService.daemon(plistName: Self.plistName)
        if service.status == .notRegistered || service.status == .notFound {
            do { try service.register() } catch {
                // register() also throws when the user still has to approve it, so the status decides.
                if service.status != .requiresApproval { return .unavailable(error.localizedDescription) }
            }
        }
        switch service.status {
        case .enabled: return .ready
        case .requiresApproval: return .needsApproval
        case .notRegistered: return .unavailable("the installer service is not registered")
        case .notFound: return .unavailable("the installer service is missing from this app")
        @unknown default: return .unavailable("unknown service state")
        }
    }

    func openApprovalSettings() { SMAppService.openSystemSettingsLoginItems() }
}

protocol Restarter: Sendable {
    /// True when macOS accepted the request.
    func restart() -> Bool
}

/// The restart Apple event ('rrst') sent to loginwindow: native, no scripting.
struct LoginWindowRestarter: Restarter {
    func restart() -> Bool {
        let target = NSAppleEventDescriptor(bundleIdentifier: "com.apple.loginwindow")
        let event = NSAppleEventDescriptor(eventClass: AEEventClass(kCoreEventClass), eventID: AEEventID(kAERestart), targetDescriptor: target,
                                           returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
        guard let desc = event.aeDesc else { return false }
        return AESendMessage(desc, nil, AESendMode(kAENoReply), kAEDefaultTimeout) == noErr
    }
}

/// Swapping the running app for the one just installed.
protocol AppSwitcher: Sendable {
    /// Opens the app once this process has ended. Two copies running at once leave a second icon in the Dock.
    func openAfterQuit() async -> Bool
    /// Starts the new app without a window so that it can report to the helper. For when the person is quitting.
    func confirmNewApp() async
    @MainActor func quit()
}

struct WorkspaceAppSwitcher: AppSwitcher {
    var app = URL(fileURLWithPath: "/Applications/Anathema.app")

    /// $1 is the process to wait for, at most a minute, and $2 the app.
    static let waitThenOpen = """
    n=0; while kill -0 "$1" 2>/dev/null; do n=$((n+1)); [ $n -lt 300 ] || exit 0; sleep 0.2; done
    /usr/bin/open "$2" || { sleep 2; /usr/bin/open "$2"; }
    """

    func openAfterQuit() async -> Bool {
        guard FileManager.default.isExecutableFile(atPath: app.appendingPathComponent("Contents/MacOS/Anathema").path) else { return false }
        let shell = Process()
        shell.executableURL = URL(fileURLWithPath: "/bin/sh")
        shell.arguments = ["-c", Self.waitThenOpen, "sh", String(ProcessInfo.processInfo.processIdentifier), app.path]
        return (try? shell.run()) != nil
    }

    func confirmNewApp() async {
        let new = Process()
        new.executableURL = app.appendingPathComponent("Contents/MacOS/Anathema")
        new.arguments = [ConfirmUpdate.argument]
        guard (try? new.run()) != nil else { return }
        // a copy that does not know the argument would open a window and stay
        for _ in 0..<150 where new.isRunning { try? await Task.sleep(for: .milliseconds(200)) }
        if new.isRunning { new.terminate() }
    }

    @MainActor func quit() { NSApplication.shared.terminate(nil) }
}

/// `Anathema --self-check`: the updater runs this on a new copy before it swaps it in. No window, no AppKit UI.
enum SelfCheck {
    /// The fonts and the hardware database load from wherever this copy of the app is.
    static func run() -> Bool {
        AppFonts.register()
        guard AppFonts.allLoaded, let file = CompatProvider.defaultBundledFile, let data = try? Data(contentsOf: file) else { return false }
        return (try? Compat.decode(data)) != nil
    }
}

/// Everything installing needs from outside the model.
struct UpdateServices: Sendable {
    var helper: any UpdateHelper
    var restarter: any Restarter
    var stager: UpdateStager
    var channel: HelperChannel
    /// `~/Library/Caches/Anathema/updates`. Each version gets a fresh folder inside it.
    var cacheRoot: URL
    var app: any AppSwitcher = WorkspaceAppSwitcher()
    var installer: any InstallerOpener = AnathemaInstaller()
    /// Read on this Mac for matching drivers, never sent anywhere.
    var hardware: @Sendable () -> HardwareSnapshot = { HardwareSnapshot.read() }
    /// The daily check. nil in tests and mock mode.
    var checkJob: CheckJob?
    var bootTime: @Sendable () -> Date? = { UpdateServices.systemBootTime() }
    var wait: @Sendable (TimeInterval) async -> Void = { try? await Task.sleep(for: .seconds($0)) }

    /// One after the other: launchctl takes a moment, and quick clicks on the switch must end in the last state.
    private static let jobQueue = DispatchQueue(label: "net.summyt.anathema.check-job", qos: .utility)

    func setCheckJob(_ on: Bool) {
        guard let checkJob else { return }
        Self.jobQueue.async { checkJob.set(on: on) }
    }

    static func systemBootTime() -> Date? {
        var time = timeval()
        var size = MemoryLayout<timeval>.stride
        guard sysctlbyname("kern.boottime", &time, &size, nil, 0) == 0, time.tv_sec > 0 else { return nil }
        return Date(timeIntervalSince1970: TimeInterval(time.tv_sec))
    }

    static func real(paths: HelperPaths = .system) -> UpdateServices {
        UpdateServices(helper: SMAppServiceHelper(preinstalled: paths.preinstalledDaemon, installed: paths.installedHelper), restarter: LoginWindowRestarter(),
                       stager: UpdateStager(), channel: HelperChannel(paths: paths),
                       cacheRoot: (FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
                                   ?? FileManager.default.temporaryDirectory).appendingPathComponent("Anathema/updates", isDirectory: true),
                       checkJob: CheckJob())
    }
}

/// Plain words for the Updates screen.
enum UpdateText {
    static func appStep(_ step: String?) -> String {
        switch step {
        case "write": return "Unpacking the new app"
        case "check": return "Trying the new app"
        default: return Self.step(step)
        }
    }

    static func step(_ step: String?) -> String {
        switch step {
        case "verify": return "Checking the files"
        case "copy": return "Copying the files"
        case "write": return "Writing the startup files"
        case "swap": return "Switching to the new version"
        case "check": return "Making sure everything is in place"
        default: return "Working"
        }
    }

    /// "2026-12-15" as a long date. Anything else is shown as written.
    static func released(_ s: String, locale: Locale = .current) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "yyyy-MM-dd"; f.timeZone = TimeZone(identifier: "UTC")
        guard let d = f.date(from: s) else { return s }
        return d.formatted(Date.FormatStyle(date: .long, time: .omitted, locale: locale, timeZone: TimeZone(identifier: "UTC")!))
    }

    static func day(_ d: Date, locale: Locale = .current) -> String {
        d.formatted(Date.FormatStyle(date: .long, time: .omitted, locale: locale))
    }

    static func time(_ d: Date, locale: Locale = .current) -> String {
        d.formatted(Date.FormatStyle(date: .abbreviated, time: .shortened, locale: locale))
    }
}
