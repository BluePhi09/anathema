import SwiftUI

/// Writes an Anathema installer onto a USB drive. It names the drive and asks before it erases anything.
struct USBInstallerPage: View {
    @Environment(PCModel.self) private var model
    @Environment(\.openURL) private var openURL
    @State private var chosen: USBDrive.ID?
    @State private var version = ""
    @State private var withMacOS = false
    @State private var asking = false

    private var drive: USBDrive? { model.usbDrives.first { $0.id == chosen && fits($0) } }
    private func fits(_ drive: USBDrive) -> Bool { drive.fits(withMacOS: withMacOS) }

    var body: some View {
        Form {
            Section {
                HeaderCard(page: .usbInstaller, about: "Put Anathema on a USB drive to install it on another PC, or to fix this one.")
            }
            if !model.can(.makeInstaller) {
                elsewhere
            } else {
                switch model.flashStep {
                case .choosing: choices
                case .working(let part): working(part)
                case .done: done
                }
            }
            HelpCorner()
        }
        .onAppear { if version.isEmpty { version = model.installerVersions.first ?? "" } }
        .task { if model.can(.makeInstaller) { await model.watchUSBDrives() } }
        .onChange(of: model.usbDrives) { if drive == nil { asking = false } }
        .alert("Erase “\(drive?.name ?? "")”?", isPresented: $asking) {
            Button("Erase and Continue", role: .destructive) { if let drive { model.makeInstaller(onto: drive, version: version) } }
            Button("Cancel", role: .cancel) {}
        } message: {
            if let drive { Text("Everything on this \(drive.size) USB drive is deleted: \(drive.holdsInSentence). This can't be undone.") }
        }
    }

    /// The app can't write a drive itself, so it says where that is done.
    private var elsewhere: some View {
        Section {
            Row(title: "Use the Anathema installer", about: "This app can't make the drive. The installer for Windows, Linux and Mac is on the releases page.",
                symbol: "externaldrive") {
                Button("Open Releases Page…") { openURL(URL(string: "https://github.com/summythq/anathema/releases")!) }
            }
        }
    }

    @ViewBuilder private var choices: some View {
        Section {
            if model.usbDrives.isEmpty {
                Row(title: "Plug in a USB drive", about: "It shows up here by itself. 8 GB or more is best.", symbol: "externaldrive") { ProgressView().controlSize(.small) }
            }
            ForEach(model.usbDrives) { drive in
                Button { chosen = drive.id } label: {
                    HStack(spacing: 10) {
                        DriveIcon(outside: true).frame(width: 32, height: 32)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(drive.name)
                            Text(fits(drive) ? "\(drive.size). On it now: \(drive.holdsInSentence)" : "\(drive.size). Too small\(drive.fits(withMacOS: false) ? " to include macOS" : ", use one with 2 GB or more")")
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                        Spacer()
                        if self.drive == drive { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(.tint) }
                    }
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .disabled(!fits(drive))
                .accessibilityAddTraits(self.drive == drive ? .isSelected : [])
            }
        } header: { Text("USB Drive") } footer: {
            Text("Only USB drives are listed, never the drives inside this PC.")
        }

        make
    }

    @ViewBuilder private var make: some View {
        Section {
            Picker("Version", selection: $version) {
                ForEach(model.installerVersions, id: \.self) { Text($0 == model.installerVersions[0] ? "Anathema \($0), the newest" : "Anathema \($0)").tag($0) }
            }
            Toggle(isOn: $withMacOS) {
                Text("Include macOS")
                Text("Installs without internet. Needs a \(Int64(32_000_000_000).formatted(.byteCount(style: .file))) drive.")
            }
        } footer: {
            HStack {
                if model.situation == .offline { Text("Connect to the internet first.") }
                Spacer()
                Button("Make Installer…") { asking = true }
                    .buttonStyle(.borderedProminent).controlSize(.large)
                    .disabled(drive == nil || model.situation == .offline)
            }
            .padding(.top, 8)
        }
    }

    private func working(_ part: Double) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 8) {
                Text(part < 0.4 ? "Downloading Anathema \(model.installerVersion)…" : part < 0.85 ? "Writing to \(model.installerTarget?.name ?? "the drive")…" : "Checking the drive…").font(.headline)
                ProgressView(value: part)
                HStack {
                    Text("Keep the drive plugged in.").font(.subheadline).foregroundStyle(.secondary)
                    Spacer()
                    Button("Stop") { model.stopInstaller() }
                }
            }
            .padding(.vertical, 4)
        }
    }

    private var done: some View {
        Section {
            Row(title: "Your USB drive is ready", about: "Plug it into the other PC and start that PC from it. Its boot menu is often F12, F11 or Esc.", symbol: "checkmark.circle.fill", color: .green) {
                Button("Done") { chosen = nil; model.newInstaller() }.buttonStyle(.borderedProminent)
            }
        }
    }
}

#if DEBUG
#Preview { USBInstallerPage().environment(PCModel.preview).formStyle(.grouped) }
#endif
