import SwiftUI

/// One part of the PC with everything a person can do about it.
struct PartPage: View {
    let part: Part
    @Environment(PCModel.self) private var model
    @Environment(\.openURL) private var openURL

    var body: some View {
        Form {
            Section {
                top
                if model.driversOff.contains(part.name) != model.driversOffAtStart.contains(part.name) {
                    Row(title: "Restart to finish", about: "This changes after a restart.") {
                        AskButton(title: "Restart Now…", question: "Restart now?", about: "Save your work first.", yes: "Restart") {
                            withAnimation { model.restarted() }
                        }
                        .buttonStyle(.borderedProminent)
                    }
                }
            } footer: {
                if part.canTurnOff { Text("If \(part.inSentence) causes trouble, turn it off here.") }
            }

            Section {
                LabeledContent("Model", value: part.model)
                Row(title: "Status", about: part.problem) {
                    if part.works == .broken && model.can(.fix) {
                        FixButton { model.situation = .fine }.buttonStyle(.borderedProminent)
                    } else {
                        part.works.label
                    }
                }
            }

            let new = model.driversToTry(for: part)
            if !new.isEmpty && model.can(.tryDriver) {
                Section {
                    ForEach(new) { driver in
                        Row(title: driver.name, about: driver.about) {
                            AskButton(title: "Try It Once…", question: "Try “\(driver.name)” once?",
                                      about: "Your PC restarts and uses it one time. If the screen stays black, hold the power button until the PC turns off, then turn it on again. Everything is back to normal then.",
                                      yes: "Restart and Try")
                                .buttonStyle(.borderedProminent)
                        }
                    }
                } header: { Text("New, Not Finished") } footer: {
                    Text("If your PC doesn't start properly, Anathema puts everything back by itself.")
                }
            }

            if let other = part.elsewhere {
                Section("In System Settings") {
                    Row(title: other.what) {
                        Button("Open \(other.place) Settings…") { openURL(other.url) }
                    }
                }
            }
            HelpCorner()
        }
    }

    /// Icon, name, one sentence and the big switch in one card, as at the top of Wi-Fi.
    private var top: some View {
        HStack(alignment: .top, spacing: 12) {
            Tile(symbol: part.symbol, color: part.color, size: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text(part.name).font(.headline)
                Text(part.purpose).font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer()
            if part.canTurnOff {
                Toggle("Use \(part.name)", isOn: Binding { !model.driversOff.contains(part.name) } set: { on in
                    withAnimation { if on { model.driversOff.remove(part.name) } else { model.driversOff.insert(part.name) } }
                })
                .labelsHidden().toggleStyle(.switch).controlSize(.large)
            }
        }
        .padding(.vertical, 4)
    }
}

#if DEBUG
#Preview { PartPage(part: PCModel.preview.parts[1]).environment(PCModel.preview).formStyle(.grouped) }
#endif
