import SwiftUI

/// How well something works. Always a symbol and a word, never only a color.
enum Works {
    case works, partly, notYet, broken, off

    var word: String {
        switch self {
        case .works: "Works"
        case .partly: "Partly"
        case .notYet: "Not yet"
        case .broken: "Not working"
        case .off: "Off"
        }
    }

    var label: some View {
        Label { Text(word) } icon: { Image(systemName: symbol).foregroundStyle(color) }
            .foregroundStyle(.secondary)
    }

    private var symbol: String {
        switch self {
        case .works: "checkmark.circle.fill"
        case .partly: "exclamationmark.circle.fill"
        case .notYet: "xmark.circle.fill"
        case .broken: "exclamationmark.triangle.fill"
        case .off: "minus.circle.fill"
        }
    }

    private var color: Color {
        switch self {
        case .works: .green
        case .partly, .broken: .orange
        case .notYet, .off: .gray
        }
    }
}

/// A row: title, a line about it, and something on the right.
struct Row<Trailing: View>: View {
    let title: String
    var about: String?
    var symbol: String?
    var color: Color = .accentColor
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(spacing: 10) {
            if let symbol { Image(systemName: symbol).foregroundStyle(color).frame(width: 20) }
            words
            Spacer(minLength: 12)
            trailing
        }
    }

    private var words: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
            if let about { Text(about).font(.subheadline).foregroundStyle(.secondary) }
        }
    }
}

/// Sizes taken from System Settings on macOS 27.
enum Look {
    static let window: CGFloat = 740
    static let sidebar: CGFloat = 232
    static let shortest: CGFloat = 420
    /// The window's height when it first opens. On a small screen it takes what is there, less its own title bar.
    static func height(screen visible: CGFloat?) -> CGFloat {
        max(shortest, min(729, (visible ?? .infinity) - 52))
    }
}

/// The coloured square with a white symbol, in the sidebar, in lists and big at the top of a page.
struct Tile: View {
    let symbol: String
    let color: Color
    var size: CGFloat = 20

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.58, weight: .medium))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(color.gradient, in: .rect(cornerRadius: size * 0.26, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// The card at the top of a page, as on General: big icon, name, one sentence.
struct HeaderCard<Extra: View>: View {
    let page: Page
    let about: String
    @ViewBuilder var extra: Extra
    @Environment(PCModel.self) private var model

    var body: some View {
        VStack(spacing: 6) {
            Tile(symbol: page.icon(model).symbol, color: page.icon(model).color, size: 48).padding(.bottom, 4)
            Text(page.title).font(.title2.bold())
            Text(about).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            extra
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 10)
    }
}

extension HeaderCard where Extra == EmptyView {
    init(page: Page, about: String) { self.init(page: page, about: about) { EmptyView() } }
}

/// A row that opens a page.
struct OpenRow<Value: View>: View {
    let page: Page
    var about: String?
    @ViewBuilder var value: Value
    @Environment(PCModel.self) private var model

    var body: some View {
        Button { model.go(page) } label: {
            HStack(spacing: 10) {
                Tile(symbol: page.icon(model).symbol, color: page.icon(model).color)
                VStack(alignment: .leading, spacing: 2) {
                    Text(page.title)
                    if let about { Text(about).font(.subheadline).foregroundStyle(.secondary) }
                }
                Spacer()
                value.foregroundStyle(.secondary)
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
    }
}

extension OpenRow where Value == EmptyView {
    init(page: Page, about: String? = nil) { self.init(page: page, about: about) { EmptyView() } }
}

/// A value with an ⓘ that opens more, as Automatic Updates has it.
struct InfoRow<Sheet: View>: View {
    let title, value: String
    @ViewBuilder var sheet: Sheet
    @State private var open = false

    var body: some View {
        LabeledContent(title) {
            Text(value)
            Button("More about \(title)", systemImage: "info.circle") { open = true }
                .labelStyle(.iconOnly).buttonStyle(.borderless).font(.title3)
        }
        .sheet(isPresented: $open) { sheet }
    }
}

/// A small sheet with settings in it and Done below.
struct SettingsSheet<Content: View>: View {
    @ViewBuilder var content: Content
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Form { content }
            .formStyle(.grouped)
            .frame(width: 440)
            .fixedSize(horizontal: false, vertical: true)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
    }
}

/// The question mark at the lower right of a page.
struct HelpCorner: View {
    var page = Page.help
    @Environment(PCModel.self) private var model

    var body: some View {
        Section {} footer: {
            HStack { Spacer(); HelpLink { model.go(page) } }
        }
    }
}

/// A drive as this macOS itself draws it, inside the PC or plugged in from outside.
struct DriveIcon: View {
    var outside = false

    var body: some View {
        let path = "/System/Library/Extensions/IOStorageFamily.kext/Contents/Resources/\(outside ? "External" : "Internal").icns"
        Group {
            if let icon = NSImage(contentsOfFile: path) {
                Image(nsImage: icon).resizable().scaledToFit()
            } else {
                Image(systemName: outside ? "externaldrive.fill" : "internaldrive.fill").resizable().scaledToFit().foregroundStyle(.secondary)
            }
        }
        .accessibilityHidden(true)
    }
}

/// A button that does something quick: Fix It, Fixing…, Fixed.
struct FixButton: View {
    @State private var step = 0
    var done: () -> Void = {}

    var body: some View {
        Button(["Fix It", "Fixing…", "Fixed"][step]) {
            step = 1
            Task {
                try? await Task.sleep(for: .seconds(1.3))
                step = 2
                try? await Task.sleep(for: .seconds(1))
                done()
            }
        }
        .disabled(step > 0)
    }
}

/// Asks before anything that restarts the PC or changes a lot.
struct AskButton: View {
    let title: String
    let question: String
    let about: String
    let yes: String
    var action: () -> Void = {}
    @State private var asking = false

    var body: some View {
        Button(title) { asking = true }
            .alert(question, isPresented: $asking) {
                Button(yes, action: action)
                Button("Cancel", role: .cancel) {}
            } message: { Text(about) }
    }
}

/// Copies, and says so for a moment.
struct CopyButton: View {
    let title: String
    let text: String
    @State private var copied = false

    var body: some View {
        Button(copied ? "Copied" : title, systemImage: copied ? "checkmark" : "doc.on.doc") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
            copied = true
            AccessibilityNotification.Announcement("Copied").post()
            Task {
                try? await Task.sleep(for: .seconds(2))
                copied = false
            }
        }
        .contentTransition(.symbolEffect(.replace))
    }
}
