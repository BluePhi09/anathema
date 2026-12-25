import Foundation

/// What the graphics driver wrote down about drawing the desktop on the card (NVClean, src/kext/accelstate.h). It switches
/// to basic graphics by itself when the card does not work out, and this is where the user hears of it.
struct GraphicsRecord: Equatable {
    enum State: String { case failed, rest, gone, off }
    let state: State
    let changed: Date
    /// The card itself did not finish starting, so it is not even asked for a picture any more.
    let leftAlone: Bool
    /// Off because it stopped responding under the desktop: only the user turns it on again.
    let stopped: Bool

    static let file = URL(fileURLWithPath: "/private/var/db/nvclean.accel")

    init(state: State, changed: Date, leftAlone: Bool = false, stopped: Bool = false) { self.state = state; self.changed = changed; self.leftAlone = leftAlone; self.stopped = stopped }

    /// Nil when there is no record, or nothing in it the user would notice.
    init?(contentsOf url: URL = GraphicsRecord.file) {
        guard let data = try? Data(contentsOf: url), data.count <= 4096, let text = String(data: data, encoding: .utf8),
              let changed = (try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date else { return nil }
        let lines = text.split(separator: "\n")
        guard lines.first == "nvclean-accel 1", let word = lines.first(where: { $0.hasPrefix("state ") })?.dropFirst(6),
              let state = State(rawValue: String(word)) else { return nil }
        self.state = state
        self.changed = changed
        leftAlone = state == .off && lines.contains("hung 2")
        stopped = state == .off && lines.contains("lostoff 1")
    }

    static let retryHint = "Anathema tries the card again by itself after an update of the graphics driver. If you try it now, the next start can take up to 100 seconds longer, and the picture stands still meanwhile."
    static let retryStoppedHint = "If you try it now, the next start can take up to 100 seconds longer, and the picture stands still meanwhile."
    var hint: String { stopped ? Self.retryStoppedHint : Self.retryHint }
    static let retryReady = "Restart your PC to try the graphics card again. The start can take up to 100 seconds longer, and the picture stands still meanwhile."
    static let retryFailed = "Anathema could not set that up. Restart your PC and press Try again once more."

    var message: String {
        switch state {
        case .failed:
            return "Your graphics card had a problem, so Anathema is using basic graphics for now. Everything still works, but moving windows may look less smooth. Anathema tries the card again the next time you restart."
        case .rest:
            return "Your PC stopped without shutting down last time, so Anathema is using basic graphics to be safe. Everything still works, but moving windows may look less smooth. Anathema tries your graphics card again the next time you restart."
        case .gone:
            return "The graphics card stopped responding, so your Mac restarted. It now draws with the processor. Changes you hadn't saved may be missing. Everything still works, but moving windows may look less smooth. Anathema tries the card again the next time you restart. If it stops again within a day, Anathema leaves it off until you turn it on again here, under This Mac."
        case .off where leftAlone:
            return "Your graphics card did not answer while your PC started, twice in a row, so Anathema leaves it alone and uses basic graphics. Everything still works, but moving windows may look less smooth."
        case .off where stopped:
            return "The graphics card stopped responding again, so your Mac restarted. It now draws with the processor. Changes you hadn't saved may be missing. Everything still works, but moving windows may look less smooth. Anathema leaves the card off until you press Try again here. If this keeps happening, switch your PC off and check that the card and its power cable sit firmly."
        case .off:
            return "Your graphics card had problems twice in a row, so Anathema is using basic graphics. Everything still works, but moving windows may look less smooth."
        }
    }
}
