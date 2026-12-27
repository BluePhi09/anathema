import AppKit
import Observation
import AnathemaKit
import AnathemaUI

enum UpdateStatus: Equatable, Sendable {
    case unchecked, checking, upToDate
    case available(AvailableUpdate)
    case couldNotCheck
}

/// Why an install or an undo stopped, in words for the user, with the technical text for Details.
struct UpdateFailure: Equatable, Sendable {
    var message: String
    var todo: String
    var details: String
    /// What "Try again" repeats.
    var retry: HelperAction = .apply
}

/// Where an install or an undo is. `idle` means the Updates screen shows the result of the check.
enum InstallPhase: Equatable, Sendable {
    case idle
    case preparing
    case needsApproval
    case downloading(done: Int, total: Int)
    case verifying
    /// A whole update: the helper makes the new files. `message` is its own words.
    case makingFiles(message: String, progress: Double)
    case paused(version: String)
    /// Everything is made. What is left takes a restart.
    case ready(version: String)
    case installing(step: String?, progress: Double)
    case installed(version: String)
    case rollingBack(step: String?, progress: Double)
    case rolledBack
    case failed(UpdateFailure)

    var busy: Bool {
        switch self {
        case .preparing, .downloading, .verifying, .makingFiles, .installing, .rollingBack: return true
        default: return false
        }
    }
}

/// The optional kinds of update an admin has turned on: the same file the root helper reads, with the same rules.
struct FeatureFile {
    var url = URL(fileURLWithPath: "/Library/Anathema/features.json")
    var ownerOK: (uid_t) -> Bool = { $0 == 0 }

    /// True only for a `true` under `key` in a small plain file that root owns and nobody else can write.
    func isOn(_ key: String) -> Bool {
        let max = 64 * 1024
        let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        guard fd >= 0 else { return false }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        var st = stat()
        guard fstat(fd, &st) == 0, st.st_mode & S_IFMT == S_IFREG, ownerOK(st.st_uid), st.st_mode & 0o022 == 0, st.st_size < max,
              let data = try? file.read(upToCount: max),
              let flags = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let value = flags[key] as? NSNumber else { return false }
        // a JSON true, not the number 1
        return CFGetTypeID(value) == CFBooleanGetTypeID() && value.boolValue
    }
}

/// The only setting (on by default), and which finished job has already been reported.
struct Preferences {
    static let autoCheckKey = "checkForUpdatesAutomatically"
    static let textSizes: [Double] = [1, 1.15, 1.3]
    /// Off until driver updates have passed an install test. Keys of the feature file, not of the preferences.
    static let driverUpdatesKey = "EnableDriverUpdates"
    static let buildUpdatesKey = "EnableMacOSBuildUpdates"
    static let wantedBuildKey = "wantedMacOSBuild"
    var defaults: UserDefaults
    var features = FeatureFile()

    var driverUpdates: Bool { features.isOn(Self.driverUpdatesKey) }
    var buildUpdates: Bool { features.isOn(Self.buildUpdatesKey) }

    /// The drivers version last handed to the installer. The helper's own record is readable by root only.
    var stagedDrivers: String? {
        get { defaults.string(forKey: "stagedDriversVersion") }
        nonmutating set { defaults.set(newValue, forKey: "stagedDriversVersion") }
    }

    /// The newest drivers version ever handed to the helper. Kept when they are removed: the helper refuses it and older.
    var driversHighWater: String? {
        get { defaults.string(forKey: "driversHighWater") }
        nonmutating set { defaults.set(newValue, forKey: "driversHighWater") }
    }

    /// The macOS build last asked of the installer. It outlives the app, so it can still be cancelled.
    var wantedBuild: String? {
        get { defaults.string(forKey: Self.wantedBuildKey) }
        nonmutating set { defaults.set(newValue, forKey: Self.wantedBuildKey) }
    }

    var textSize: Double {
        get { min(Self.textSizes.last!, max(1, defaults.object(forKey: "textSize") as? Double ?? 1)) }
        nonmutating set { defaults.set(newValue, forKey: "textSize") }
    }

