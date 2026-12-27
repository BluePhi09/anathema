import AnathemaEngine
import AppKit

/// What installing needs from outside the app. The tests put their own in.
struct Installing {
    /// Whether this PC has the helper that installs.
    var ready: () -> Bool
    var install: (InstallTarget, String, @escaping @Sendable (InstallStep) async -> Void) async -> InstallEnd
    var undo: (@escaping @Sendable (InstallStep) async -> Void) async -> InstallEnd
    var lastResult: () -> LastResult?
    /// The system version the last update replaced, when it can be put back.
    var earlier: () -> String?
    /// Opens the app the helper has just put in place.
    var openNewApp: () async -> Bool = Installing.openInstalledApp
    var quit: () -> Void = { NSApp.terminate(nil) }
    var restart: () -> Bool = Installing.restartThisPC
    /// Tells the helper that this version started. Without that it puts the previous one back.
    var confirm: (String) -> Void = { Handover.confirmLaunch(version: $0) }

    /// True while an update is being installed: the app must not quit by itself then.
    static var busy = false

    static func real(defaults: UserDefaults) -> Installing {
        let installer = PCInstaller(defaults: defaults)
        return Installing(ready: { installer.ready },
                          install: { await installer.install($0, installed: $1, progress: $2) },
                          undo: { await installer.undo(progress: $0) },
                          lastResult: { installer.lastResult(since: bootTime) },
                          earlier: { installer.earlier })
    }

    private nonisolated static var bootTime: Date {
        var time = timeval()
        var size = MemoryLayout<timeval>.stride
        guard sysctlbyname("kern.boottime", &time, &size, nil, 0) == 0, time.tv_sec > 0 else { return .distantPast }
        return Date(timeIntervalSince1970: TimeInterval(time.tv_sec))
    }

    private nonisolated static func openInstalledApp() async -> Bool {
        let how = NSWorkspace.OpenConfiguration()
        how.createsNewApplicationInstance = true
        return await withCheckedContinuation { done in
            NSWorkspace.shared.openApplication(at: URL(filePath: "/Applications/Anathema.app"), configuration: how) { @Sendable _, error in
                done.resume(returning: error == nil)
            }
        }
    }

    /// The restart Apple event sent to loginwindow. False when macOS refuses.
    private nonisolated static func restartThisPC() -> Bool {
        let target = NSAppleEventDescriptor(bundleIdentifier: "com.apple.loginwindow")
        let event = NSAppleEventDescriptor(eventClass: AEEventClass(kCoreEventClass), eventID: AEEventID(kAERestart), targetDescriptor: target,
                                           returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
        guard let descriptor = event.aeDesc else { return false }
        return AESendMessage(descriptor, nil, AESendMode(kAENoReply), kAEDefaultTimeout) == noErr
    }
}

extension RealSource {
    func install(_ chosen: [Component], on model: PCModel) {
        guard model.updateStep == .waiting else { return }
        // the new app may be what knows how to install the rest, so it goes first and alone
        let app = chosen.contains { $0.name == "Anathema App" }
        let target: InstallTarget = app ? .app : .system
        guard let installed = app ? model.components.first(where: { $0.name == "Anathema App" })?.installed : model.facts.system else { return }
        start(model, Set(app ? ["Anathema App"] : chosen.map(\.name)))
        let installing = installing
        Task {
            let end = await installing.install(target, installed) { step in
                await MainActor.run { Self.show(step, on: model) }
            }
            await finish(end, on: model)
        }
    }

    func undoUpdate(on model: PCModel) {
        guard model.updateStep == .waiting else { return }
        start(model, [])
        let installing = installing
        Task {
            let end = await installing.undo { step in await MainActor.run { Self.show(step, on: model) } }
            await finish(end, on: model)
        }
    }

    private func start(_ model: PCModel, _ names: Set<String>) {
        Installing.busy = true
        model.facts.updateProblem = nil
        model.updating = names
        model.updateStep = .installing(0)
    }

    private static func show(_ step: InstallStep, on model: PCModel) {
        guard case .installing = model.updateStep else { return }
        // the page says "Downloading" below 0.6 and "Installing" from there
        let part: Double = switch step {
        case .downloading(let done): 0.59 * done
        case .checking: 0.59
        case .installing(let done): 0.6 + 0.4 * done
        }
        model.updateStep = .installing(part)
    }

    private func finish(_ end: InstallEnd, on model: PCModel) async {
        defer { Installing.busy = false }
        var problem: InstallProblem?
        switch end {
        case .restart:
            model.updateStep = .ready
            return
        case .relaunch:
            if await installing.openNewApp() {
                Installing.busy = false
                installing.quit()
                return
            }
            problem = InstallProblem("The new version couldn't be opened. Your previous version comes back in about two minutes.",
                                     details: "macOS did not open /Applications/Anathema.app")
        case .failed(let why):
            problem = why
        }
        model.updateStep = .waiting
        model.updating = []
        model.facts.updateProblem = problem
    }

    /// What the helper did while the app was closed.
    func showWhatHappened(_ model: PCModel) {
        model.facts.earlier = installing.ready() ? installing.earlier() : nil
        switch installing.lastResult() {
        case .restartWaiting:
            if model.updateStep == .waiting { model.updateStep = .ready }
        case .note(let text, let id):
            guard defaults.string(forKey: "toldResult") != id else { return }
            defaults.set(id, forKey: "toldResult")
            model.facts.updateProblem = InstallProblem(text, details: "")
            model.go(.updates)
        case nil:
            break
        }
    }
}
