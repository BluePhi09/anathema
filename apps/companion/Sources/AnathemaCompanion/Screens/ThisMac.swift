import SwiftUI
import AnathemaKit
import AnathemaUI

struct ThisMacView: View {
    @Environment(CompanionModel.self) private var model

    var body: some View {
        Scrolling {
            VStack(alignment: .leading, spacing: 12) {
                if let notice = model.graphicsNotice {
                    HazardBox {
                        VStack(alignment: .leading, spacing: 10) {
                            Text(notice).sysText(14, bold: true).fixedSize(horizontal: false, vertical: true)
                            if model.graphicsRetry != .none { retry }
                        }
                    }
                }
                Text("Anathema \(model.info.install.map { InstallInfo.shown($0.system) } ?? model.appVersion), \(model.info.header)").voice(23)
                    .accessibilityAddTraits(.isHeader)
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(model.info.versionRows().enumerated()), id: \.offset) { _, row in versionLine(row.title, row.value) }
                }
                Text("Hardware").sysText(14, bold: true).padding(.top, 4)
                VStack(spacing: 0) {
                    ForEach(Array(model.rows.enumerated()), id: \.offset) { i, row in
                        PartRow(row: row, detailsOpen: model.openDetails == "\(i)")
                    }
                }
                Text("This list is made on this Mac. Nothing is sent anywhere.").sysText(12, color: Theme.ink3)
            }
            .padding(.trailing, 4).padding(.bottom, 12)
        }
    }

    @ViewBuilder private var retry: some View {
        switch model.graphicsRetry {
        case .ready:
            Text(GraphicsRecord.retryReady).sysText(13).fixedSize(horizontal: false, vertical: true)
        case .needsApproval:
            Text("Allow Anathema in System Settings, then press Try again.").sysText(13).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) {
                SysButton(title: "Open System Settings") { model.openApprovalSettings() }
                SysButton(title: "Try again") { Task { await model.retryGraphics() } }
            }
        default:
            Text(model.graphicsRetry == .failed ? GraphicsRecord.retryFailed : model.graphicsHint).sysText(13).fixedSize(horizontal: false, vertical: true)
            SysButton(title: "Try again") { Task { await model.retryGraphics() } }.disabled(model.graphicsRetry == .working)
        }
    }

    private func versionLine(_ title: String, _ value: String) -> some View {
        HStack(spacing: 12) {
            Text(title).sysText(13, color: Theme.ink3).frame(width: 92 * AppFonts.textScale, alignment: .leading)
            Text(value == SystemInfo.unknown ? "Not known" : value).voice(19)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(title), \(value == SystemInfo.unknown ? "not known" : value)")
    }
}