    /// The whole update that was begun, so that it can go on after the app was closed.
    var startedWhole: String? {
        get { defaults.string(forKey: "startedWholeUpdate") }
        nonmutating set { defaults.set(newValue, forKey: "startedWholeUpdate") }
    }

    var autoCheck: Bool {
        get { defaults.object(forKey: Self.autoCheckKey) as? Bool ?? true }
        nonmutating set { defaults.set(newValue, forKey: Self.autoCheckKey) }
    }

    /// The "at" of the last result from status.json the user was told about.
    var toldResult: Date? {
        get { defaults.object(forKey: "toldUpdateResult") as? Date }
        nonmutating set { defaults.set(newValue, forKey: "toldUpdateResult") }
    }

    /// When the graphics record the user was told about was written.
    var toldGraphics: Date? {
        get { defaults.object(forKey: "toldGraphics") as? Date }
        nonmutating set { defaults.set(newValue, forKey: "toldGraphics") }
    }
}

/// The button that lets a graphics card that is switched off be tried again.
enum GraphicsRetry: Equatable, Sendable { case none, offered, working, ready, needsApproval, failed }

/// The sheet with the list of logs. A new value each time, so `.sheet(item:)` shows it fresh.
struct LogSheet: Identifiable {
    let id = UUID()
    var bundle: LogBundle
}

@Observable @MainActor
final class CompanionModel {
    let appVersion: String
    let provider: any SystemInfoProvider
    let compatProvider: CompatProvider
    let checker: UpdateChecker?
    let appChecker: UpdateChecker?
    var appStatus: UpdateStatus = .unchecked
    var appInstall: AppInstallPhase = .idle
    /// The new app could not be opened: the helper is about to put the old one back, so there is no second try yet.
    var appRetryHeld = false
    /// A quit held back until the app update is finished, and what lets it go on. Replaceable in tests.
    @ObservationIgnored var quitWaiting = false
    @ObservationIgnored var handingOver = false
    @ObservationIgnored var endHeldQuit: () -> Void = { NSApp.reply(toApplicationShouldTerminate: true) }
    let driversChecker: UpdateChecker?
    var driversStatus: DriversStatus = .unchecked
    var driversPhase: HandoffPhase = .idle
    var buildPhase: HandoffPhase = .idle
    /// The last thing asked of the helper for each, which is what "Continue" and "Try again" repeat.
    @ObservationIgnored var driversAction: HelperAction = .stageDrivers
    @ObservationIgnored var buildAction: HelperAction = .wantBuild
    /// Counts up when the free space has to be looked at again (roomToFree), which draws the page anew.
    var roomLookedAt = 0
    /// macOS would not open the installer.
    var installerOpenFailed = false
    /// Anything the root helper is being asked to do, or about to be.
    var busy: Bool { install.busy || appInstall.busy || driversPhase.busy || buildPhase.busy }
    /// Something that went wrong while the app was closed, shown on the Updates screen.
    var notice: String?
    /// The desktop is drawn without the graphics card, shown on the first screen.
    var graphicsNotice: String?
    /// "Try again" under it: only when the card stays off.
    var graphicsRetry: GraphicsRetry = .none
    var graphicsHint = GraphicsRecord.retryHint
    var graphicsReady = GraphicsRecord.retryReady
    @ObservationIgnored var graphicsRecords = GraphicsRecord.files
    @ObservationIgnored private var readLastResult = false
    let prefs: Preferences
    /// AppKit: SwiftUI has no "show this file in Finder" action (openURL only opens). Replaceable in tests.
    let reveal: (URL) -> Void
    let home: URL
    let desktop: URL
    let now: () -> Date
    var services: UpdateServices?

