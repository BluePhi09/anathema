import AnathemaKit
import Foundation

// Installing what was found. Nothing on this PC is written by the app itself: it downloads and checks, then asks the root
// helper (anathema-update-helper in summythq/anathema), which checks everything again and does the work.

public enum InstallStep: Sendable, Equatable {
    /// 0 to 1.
    case downloading(Double)
    case checking
    case installing(Double)
}

public struct InstallProblem: Sendable, Equatable {
    /// What to tell the person, and what somebody who helps them needs.
    public var message, details: String
    public init(_ message: String, details: String) { self.message = message; self.details = details }
}

public enum InstallEnd: Sendable, Equatable {
    /// The new app is in place: open it and quit.
    case relaunch
    /// Done once this PC has restarted.
    case restart
    case failed(InstallProblem)
}

/// What the helper finished while nobody was looking.
public enum LastResult: Sendable, Equatable {
    case restartWaiting
    case note(String, id: String)
}

public enum InstallTarget: Sendable, Equatable { case app, system }

public struct PCInstaller: Sendable {
    var updates: PCUpdates
    var channel: HelperChannel
    /// The helper launchd runs. Every Anathema installation puts it there, with its launch daemon.
    var helper: URL
    var cache: URL

    public init(defaults: UserDefaults = .standard) {
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        self.init(updates: PCUpdates(defaults: defaults), channel: HelperChannel(), helper: HelperPaths.system.installedHelper,
                  cache: caches.appendingPathComponent("Anathema/updates", isDirectory: true))
    }

    init(updates: PCUpdates, channel: HelperChannel, helper: URL, cache: URL) {
        self.updates = updates; self.channel = channel; self.helper = helper; self.cache = cache
    }

    /// Whether this PC can install anything.
    public var ready: Bool {
        [channel.paths.preinstalledDaemon, helper].allSatisfy { FileManager.default.fileExists(atPath: $0.path) }
    }

    private static let cannotStart = "Anathema couldn't start the update. Restart this PC and try again."

    /// `installed` is the app's version for the app, and the installed system's as install.json has it for the system.
    public func install(_ target: InstallTarget, installed: String,
                        progress: @escaping @Sendable (InstallStep) async -> Void) async -> InstallEnd {
        guard ready else { return .failed(InstallProblem(Self.cannotStart, details: "the update helper is not installed")) }
        let app = target == .app
        let flavor = app ? UpdateFlavor.app : PCUpdates.system
        let version = PCUpdates.three(installed)
        let checker = UpdateChecker(appVersion: version, bundle: BundleInfo(installer: version), transport: updates.transport,
                                    cacheFile: nil, flavor: flavor, feedURL: updates.feed, key: updates.key, serials: updates.serials)
        guard case .available(let found) = await checker.outcome(useCache: false) else {
            return .failed(InstallProblem("The update couldn't be found any more. Check your internet connection and try again.",
                                          details: "no newer release with the tag \(flavor.tagPrefix)"))
        }
        do {
            await progress(.checking)
            let staged = try await UpdateStager(transport: updates.downloads, key: updates.key).stage(
                assets: found.assets ?? [], expectedVersion: found.version, installed: version,
                kind: app ? SystemUpdate.appKind : nil,
                into: cache.appendingPathComponent("\(app ? "app" : "system")-\(found.version)", isDirectory: true)
            ) { step in
                switch step {
                case .downloading(let done, let total): await progress(.downloading(total > 0 ? Double(done) / Double(total) : 0))
                case .verifyingManifest, .verifyingFiles: await progress(.checking)
                }
            }
            // fetched now, not when the update was offered: it may have been withdrawn since
            try await checker.clearance(for: found.version).write(into: staged.dir)
            return try await hand(HelperRequest(action: app ? .applyApp : .apply, staged: staged.dir.path), progress: progress)
        } catch {
            return .failed(Self.problem(error))
        }
    }

    /// Puts the system that was there before the last update back. The loader and the helper do it.
    public func undo(progress: @escaping @Sendable (InstallStep) async -> Void) async -> InstallEnd {
        guard ready else { return .failed(InstallProblem(Self.cannotStart, details: "the update helper is not installed")) }
        do { return try await hand(HelperRequest(action: .rollback), progress: progress) }
        catch { return .failed(Self.problem(error)) }
    }

    private func hand(_ request: HelperRequest, progress: @escaping @Sendable (InstallStep) async -> Void) async throws -> InstallEnd {
        await progress(.installing(0))
        let (_, at) = try channel.write(request)
        let end = try await channel.wait(for: request.action, since: at) { status in
            if status.state == .working { await progress(.installing(status.progress)) }
        }
        switch (request.action, end.state) {
        case (.applyApp, .relaunch), (.applyApp, .done): return .relaunch
        case (.apply, .done), (.rollback, .done), (.rollback, .rolledBack): return .restart
        default:
            // the helper's own words are plain ones, so they lead when there are any
            return .failed(InstallProblem(end.message.isEmpty ? "The update couldn't be installed. Try again." : end.message,
                                          details: ["state: \(end.state.rawValue)", end.message].filter { !$0.isEmpty }.joined(separator: "\n")))
        }
    }

    static func problem(_ error: Error) -> InstallProblem {
        switch error {
        case let e as RevocationError: InstallProblem(e.plain, details: e.technical)
        case let e as StageError: InstallProblem(e.plain, details: e.technical)
        case HelperError.timedOut: InstallProblem(cannotStart, details: "no result after ten minutes")
        case HelperError.cannotWriteRequest(let why): InstallProblem(cannotStart, details: why)
        default: InstallProblem("The update couldn't be installed. Try again.", details: error.localizedDescription)
        }
    }

    public func lastResult(since boot: Date) -> LastResult? {
        guard let data = try? Data(contentsOf: channel.paths.status), let status = HelperStatus.parse(data), let at = status.at else { return nil }
        let note = LastResult.note(status.message, id: RFC3339.string(at))
        switch (status.state, status.action) {
        case (.done, .apply), (.rolledBack, .rollback): return at > boot ? .restartWaiting : nil
        case (.failed, .applyApp): return status.message.isEmpty ? nil : note
        case (.rolledBack, _) where status.message.contains("did not start"): return note
        default: return nil
        }
    }

    /// The system version "Go Back" would return to. Nil when the helper keeps none.
    public var earlier: String? {
        guard let data = try? Data(contentsOf: channel.paths.installJSON),
              let install = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let previous = install["previous"] as? [String: Any] else { return nil }
        return previous["system"] as? String
    }
}
