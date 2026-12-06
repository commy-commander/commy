import Foundation

final class CoreHost: TvHost, @unchecked Sendable {
    private let speakers = Speakers()
    static let sessionTokenKey = "commy.tv.session-token"

    let server: URL
    private let http: URLSession
    private let onEvent: @Sendable (String, String) -> Void

    init(server: URL, onEvent: @escaping @Sendable (String, String) -> Void) {
        self.server = server
        self.onEvent = onEvent
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        self.http = URLSession(configuration: config)
    }

    private func address(_ path: String) -> URL? {
        if path.hasPrefix("https://") || path.hasPrefix("http://") {
            return URL(string: path)
        }
        return URL(string: path, relativeTo: server)?.absoluteURL
    }

    private func ownServer(_ url: URL) -> Bool {
        url.scheme == server.scheme && url.host == server.host && url.port == server.port
    }

    private func send(_ request: URLRequest, waitMs: UInt32?) async -> (Int, Data)? {
        var request = request
        if let waitMs { request.timeoutInterval = Double(waitMs) / 1000 }
        guard let (data, response) = try? await http.data(for: request) else { return nil }
        return ((response as? HTTPURLResponse)?.statusCode ?? 0, data)
    }

    func request(method: String, path: String, body: String?) async throws -> String? {
        guard let url = address(path) else { return nil }
        var request = URLRequest(url: url, timeoutInterval: 30)
        request.httpMethod = method
        if let body {
            request.setValue("application/json", forHTTPHeaderField: "content-type")
            request.httpBody = Data(body.utf8)
        }
        if ownServer(url), let token = Keychain.read(Self.sessionTokenKey) {
            request.setValue("Bearer \(token)", forHTTPHeaderField: "authorization")
        }
        guard let (status, data) = await send(request, waitMs: nil) else { throw TvHostError.Unreachable }
        return "\(status)\n\(String(decoding: data, as: UTF8.self))"
    }

    func fetchBytes(url: String, waitMs: UInt32?) async throws -> Data? {
        guard let address = URL(string: url) else { return nil }
        guard let (status, data) = await send(URLRequest(url: address), waitMs: waitMs ?? 15_000) else { return nil }
        return (200..<300).contains(status) ? data : nil
    }

    func putBytes(url: String, body: Data, waitMs: UInt32?) async throws -> Bool {
        guard let address = URL(string: url) else { return false }
        var request = URLRequest(url: address)
        request.httpMethod = "PUT"
        request.httpBody = body
        guard let (status, _) = await send(request, waitMs: waitMs ?? 30_000) else { return false }
        return (200..<300).contains(status)
    }

    func storageRequest(method: String, url: String, headers: String, body: Data, waitMs: UInt32) async throws -> TvStorageAnswer? {
        guard let address = URL(string: url) else { return TvStorageAnswer(status: 0, body: nil) }
        var request = URLRequest(url: address)
        request.httpMethod = method
        let fields = (try? JSONSerialization.jsonObject(with: Data(headers.utf8))) as? [String: String] ?? [:]
        for (name, value) in fields { request.setValue(value, forHTTPHeaderField: name) }
        if !body.isEmpty { request.httpBody = body }
        guard let (status, data) = await send(request, waitMs: waitMs) else { return TvStorageAnswer(status: 0, body: nil) }
        return TvStorageAnswer(status: UInt16(clamping: status), body: method == "HEAD" ? nil : data)
    }

    func load(key: String) -> String? {
        Keychain.read("core." + key)
    }

    func save(key: String, value: String) {
        Keychain.write("core." + key, value)
    }

    func remove(key: String) {
        Keychain.remove("core." + key)
    }

    func emit(event: String, payload: String) {
        onEvent(event, payload)
    }

    func copyLoad() async throws -> String? {
        nil
    }

    func copyWrite(changes: String) async throws -> Bool {
        false
    }

    func copyClear() async throws {}

    func startVoice() async throws -> Bool {
        speakers.start()
        return speakers.micOn
    }

    var micName: String? { speakers.micName }
    var micShowing: Bool { speakers.micShowing }

    func startMic(send: @escaping @Sendable ([Int16]) -> Void, lost: @escaping @Sendable () -> Void) async -> Bool {
        speakers.micLost = lost
        return await speakers.startMic(send)
    }

    func stopMic() {
        speakers.stopMic()
    }

    func stopVoice() {
        speakers.stop()
    }

    func hush(_ on: Bool) {
        speakers.hush(on)
    }

    func playVoice(peer: String, pcm: [Int16]) {
        speakers.play(peer: peer, pcm: pcm)
    }
}