    var section: Pane = .thisMac
    var info: SystemInfo = .empty
    let probe: any HardwareProbe
    var snapshot: PCSnapshot?
    /// The hardware report, once the button was pressed. Already cleaned.
    var report: String?
    var reportCopied = false
    var reportSaved: URL?
    var reportError: String?
    var compat: Compat?
    var update: UpdateStatus = .unchecked
    var lastChecked: Date?
    /// The signed manifest of the available update, once it has been downloaded and verified.
    var manifest: UpdateManifest?
    var install: InstallPhase = .idle
    /// The restart request was refused: the screen then says to use the Apple menu.
    var restartFailed = false
    var logSheet: LogSheet?
    var collectingLogs = false
    var logSaved: URL?
    var logError: String?
    let problems = KnownProblem.load()
    var openProblem: String?
    var timeZone = TimeZone.current.identifier
    var terminalNote: String?
    /// Replaceable in tests.
    @ObservationIgnored var openTerminal: () -> Bool = { Terminal.open() }
    /// The file of the sheet that is being read.
    var openLog: String?
    @ObservationIgnored var crashFolders: [URL]?
    /// How long to wait for the helper. Mock mode has nobody to answer.
    /// The helper cleans up to 2 MB of each log before it hands them over, which takes a slow PC a while: at 30
    /// seconds the app gave up on a helper that was still at work, and the zip had no logs.
    @ObservationIgnored var logTimeout: TimeInterval = 300
    /// "Stop" was pressed and the helper hasn't stopped yet.
    var stopping = false
    /// This start is the one after an update of the app: what an earlier version remembers of its checks doesn't count.
    @ObservationIgnored private var afterAppUpdate = false
    /// A page no browser could open: the report screen shows its link to copy instead.
    var unopenedLink: URL?
    /// Snapshots only: the row whose Details start open.
    @ObservationIgnored var openDetails: String?

    /// Stored in UserDefaults, so it is computed. The two calls tell Observation when it is read and changed.
    var autoCheck: Bool {
        get { access(keyPath: \.autoCheck); return prefs.autoCheck }
        set {
            withMutation(keyPath: \.autoCheck) { prefs.autoCheck = newValue }
            services?.setCheckJob(newValue)
        }
    }

    /// "Bigger text" in the View menu. The fonts read it, so the window is drawn again when it changes.
    var textSize: Double = 1 {
        didSet { AppFonts.textScale = textSize; prefs.textSize = textSize }
    }

    func changeTextSize(_ step: Int) {
        let i = Preferences.textSizes.firstIndex(of: textSize) ?? 0
        textSize = Preferences.textSizes[min(Preferences.textSizes.count - 1, max(0, i + step))]
    }

