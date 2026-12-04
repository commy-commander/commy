import Foundation

struct SignInCode: Equatable {
    let userCode: String
    let approvalAddress: String
}

enum SignInProblem: Error {
    case unreachable
    case refused(String)
}

final class DeviceSignIn: @unchecked Sendable {
    private struct Discovery: Decodable {
        struct Device: Decodable {
            let clientId: String
            let deviceCodeEndpoint: String
            let tokenEndpoint: String
        }
        let deviceAuthorization: Device
    }

    private struct CodeReply: Decodable {
        let device_code: String
        let user_code: String
        let verification_uri: String
        let verification_uri_complete: String?
        let interval: Int?
        let expires_in: Int
    }

    private struct TokenReply: Decodable {
        let access_token: String?
        let error: String?
    }

    private let server: URL
    private let http = URLSession(configuration: .ephemeral)

    init(server: URL) {
        self.server = server
    }

    private func post<T: Decodable>(_ address: String, _ body: [String: String]) async throws -> T {
        guard let url = URL(string: address) else { throw SignInProblem.refused("The account server sent a bad address.") }
        var request = URLRequest(url: url, timeoutInterval: 30)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "content-type")
        request.httpBody = try JSONSerialization.data(withJSONObject: body)
        guard let (data, _) = try? await http.data(for: request) else { throw SignInProblem.unreachable }
        guard let reply = try? JSONDecoder().decode(T.self, from: data) else {
            throw SignInProblem.refused("Unexpected reply from the account server.")
        }
        return reply
    }

    private func discovery() async throws -> Discovery.Device {
        let url = server.appending(path: ".well-known/commy-auth.json")
        guard let (data, _) = try? await http.data(from: url) else { throw SignInProblem.unreachable }
        guard let doc = try? JSONDecoder().decode(Discovery.self, from: data) else {
            throw SignInProblem.refused("This account server does not offer TV sign-in.")
        }
        return doc.deviceAuthorization
    }

    func run(showCode: @escaping @Sendable (SignInCode) async -> Void) async throws -> String {
        let device = try await discovery()
        let code: CodeReply = try await post(device.deviceCodeEndpoint, ["client_id": device.clientId])
        let address = code.verification_uri_complete ?? code.verification_uri
        guard address.hasPrefix(server.absoluteString) else {
            throw SignInProblem.refused("The account server sent an unexpected approval address.")
        }
        await showCode(SignInCode(userCode: code.user_code, approvalAddress: address))
        var interval = UInt64(min(max(code.interval ?? 5, 1), 30))
        let deadline = Date().addingTimeInterval(Double(min(code.expires_in, 1800)))
        while Date() < deadline {
            try await Task.sleep(nanoseconds: interval * 1_000_000_000)
            let answer: TokenReply
            do {
                answer = try await post(device.tokenEndpoint, [
                    "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
                    "device_code": code.device_code,
                    "client_id": device.clientId,
                ])
            } catch {
                continue
            }
            if let token = answer.access_token { return token }
            switch answer.error {
            case nil, "authorization_pending": continue
            case "slow_down": interval = min(interval + 5, 30)
            case "access_denied": throw SignInProblem.refused("Sign-in was declined.")
            case "expired_token": throw SignInProblem.refused("The sign-in code expired. Start again.")
            default: throw SignInProblem.refused("The account server refused the sign-in.")
            }
        }
        throw SignInProblem.refused("The sign-in code expired. Start again.")
    }
}
