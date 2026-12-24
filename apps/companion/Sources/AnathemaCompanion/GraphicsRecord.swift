import Foundation

/// What the graphics driver wrote down about drawing the desktop on the card (NVClean, src/kext/accelstate.h). It switches
/// to basic graphics by itself when the card does not work out, and this is where the user hears of it.
struct GraphicsRecord: Equatable {
    enum State: String { case failed, rest, off }
    let state: State
    let changed: Date
    /// The card itself did not finish starting, so it is not even asked for a picture any more.
    let leftAlone: Bool

    static let file = URL(fileURLWithPath: "/private/var/db/nvclean.accel")

    init(state: State, changed: Date, leftAlone: Bool = false) { self.state = state; self.changed = changed; self.leftAlone = leftAlone }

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
    }

    static let retryHint = "Anathema tries the card again by itself after an update of the graphics driver. If you try it now, the next start can take up to 100 seconds longer, and the picture stands still meanwhile."
    static let retryReady = "Restart your PC to try the graphics card again. The start can take up to 100 seconds longer, and the picture stands still meanwhile."
    static let retryFailed = "Anathema could not set that up. Restart your PC and press Try again once more."

    var message: String {
        switch state {
        case .failed:
            return "Your graphics card had a problem, so Anathema is using basic graphics for now. Everything still works, but moving windows may look less smooth. Anathema tries the card again the next time you restart."
        case .rest:
            return "Your PC stopped without shutting down last time, so Anathema is using basic graphics to be safe. Everything still works, but moving windows may look less smooth. Anathema tries your graphics card again the next time you restart."
        case .off where leftAlone:
            return "Your graphics card did not answer while your PC started, twice in a row, so Anathema leaves it alone and uses basic graphics. Everything still works, but moving windows may look less smooth."
        case .off:
            return "Your graphics card had problems twice in a row, so Anathema is using basic graphics. Everything still works, but moving windows may look less smooth."
        }
    }
}
