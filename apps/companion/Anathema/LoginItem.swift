import Foundation
import ServiceManagement

/// Open at login. macOS' own way wants a signature that the translated app on a PC doesn't have, so when that is
/// refused a launch agent of this account does it.
struct LoginItem {
    var agent = URL.libraryDirectory.appending(path: "LaunchAgents/net.summyt.anathema.open.plist")
    var register: () throws -> Void = { try SMAppService.mainApp.register() }
    var unregister: () throws -> Void = { try SMAppService.mainApp.unregister() }
    var registered: () -> Bool = { SMAppService.mainApp.status == .enabled }

    var on: Bool { registered() || FileManager.default.fileExists(atPath: agent.path) }

    func set(_ on: Bool) throws {
        if on {
            do { try register() } catch {
                let plist: [String: Any] = ["Label": "net.summyt.anathema.open", "RunAtLoad": true,
                                            "ProgramArguments": ["/usr/bin/open", "-g", "/Applications/Anathema.app"]]
                try FileManager.default.createDirectory(at: agent.deletingLastPathComponent(), withIntermediateDirectories: true)
                try PropertyListSerialization.data(fromPropertyList: plist, format: .xml, options: 0).write(to: agent, options: .atomic)
            }
        } else {
            if FileManager.default.fileExists(atPath: agent.path) { try FileManager.default.removeItem(at: agent) }
            if registered() { try unregister() }
        }
    }
}