    init(appVersion: String, provider: any SystemInfoProvider, compatProvider: CompatProvider, checker: UpdateChecker?,
         appChecker: UpdateChecker? = nil, driversChecker: UpdateChecker? = nil, prefs: Preferences,
         reveal: @escaping (URL) -> Void = { NSWorkspace.shared.activateFileViewerSelecting([$0]) },
         home: URL = FileManager.default.homeDirectoryForCurrentUser,
         desktop: URL = FileManager.default.urls(for: .desktopDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Desktop"),
         now: @escaping () -> Date = { Date() }, services: UpdateServices? = nil, probe: any HardwareProbe = RealHardwareProbe()) {
        self.probe = probe
        self.appVersion = appVersion; self.provider = provider; self.compatProvider = compatProvider; self.checker = checker
        self.appChecker = appChecker; self.driversChecker = driversChecker
        self.prefs = prefs; self.reveal = reveal; self.home = home; self.desktop = desktop; self.now = now; self.services = services
        textSize = prefs.textSize
        AppFonts.textScale = textSize
    }

    // MARK: hardware

    var verdicts: any HardwareVerdicts {
        compat.map { HwdbVerdicts(compat: $0, host: FixedHostCPU(info.host)) } ?? EventStatusVerdicts()
    }
    var rows: [CheckRow] { verdicts.rows(for: info.parts) }
    var hardwareText: String { Summary.hardware(info: info, appVersion: appVersion, rows: rows) }

    /// The registry and sysctl reads run off the main actor, so the window never waits for them.
    func loadHardware() async {
        let provider = provider
        info = await Task.detached(priority: .userInitiated) { provider.read() }.value
        compat = await compatProvider.load()
        await readParts()
    }

    func readParts() async {
        let (probe, info, version) = (probe, info, appVersion)
        snapshot = await Task.detached(priority: .userInitiated) { probe.snapshot(info: info, appVersion: version) }.value
    }

    func workRows(_ s: PCSnapshot) -> [WorkRow] {
        var rows = [WorkRow(title: "Processor", name: s.processor, id: nil, state: .working)]
        if s.memory > 0 { rows.append(WorkRow(title: "Memory", name: Safety.formatSize(Int(s.memory)), id: nil, state: .working)) }
        rows += Parts.all(s).map {
            WorkRow(title: $0.kind.title, name: $0.bus == "USB" ? "USB device" : $0.name, id: "\($0.bus) \($0.id)", state: $0.state)
        }
        return rows
    }

    // MARK: hardware report

    /// Reads the PC again, so that what was plugged in since counts.
    func makeReport() async {
        await readParts()
        guard let s = snapshot else { return }
        let probe = probe
        report = await Task.detached(priority: .userInitiated) { HardwareReport.text(s, scrubber: probe.identity()) }.value
        reportCopied = false; reportSaved = nil; reportError = nil
    }

    func copyReport(to pasteboard: NSPasteboard = .general) {
        guard let report else { return }
        pasteboard.clearContents()
        reportCopied = pasteboard.setString(report, forType: .string)
    }

    func saveReport() {
        guard let report else { return }
        let url = DesktopFile.free(desktop, "Anathema hardware report", "txt", date: now())
        do {
            try Data(report.utf8).write(to: url, options: .withoutOverwriting)
            reportSaved = url; reportError = nil
            reveal(url)
        } catch {
            reportError = "The file could not be saved to your Desktop."
        }
    }

    // MARK: updates

    /// Runs on launch. Does nothing at all when the switch is off.
    func launch() async {
        await loadHardware()
        // only now is the app known to work, which is what the helper is waiting to hear
        if confirmLaunch() {
            afterAppUpdate = true
            // the system's own update is often the next step, so the person lands where it is offered
            section = .updates
        }
        showLastResult()
        showGraphics()
        resetBuild()
        if autoCheck { await checkForUpdates(manual: false) }
        // after that check: launchd starts a new job at once, and it must find that today is done
        services?.setCheckJob(autoCheck)
        await resumeWhole()
    }

    /// What status.json says about a job that ended while nobody was looking. Read once.
    private func showLastResult() {
        guard !readLastResult, let services else { return }
        readLastResult = true
        guard let data = try? Data(contentsOf: services.channel.paths.status), let s = HelperStatus.parse(data), let at = s.at else { return }
        let version = s.version ?? ""
        switch s.state {
        case .failed where s.action == .applyApp:
            if s.message.contains("did not start, so") {
                tell("The app was not updated. Version \(version) did not start, so your previous version was put back.", at: at)
            } else {
                tell(s.message.isEmpty ? "The app was not updated." : s.message, at: at)
            }
        // found at a start, not after a click
        case .failed where s.action == .apply && s.message.contains("is not finished yet"):
            tell(s.message, at: at)
        // an undo the user asked for is "rolled-back" too
        case .rolledBack where s.message.contains("did not start"):
            tell(info.install.map { "The last update did not start, so Anathema went back to version \(InstallInfo.shown($0.system)). Your files were not touched." } ?? s.message, at: at)
        // the loader went on without the new drivers, or a startup file was damaged: the helper says which
        case .rolledBack where !s.message.isEmpty && !s.message.hasPrefix("Went back to"):
            tell(s.message, at: at)
        case .rolledBack where s.message.contains("was interrupted"):
            tell("The update was interrupted, so Anathema went back to the version before it. Your files were not touched. You can install it again.", at: at)
        case .done where s.action == .apply && !version.isEmpty && install == .idle:
            if let boot = services.bootTime(), at > boot { install = .installed(version: version) }
        default:
            break
        }
    }

    /// Said once per change, not at every start while basic graphics stay on.
    private func showGraphics() {
        guard let r = GraphicsRecord.worst(of: graphicsRecords) else { return }
        // a card that stays off is a state with a way out, so it is shown as long as it lasts
        guard r.state == .off || prefs.toldGraphics != r.changed else { return }
        prefs.toldGraphics = r.changed
        graphicsNotice = r.message
        graphicsHint = r.hint
        graphicsReady = r.ready
        if r.state == .off && services != nil { graphicsRetry = .offered }
    }

    /// Asks the helper to forget that the card failed. The driver looks at the next start.
    func retryGraphics() async {
        guard let services, !busy, graphicsRetry != .none, graphicsRetry != .working, graphicsRetry != .ready else { return }
        graphicsRetry = .working
        switch services.helper.prepare() {
        case .ready: break
        case .needsApproval: graphicsRetry = .needsApproval; return
        case .unavailable: graphicsRetry = .failed; return
        }
        do {
            let (_, at) = try services.channel.write(HelperRequest(action: .retryGraphics))
            let end = try await services.channel.wait(for: .retryGraphics, since: at) { _ in }
            graphicsRetry = end.state == .done ? .ready : .failed
        } catch {
            graphicsRetry = .failed
        }
    }

    private func tell(_ text: String, at: Date) {
        guard prefs.toldResult != at else { return }
        prefs.toldResult = at
        notice = text
        section = .updates
    }

    /// Both checks: the system first, then the app.
    func checkForUpdates(manual: Bool) async {
        guard !busy else { return }
        await checkForSystemUpdate(manual: manual)
        await checkForAppUpdate(manual: manual)
        await checkForDrivers(manual: manual)
        noteCheck()
    }

    private func checkForSystemUpdate(manual: Bool) async {
        guard let checker else { return }
        if manual { update = .checking; buildPhase = .idle }
        manifest = nil
        switch await checker.outcome(useCache: !manual && !afterAppUpdate) {
        case .available(let u):
            update = .available(u)
            lastChecked = now()
            await previewManifest(u, manual: manual)
        case .upToDate: update = .upToDate; lastChecked = now()
        case .failed: update = manual ? .couldNotCheck : .unchecked
        }
        resetBuild()
    }

    /// The manifest is signed, so it can be read and checked before any click: it gives the size and the notes.
    private func previewManifest(_ u: AvailableUpdate, manual: Bool) async {
        guard let services, let assets = u.assets else { return }
        do {
            manifest = try await services.stager.loadManifest(assets: assets, expectedVersion: u.version, installed: info.install?.system).manifest
        } catch {
            // A silent launch check stays silent. A button press says what is wrong.
            if manual { install = .failed(Self.failure(error, retry: .apply)) }
        }
    }

    // MARK: install and undo

    var canUndo: Bool { info.install?.previous != nil && services != nil && !busy }

    /// What the person has to know before going back.
    var undoWarning: String {
        let first = "Save your work first: your Mac restarts by itself when this is done. Your files are not touched."
        guard info.install?.previous?.keychain == true else { return first }
        return first + "\n\nPasswords saved since the update will be missing afterwards, because the earlier version can't read them. "
            + "They are not deleted: your Mac keeps them in a separate file. Write down any new ones you need."
            + "\n\nYour apps go on with what they saved last. What they had before the update is kept in your home folder, in Library/Anathema/Kept. "
            + "If an app looks empty afterwards, its data is still in Library/Containers."
    }
    var undoVersion: String? { info.install?.previous.map { InstallInfo.shown($0.system) } }

    /// Downloads, verifies and installs the available update through the root helper.
    func installUpdate() async {
        // another macOS build is never installed as an ordinary update, the screen says why
        guard let services, case .available(let u) = update, !busy, buildOffer == nil else { return }
        // the disk may have filled up since the page was drawn, and tells nobody: without this the click did nothing at all
        guard roomToFree == nil else { roomLookedAt += 1; return }
        restartFailed = false
        notice = nil
        install = .preparing
        guard await prepareHelper(services) else { return }
        guard let assets = u.assets else {
            install = .failed(UpdateFailure(message: "This update cannot be installed from here.", todo: "Open the update page for another way.",
                                            details: "the release lists no files", retry: .apply))
            return
        }
        do {
            let dir = services.cacheRoot.appendingPathComponent(u.version, isDirectory: true)
            let staged = try await services.stager.stage(assets: assets, expectedVersion: u.version, installed: info.install?.system, into: dir, keep: true) { [self] p in
                await stageProgress(p)
            }
            manifest = staged.manifest
            // the check may not have read the manifest, so look again
            if let mac = buildOffer {
                install = .failed(UpdateFailure(message: "This update is for macOS \(mac.version) (\(mac.build)), which this Mac does not run yet.",
                                                todo: "Nothing was installed.", details: "running build \(info.macOSBuild)"))
                return
            }
            // fetched now, not when the update was offered: it may have been withdrawn since
            try await clearance(checker, for: u.version).write(into: staged.dir)
            if staged.manifest.whole {
                try await prepareWhole(services, staged: staged.dir, version: u.version)
                return
            }
            install = .installing(step: nil, progress: 0)
            let (_, at) = try services.channel.write(HelperRequest(action: .apply, staged: staged.dir.path))
            let end = try await services.channel.wait(for: .apply, since: at) { [self] s in await helperProgress(s, action: .apply) }
            if end.state == .done {
                install = .installed(version: u.version)
                await reloadInfo()
            } else {
                install = .failed(Self.helperFailure(end, retry: .apply))
            }
        } catch is CancellationError {
            install = .idle
        } catch {
            if error as? RevocationError == .withdrawn { update = .unchecked; manifest = nil }
            install = .failed(Self.failure(error, retry: .apply))
        }
    }

    /// Throws unless a fresh list of withdrawn updates says `version` may be applied.
    func clearance(_ checker: UpdateChecker?, for version: String) async throws -> SignedRevocations {
        guard let checker else { throw RevocationError.unavailable("no update check") }
        return try await checker.clearance(for: version)
    }

    /// Asks the helper to put the previous version back.
    func undoLastUpdate() async {
        guard let services, canUndo else { return }
        restartFailed = false
        notice = nil
        install = .preparing
        guard await prepareHelper(services, retry: .rollback) else { return }
        do {
            install = .rollingBack(step: nil, progress: 0)
            let (_, at) = try services.channel.write(HelperRequest(action: .rollback))
            let end = try await services.channel.wait(for: .rollback, since: at) { [self] s in await helperProgress(s, action: .rollback) }
            if end.state == .rolledBack || end.state == .done {
                install = .rolledBack
                await reloadInfo()
                // after a whole update old and new programs are mixed until the Mac restarts, so it does at once
                restartNow()
            } else {
                install = .failed(Self.helperFailure(end, retry: .rollback))
            }
        } catch is CancellationError {
            install = .idle
        } catch {
            install = .failed(Self.failure(error, retry: .rollback))
        }
    }

    /// Repeats what failed.
    func tryAgain() async {
        guard case .failed(let f) = install else { return }
        install = .idle
        if f.retry == .rollback { await undoLastUpdate() } else if case .available = update { await installUpdate() } else { await checkForUpdates(manual: true) }
    }

    func openApprovalSettings() { services?.helper.openApprovalSettings() }

    /// The restart button. When macOS refuses, the screen says to use the Apple menu.
    func restartNow() {
        restartFailed = !(services?.restarter.restart() ?? false)
    }

    private func prepareHelper(_ services: UpdateServices, retry: HelperAction = .apply) async -> Bool {
        switch services.helper.prepare() {
        case .ready: return true
        case .needsApproval: install = .needsApproval; return false
        case .unavailable(let why):
            install = .failed(UpdateFailure(message: "Anathema could not start the update.", todo: "Restart your Mac and try again.",
                                            details: why, retry: retry))
            return false
        }
    }

    func stageProgress(_ p: StageProgress) {
        switch p {
        case .verifyingManifest, .verifyingFiles: install = .verifying
        case .downloading(let done, let total): install = .downloading(done: done, total: total)
        }
    }

    func helperProgress(_ s: HelperStatus, action: HelperAction) {
        guard s.state == .working else { return }
        install = action == .rollback ? .rollingBack(step: s.step, progress: s.progress) : .installing(step: s.step, progress: s.progress)
    }

    func reloadInfo() async {
        let provider = provider
        info = await Task.detached(priority: .userInitiated) { provider.read() }.value
    }

    static func failure(_ error: Error, retry: HelperAction) -> UpdateFailure {
        switch error {
        case let e as RevocationError:
            return UpdateFailure(message: e.plain, todo: "Nothing was installed.", details: e.technical, retry: retry)
        case StageError.full(let needs):
            return .full(needs: needs, details: StageError.full(needs: needs).technical, retry: retry)
        case let e as StageError:
            return UpdateFailure(message: e.plain, todo: "Nothing was installed. Try again later.", details: e.technical, retry: retry)
        case HelperError.timedOut:
            return UpdateFailure(message: "Anathema could not start the update.", todo: "Restart your Mac and try again.",
                                 details: "no result in status.json after 10 minutes", retry: retry)
        case HelperError.cannotWriteRequest(let why):
            return UpdateFailure(message: "Anathema could not start the update.", todo: "Restart your Mac and try again.",
                                 details: why, retry: retry)
        default:
            return UpdateFailure(message: "The update could not be installed.", todo: "Try again. If it keeps happening, tell us in Report.",
                                 details: error.localizedDescription, retry: retry)
        }
    }

    static func helperFailure(_ s: HelperStatus, retry: HelperAction) -> UpdateFailure {
        var lines = ["state: \(s.state.rawValue)"]
        if let step = s.step { lines.append("step: \(step)") }
        if !s.message.isEmpty { lines.append(s.message) }
        let what = retry == .rollback ? "The previous version could not be put back." : "The update could not be installed."
        // the helper's own reason is plain words ("not enough free space"), so it leads when there is one
        return UpdateFailure(message: s.message.isEmpty ? what : s.message,
                             todo: s.message.isEmpty ? "Press Try again. If it keeps happening, tell us in Report." : "If it keeps happening, tell us in Report.",
                             details: lines.joined(separator: "\n"), retry: retry)
    }

    // MARK: pages to open (the views open them with the openURL action)

    var releasePageURL: URL {
        if case .available(let u) = update { return u.page }
        return Links.releaseNotes
    }
    var problemURL: URL { IssueURLs.problem(appVersion: appVersion, info: info, rows: rows) }
    var hardwareIssueURL: URL { IssueURLs.hardware(info: info, parts: verdicts.parts(for: info.parts)) }

    func openPage(_ url: URL, hasBrowser: (URL) -> Bool = { NSWorkspace.shared.urlForApplication(toOpen: $0) != nil },
                  open: (URL, @escaping @Sendable (Bool) -> Void) -> Void) {
        unopenedLink = nil
        guard hasBrowser(url) else { unopenedLink = url; return }
        // LaunchServices answers on a queue of its own: a closure Swift takes for main-actor code quits the app there
        open(url) { [weak self] accepted in
            if !accepted { Task { @MainActor [weak self] in self?.unopenedLink = url } }
        }
    }

    func copyLink(_ url: URL) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(url.absoluteString, forType: .string)
    }

