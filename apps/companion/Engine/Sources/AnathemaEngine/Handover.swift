import AnathemaKit
import Foundation

/// What the root update helper asks of a new copy of the app (crates/anathema-update in summythq/anathema).
public enum Handover {
    /// `--self-check`: this copy starts and finds what came with it. No screen, nothing written.
    public static func selfCheck() -> Bool { !KnownProblem.load().isEmpty }

    /// `--confirm-update`: only `confirmLaunch`, with no window and no Dock icon. For an update that ends while the person logs out.
    public static let confirmArgument = "--confirm-update"

    public enum Outcome: Sendable { case notThisStart, failed, written }

    /// While the helper waits for a new app it keeps a note of the version it put in place. That version says here
    /// that it started. Without this the helper puts the previous app back.
    @discardableResult public static func confirmLaunch(version: String) -> Outcome {
        confirmLaunch(version: version, pending: HelperPaths.system.appPending, marker: HelperPaths.system.launchedMarker)
    }

    @discardableResult static func confirmLaunch(version: String, pending: URL, marker: URL) -> Outcome {
        guard let data = try? Data(contentsOf: pending),
              let note = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              note["version"] as? String == version else { return .notThisStart }
        // written under another name and renamed, so the helper reads all of it or nothing
        let part = marker.deletingLastPathComponent().appendingPathComponent(".\(UUID().uuidString.lowercased()).tmp")
        guard (try? Data(version.utf8).write(to: part)) != nil else { return .failed }
        guard rename(part.path, marker.path) == 0 else { try? FileManager.default.removeItem(at: part); return .failed }
        return .written
    }

    /// The old helper puts the new one in place as its last step and ends. What the new one has to repair on this PC (the rights of the
    /// home folders, for one) would then wait for the next restart. launchd starts it for any file in its folder, and it takes a dot file
    /// for a request still being written: it does what it does at every start, no more.
    public static func startNewHelper() async {
        await startNewHelper(paths: .system) { try? await Task.sleep(for: .seconds($0)) }
    }

    static func startNewHelper(paths: HelperPaths, wait: (Double) async -> Void) async {
        let fm = FileManager.default
        var waited = 0.0
        while fm.fileExists(atPath: paths.appPending.path) {
            guard waited < 60 else { return }
            await wait(0.5)
            waited += 0.5
        }
        let bell = paths.requests.appendingPathComponent(".\(UUID().uuidString.lowercased()).tmp")
        guard (try? Data().write(to: bell)) != nil else { return }
        // launchd leaves ten seconds between two starts. If the app quits before, the helper clears the file itself.
        await wait(15)
        try? fm.removeItem(at: bell)
    }
}
