import AnathemaKit
import Foundation

/// What the root update helper asks of a new copy of the app (crates/anathema-update in summythq/anathema).
public enum Handover {
    /// `--self-check`: this copy starts and finds what came with it. No screen, nothing written.
    public static func selfCheck() -> Bool { !KnownProblem.load().isEmpty }

    /// While the helper waits for a new app it keeps a note of the version it put in place. That version says here
    /// that it started. Without this the helper puts the previous app back.
    public static func confirmLaunch(version: String) {
        confirmLaunch(version: version, pending: HelperPaths.system.appPending, marker: HelperPaths.system.launchedMarker)
    }

    static func confirmLaunch(version: String, pending: URL, marker: URL) {
        guard let data = try? Data(contentsOf: pending),
              let note = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              note["version"] as? String == version else { return }
        // written under another name and renamed, so the helper reads all of it or nothing
        let part = marker.deletingLastPathComponent().appendingPathComponent(".\(UUID().uuidString.lowercased()).tmp")
        guard (try? Data(version.utf8).write(to: part)) != nil else { return }
        if rename(part.path, marker.path) != 0 { try? FileManager.default.removeItem(at: part) }
    }
}
