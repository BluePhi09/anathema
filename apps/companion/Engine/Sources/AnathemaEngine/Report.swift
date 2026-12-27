import Foundation
import AnathemaKit

/// What leaves the PC, and the facts the Help page words its answers from.
public enum PCReport {
    /// Takes out names, serial numbers, network names, addresses and home paths.
    public static func clean(_ text: String) -> String { withoutPasswords(RealHardwareProbe().identity().clean(text)) }

    /// The app reads no password anywhere. This is for one somebody types into a problem report. The engine's cleaner
    /// has no rule for it yet.
    static func withoutPasswords(_ text: String) -> String {
        text.replacingOccurrences(of: #"(?i)\b(pass ?(?:word|code|phrase)|psk)(\s*(?:is\b|[:=])\s*)\S+"#, with: "$1$2[removed]",
                                  options: .regularExpression)
    }

    /// The app's own summary with the engine's hardware report under it, cleaned as a whole.
    static func full(summary: String, details: String, scrubber: Scrubber) -> String {
        withoutPasswords(scrubber.clean(details.isEmpty ? summary : summary + "\n\n" + details))
    }

    public static func full(summary: String, details: String) -> String {
        full(summary: summary, details: details, scrubber: RealHardwareProbe().identity())
    }

    /// GitHub refuses a longer address.
    static let longestAddress = 8000

    /// A new issue on GitHub. Nothing is posted until the person submits it there. A report too long for the address
    /// is not cut: the issue opens empty, `whole` is false, and the caller copies the report to be pasted.
    public static func issue(_ text: String) -> (url: URL, whole: Bool)? {
        func page(_ body: String) -> URL? {
            var parts = URLComponents(string: IssueURLs.repo + "/issues/new")
            parts?.queryItems = [URLQueryItem(name: "title", value: "Problem: "), URLQueryItem(name: "body", value: body)]
            // GitHub reads a bare plus as a space
            let query = parts?.percentEncodedQuery?.replacingOccurrences(of: "+", with: "%2B")
            parts?.percentEncodedQuery = query
            return parts?.url
        }
        if let url = page(text), url.absoluteString.count <= longestAddress { return (url, true) }
        return page("").map { ($0, false) }
    }

    /// The first paragraph of a known problem, by its id.
    public static func known(_ id: String) -> [String] { KnownProblem.load().first { $0.id == id }?.text ?? [] }
}
