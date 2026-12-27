import Foundation

/// The public list of drivers, for showing what exists. Nothing about the PC is sent, and nothing in it is ever
/// installed: that takes a signed list, which doesn't exist yet.
public enum ListDownload {
    public static let address = URL(string: "https://raw.githubusercontent.com/summythq/anathema-drivers/main/list.json")!
    public static let most = 5 << 20
    public struct TooBig: Error {}

    public static func get(_ url: URL = address, session: URLSession = .shared) async throws -> Data {
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
        request.setValue("Anathema", forHTTPHeaderField: "User-Agent")
        let (bytes, response) = try await session.bytes(for: request)
        if let http = response as? HTTPURLResponse, http.statusCode != 200 { throw URLError(.badServerResponse) }
        if response.expectedContentLength > most { throw TooBig() }
        var data = Data()
        for try await byte in bytes {
            data.append(byte)
            if data.count > most { throw TooBig() }
        }
        return data
    }
}
