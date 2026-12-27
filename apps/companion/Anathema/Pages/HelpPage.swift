import AnathemaEngine
import AppKit
import SwiftUI

struct Question: Identifiable {
    enum Action { case none, fix, open(Page) }
    var id: String { title }
    let title, answer, symbol: String
    let color: Color
    var action = Action.none
}

struct HelpPage: View {
    @Environment(PCModel.self) private var model
    @Environment(\.openURL) private var openURL
    @State private var reporting = false

    var body: some View {
        Form {
            Section {
                HeaderCard(page: .help, about: "Quick fixes for common problems, and people who can help.") {
                    if model.can(.send) {
                        Button("Report a Problem…") { reporting = true }
                            .buttonStyle(.borderedProminent).controlSize(.large).padding(.top, 8)
                    }
                }
            }
            Section("Common Questions") {
                ForEach(model.questions) { OpenRow(page: .question($0.title)) }
            }
            Section {
                Row(title: "Details for people who help you", about: "Paste them into Discord or an email.") {
                    CopyButton(title: "Copy", text: model.fullReport)
                        .help("Copies your PC's parts, what works, and all versions")
                }
            } footer: {
                Label("Copies your PC's model and parts, memory, drive size, \(model.temperature == nil ? "" : "temperature, ")the systems on it, what doesn't work, and every version. No names, serial numbers, Wi-Fi names or passwords.", systemImage: "info.circle")
            }
            if model.can(.send) { LogsSection() }
            Section("Still Stuck?") {
                Row(title: "Ask the community", about: "Other people with Anathema can help you there.") {
                    Button("Open Discord…") { openURL(URL(string: "https://discord.gg/ZSQxYC8RT7")!) }
                }
            }
        }
        .sheet(isPresented: $reporting) { ReportSheet() }
    }
}

/// The logs are saved on this PC for the person to send, or not.
private struct LogsSection: View {
    @Environment(PCModel.self) private var model
    @State private var saving = false
    @State private var said: String?

    var body: some View {
        Section {
            Row(title: "Logs for people who help you", about: said ?? "Saved to your desktop. Look inside before you send them.") {
                if saving { ProgressView().controlSize(.small) }
                Button("Save Logs") {
                    saving = true
                    let report = model.fullReport
                    Task {
                        do {
                            let file = try await PCLogs.save(report: report)
                            NSWorkspace.shared.activateFileViewerSelecting([file])
                            said = "Saved to your desktop."
                        } catch { said = "Couldn't save to your desktop. Make some room and try again." }
                        saving = false
                    }
                }
                .disabled(saving)
            }
        }
    }
}

/// One question, its answer and the button that does it.
struct QuestionPage: View {
    let title: String
    @Environment(PCModel.self) private var model
    @State private var reporting = false

    var body: some View {
        if let question = model.questions.first(where: { $0.title == title }) {
            Form {
                Section {
                    HeaderCard(page: .question(title), about: question.answer) {
                        Group {
                            switch question.action {
                            case .none: EmptyView()
                            case .fix: if model.can(.fix) { FixButton { model.fix(question) } }
                            case .open(let page): Button("Open \(page.title)") { model.go(page) }
                            }
                        }
                        .buttonStyle(.borderedProminent).controlSize(.large).padding(.top, 8)
                    }
                }
                if model.can(.send) {
                    Section {
                        Row(title: "Didn't help?", about: "Tell us what happened. We collect what we need to help.") {
                            Button("Report a Problem…") { reporting = true }
                        }
                    }
                }
            }
            .sheet(isPresented: $reporting) { ReportSheet() }
        }
    }
}

/// First what happened, then the whole report as it would be sent.
private struct ReportSheet: View {
    @Environment(PCModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var details = true
    @State private var addLog = false
    @Environment(PerformanceLog.self) private var log
    @State private var reading = false
    /// The report didn't fit into the page's address and was copied.
    @State private var tooLong = false

    private var report: String {
        var all = text
        if details { all += "\n\n" + model.fullReport }
        if addLog, let written = try? String(contentsOf: log.file, encoding: .utf8) { all += "\n\nPerformance log\n" + written }
        return model.clean(all)
    }

    var body: some View {
        Form {
            if reading {
                Section("This Is What We Get") {
                    ScrollView { Text(report).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }
                        .frame(height: 210)
                }
            } else {
                Section("Report a Problem") {
                    TextField("What happened?", text: $text, prompt: Text("What happened, and what did you expect?"), axis: .vertical)
                        .labelsHidden()
                        .lineLimit(5...10)
                }
                Section {
                    Toggle(isOn: $details) {
                        Text("Add details about this PC")
                        Text("No passwords, names or serial numbers.")
                    }
                    if log.size > 0 {
                        Toggle(isOn: $addLog) {
                            Text("Add the performance log")
                            Text("Helps if your PC was slow. \(log.size.formatted(.byteCount(style: .file))), with the names of apps that were busy.")
                        }
                    }
                } footer: { Text("You see the whole report before it's sent.") }
            }
        }
        .formStyle(.grouped)
        .frame(width: 440, height: 390)
        .alert("Paste your report into the page", isPresented: $tooLong) {
            Button("OK") { dismiss() }
        } message: { Text("It was too long to fill in by itself, so it's copied. Click into the empty text box and paste it.") }
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button(reading ? "Back" : "Cancel") { if reading { reading = false } else { dismiss() } }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(reading ? "Send" : "Continue") {
                    if !reading { reading = true } else if model.send(report) { tooLong = true } else { dismiss() }
                }
                    .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
    }
}

#if DEBUG
#Preview { HelpPage().environment(PCModel.preview).environment(PerformanceLog()).formStyle(.grouped) }
#endif
