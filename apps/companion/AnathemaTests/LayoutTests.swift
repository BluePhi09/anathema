import SwiftUI
import Testing

@Suite struct LayoutTests {
    /// A page must fit beside the sidebar. Three other systems and macOS are four drives in a row.
    @Test func startupDiskFitsWithThreeOtherSystems() {
        for pc in ["Three systems", "Dell Latitude", "ASUSTeK"] {
            let demo = Demo(Preset.named(pc))
            let room = Look.window - Look.sidebar
            let host = NSHostingController(rootView: StartupPage().environment(demo).formStyle(.grouped))
            let needs = host.sizeThatFits(in: CGSize(width: room, height: 900)).width
            #expect(needs <= room, "\(pc) needs \(needs) of \(room)")
        }
    }
}
