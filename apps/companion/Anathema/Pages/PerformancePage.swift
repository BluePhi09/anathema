import Charts
import SwiftUI

/// The sentence under the meters. It goes by the last few seconds, so one busy or idle moment doesn't decide it.
enum PerformanceWord {
    static let seconds = 5

    static func say(_ history: [Load]) -> String {
        let recent = history.suffix(seconds)
        guard recent.count == seconds, let now = recent.last else { return "Reading…" }
        if now.hot { return "Your PC is hot, so macOS slows it down. Check that air gets through." }
        if now.pressure > 1 { return "Memory is almost full. Closing an app helps." }
        switch recent.reduce(0, { $0 + $1.processor }) / Double(seconds) {
        case 0.85...: return "The processor is very busy. Things may feel slow."
        case 0.6...: return "Your PC is busy, with a little room left."
        case 0.3...: return "Your PC is working, with room for more."
        default: return "Your PC has room to spare."
        }
    }
}

/// Live numbers from this PC, and the log a person can turn on.
struct PerformancePage: View {
    @Environment(PCModel.self) private var model
    @Environment(PerformanceLog.self) private var log
    @Environment(\.scenePhase) private var phase
    @State private var live = LiveLoad()
    @State private var marked = false
    @State private var deleting = false

    var body: some View {
        Form {
            Section {
                meter("Processor", now.map { percent($0.processor) }, .blue, \.processor)
                meter("Memory", now.map { "\(bytes($0.memoryUsed)) of \(bytes(LoadReader.memoryTotal))" }, .green) { Double($0.memoryUsed) / Double(LoadReader.memoryTotal) }
                if live.history.contains(where: { $0.graphics != nil }) {
                    meter("Graphics", now?.graphics.map(percent), .purple) { $0.graphics ?? 0 }
                }
            } header: { Text("Right Now") } footer: { Text(PerformanceWord.say(live.history)) }

            Section {
                LabeledContent("Drive", value: now.map { "\(speed($0.diskRead)) read, \(speed($0.diskWrite)) written" } ?? "Reading…")
                LabeledContent("Internet and network", value: now.map { "\(speed($0.received)) in, \(speed($0.sent)) out" } ?? "Reading…")
                if let now, now.swap > 0 {
                    Row(title: "Memory moved to the drive", about: "Happens when memory gets full. A lot of it makes a PC slow.") { Text(bytes(now.swap)).foregroundStyle(.secondary) }
                }
                if let temperature = model.temperature { LabeledContent("Processor temperature", value: "\(temperature)°C") }
                if let fan = model.fan { LabeledContent("Fan", value: "\(fan.formatted()) turns a minute") }
                Row(title: "See which app is busy") {
                    Button("Open Activity Monitor…") { NSWorkspace.shared.open(URL(filePath: "/System/Applications/Utilities/Activity Monitor.app")) }
                }
            }

            logging
            HelpCorner()
        }
        // no reading while nobody looks
        .task(id: phase == .background) { if phase != .background { await live.run() } }
    }

    private var logging: some View {
        @Bindable var log = log
        return Section {
            Toggle(isOn: $log.on.animation()) {
                Text("Keep a performance log")
                Text("If your PC gets slow, the log shows us why.")
            }
            if log.on {
                Row(title: "Did it just get slow?", about: "Marks this moment in the log, with the busiest apps.") {
                    Button(marked ? "Marked" : "Mark This Moment") {
                        log.mark(); marked = true
                        Task { try? await Task.sleep(for: .seconds(3)); marked = false }
                    }
                    .buttonStyle(.borderedProminent).disabled(marked)
                }
            }
            if log.size > 0 {
                Row(title: "Your log", about: log.size.formatted(.byteCount(style: .file)) + (log.slowMoments > 0 ? ", \(log.slowMoments) slow moment\(log.slowMoments == 1 ? "" : "s") since Anathema opened" : "")) {
                    Button("Show in Finder") { log.write(); NSWorkspace.shared.activateFileViewerSelecting([log.file]) }
                    Button("Delete…") { deleting = true }
                }
            }
        } header: { Text("Performance Log") } footer: {
            Text("Every 10 seconds it notes how busy the processor, memory, graphics, drive and network are, and the names of the busiest apps when it's slow. Never what you do in them. It keeps about a week, and stays on this PC unless you share it.")
        }
        .alert("Delete the performance log?", isPresented: $deleting) {
            Button("Delete", role: .destructive) { log.delete() }
            Button("Cancel", role: .cancel) {}
        } message: { Text("This can't be undone.") }
    }

    private var now: Load? { live.now }
    private func meter(_ title: String, _ value: String?, _ color: Color, _ part: @escaping (Load) -> Double) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text(title)
                Spacer()
                Text(value ?? "Reading…").font(.title3.weight(.semibold)).monospacedDigit().foregroundStyle(value == nil ? .secondary : .primary)
            }
            Chart(live.history, id: \.date) { load in
                AreaMark(x: .value("Time", load.date), y: .value(title, part(load))).foregroundStyle(color.opacity(0.22).gradient)
                LineMark(x: .value("Time", load.date), y: .value(title, part(load))).foregroundStyle(color)
            }
            .chartYScale(domain: 0...1)
            .chartXScale(domain: (live.now?.date ?? .now).addingTimeInterval(-Double(LiveLoad.seconds))...(live.now?.date ?? .now))
            .chartXAxis(.hidden)
            .chartYAxis { AxisMarks(position: .trailing, values: [0, 0.5, 1]) { mark in
                AxisGridLine()
                AxisValueLabel { if let part = mark.as(Double.self) { Text("\(Int(part * 100))%") } }
            } }
            .frame(height: 62)
            .accessibilityElement().accessibilityLabel("\(title), the last minute").accessibilityValue(value ?? "")
        }
        .padding(.vertical, 4)
    }

    private func percent(_ part: Double) -> String { "\(Int((part * 100).rounded()))%" }
    private func bytes(_ count: Int64) -> String { count.formatted(.byteCount(style: .memory)) }
    private func speed(_ count: Double) -> String { count < 1000 ? "0 KB/s" : Int64(count).formatted(.byteCount(style: .file)) + "/s" }
}

#if DEBUG
#Preview { PerformancePage().environment(PCModel.preview).environment(PerformanceLog()).formStyle(.grouped) }
#endif
