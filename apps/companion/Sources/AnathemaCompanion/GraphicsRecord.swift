import Foundation

/// What the graphics driver wrote down about drawing the desktop on the card (NVClean, src/kext/accelstate.h). It switches
/// to basic graphics by itself when the card does not work out, and this is where the user hears of it.
struct GraphicsRecord: Equatable {
    enum State: String { case failed, rest, off }
    let state: State
    let changed: Date

    static let file = URL(fileURLWithPath: "/private/var/db/nvclean.accel")

    init(state: State, changed: Date) { self.state = state; self.changed = changed }

    /// Nil when there is no record, or nothing in it the user would notice.
    init?(contentsOf url: URL = GraphicsRecord.file) {
        guard let data = try? Data(contentsOf: url), data.count <= 4096, let text = String(data: data, encoding: .utf8),
              let changed = (try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date else { return nil }
        let lines = text.split(separator: "\n")
        guard lines.first == "nvclean-accel 1", let word = lines.first(where: { $0.hasPrefix("state ") })?.dropFirst(6),
              let state = State(rawValue: String(word)) else { return nil }
        self.state = state
        self.changed = changed
    }

    var message: String {
        switch state {
        case .failed:
            return "Your graphics card had a problem, so Anathema is using basic graphics for now. Everything still works, but moving windows may look less smooth. Anathema tries the card again the next time you restart."
        case .rest:
            return "Your PC stopped without shutting down last time, so Anathema is using basic graphics to be safe. Everything still works, but moving windows may look less smooth. Anathema tries your graphics card again the next time you restart."
        case .off:
            return "Your graphics card had problems twice in a row, so Anathema is using basic graphics. Everything still works, but moving windows may look less smooth. Anathema tries the card again after an update with a newer graphics driver."
        }
    }
}