    // MARK: logs

    /// Gathers and cleans everything, then shows the list. Nothing is saved yet.
    func collectLogs() async {
        guard !collectingLogs else { return }
        collectingLogs = true
        defer { collectingLogs = false }
        await makeReport()
        guard let report else { return }
        var system: [String: Data]?
        // the helper does one thing at a time: an update comes first
        if let services, !busy, services.helper.prepare() == .ready {
            system = await SystemLogs(channel: services.channel, timeout: logTimeout).fetch()
        }
        let folders = crashFolders ?? LogFiles.crashFolders(home: home)
        let (probe, now, found) = (probe, now(), system)
        let bundle = await Task.detached(priority: .userInitiated) {
            LogBundle.make(report: report, system: found, crashes: LogFiles.crashReports(in: folders, now: now), scrubber: probe.identity())
        }.value
        logSaved = nil; logError = nil; openLog = nil
        logSheet = LogSheet(bundle: bundle)
    }

    func openTimeZoneTerminal(pasteboard: NSPasteboard = .general) {
        guard let command = Terminal.timeZoneCommand(timeZone) else {
            terminalNote = "Choose a time zone first."
            return
        }
        pasteboard.clearContents()
        pasteboard.setString(command, forType: .string)
        terminalNote = openTerminal() ? "Copied. Paste it into Terminal with Command V."
            : "Copied. Open Terminal from Applications, Utilities, then paste with Command V."
    }

    func saveLogs() {
        guard let bundle = logSheet?.bundle else { return }
        let url = DesktopFile.free(desktop, "Anathema logs", "zip", date: now())
        do {
            try bundle.zip(date: now()).write(to: url, options: .withoutOverwriting)
            logSaved = url; logError = nil
            reveal(url)
        } catch {
            logError = "The file could not be saved to your Desktop."
        }
    }
}
