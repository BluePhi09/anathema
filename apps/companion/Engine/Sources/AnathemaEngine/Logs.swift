import AnathemaKit
import Foundation

/// The logs somebody needs to help with this PC, as one zip on this PC. Nothing is sent.
public enum PCLogs {
    /// The report, the start and install logs and the crash reports of the last week, without names and serial numbers.
    public static func save(report: String, into folder: URL = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Desktop")) async throws -> URL {
        try await save(report: report, into: folder, channel: HelperChannel(),
                       crashFolders: LogFiles.crashFolders(home: FileManager.default.homeDirectoryForCurrentUser))
    }

    static func save(report: String, into folder: URL, channel: HelperChannel, crashFolders: [URL]) async throws -> URL {
        let system = await SystemLogs(channel: channel).fetch()
        let now = Date()
        let bundle = LogBundle.make(report: report, system: system, crashes: LogFiles.crashReports(in: crashFolders, now: now),
                                    scrubber: RealHardwareProbe().identity())
        let day = ISO8601DateFormatter.string(from: now, timeZone: .current, formatOptions: [.withFullDate])
        var file = folder.appendingPathComponent("Anathema logs \(day).zip")
        var n = 2
        while FileManager.default.fileExists(atPath: file.path) {
            file = folder.appendingPathComponent("Anathema logs \(day) \(n).zip")
            n += 1
        }
        try bundle.zip(date: now).write(to: file, options: .withoutOverwriting)
        return file
    }
}
