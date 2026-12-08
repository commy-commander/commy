import SwiftUI

struct ReportTarget: Equatable {
    enum Place: Equatable {
        case server
        case dm
    }

    let user: String
    let name: String
    var serverId: String?
    var channelId: String?
    var messageId: String?
    var canMessage = false
    let place: Place
}

enum ReportReason: String, CaseIterable, Identifiable {
    case spam
    case harassment
    case inappropriate
    case impersonation
    case other

    var id: String { rawValue }

    var words: String {
        switch self {
        case .spam: return "Spam or scams"
        case .harassment: return "Harassment or hate"
        case .inappropriate: return "Inappropriate content"
        case .impersonation: return "Impersonation"
        case .other: return "Something else"
        }
    }
}

enum SafetyStep: Equatable {
    case menu(ReportTarget)
    case reasons(ReportTarget)
    case done(ReportTarget, String, offerBlock: Bool)

    var target: ReportTarget {
        switch self {
        case .menu(let target), .reasons(let target), .done(let target, _, _): return target
        }
    }
}

struct SafetyView: Decodable {
    struct Person: Decodable {
        let id: String
        let name: String
    }

    let blocked: [Person]
}

struct ReportSent: Decodable {
    struct Host: Decodable {
        let name: String?
        let contact: String?

        enum CodingKeys: String, CodingKey {
            case name = "operator"
            case contact
        }
    }

    let owner: Bool?
    let host: Host?

    var words: String {
        let contact = host?.contact.map { " Contact them at \($0)." } ?? ""
        if let host, owner == true { return "Report sent to the server's owner and moderators and to \(host.name ?? "the sync server").\(contact)" }
        if let host { return "Report sent to \(host.name ?? "the sync server").\(contact)" }
        if owner == true { return "Report sent to the server's owner and moderators. The sync server could not take it right now." }
        return "Report sent"
    }
}

struct SafetyFlow: ViewModifier {
    @EnvironmentObject var model: TvModel
    let place: ReportTarget.Place

    private func showing(_ kind: @escaping (SafetyStep) -> Bool) -> Binding<Bool> {
        let shown = model.safety
        return Binding(
            get: { model.safety.map { $0.target.place == place && kind($0) } ?? false },
            set: { if !$0, model.safety == shown { model.dropSafety() } }
        )
    }

    private var target: ReportTarget? { model.safety?.target }

    private var doneWords: String {
        if case .done(_, let words, _) = model.safety { return words }
        return ""
    }

    func body(content: Content) -> some View {
        content
            .panelClicks(model.safety?.target.place == place)
            .confirmationDialog(target?.name ?? "", isPresented: showing { if case .menu = $0 { return true } else { return false } }, titleVisibility: .visible) {
                if let target {
                    let blocked = model.blocked.contains(target.user)
                    if target.canMessage, !blocked {
                        Button("Message \(target.name)") { model.dropSafety(); Task { await model.message(user: target.user) } }
                    }
                    Button(target.messageId == nil ? "Report \(target.name)" : "Report message", role: .destructive) { model.step(.reasons(target)) }
                    Button(blocked ? "Unblock \(target.name)" : "Block \(target.name)", role: blocked ? nil : .destructive) {
                        model.dropSafety()
                        Task { await model.setBlocked(target, !blocked) }
                    }
                    Button("Cancel", role: .cancel) { model.dropSafety() }
                }
            } message: {
                if let target, model.blocked.contains(target.user) { Text("You blocked \(target.name).") }
            }
            .confirmationDialog("Why are you reporting this?", isPresented: showing { if case .reasons = $0 { return true } else { return false } }, titleVisibility: .visible) {
                if let target {
                    ForEach(ReportReason.allCases) { reason in
                        Button(reason.words) {
                            model.dropSafety()
                            Task { await model.report(target, reason: reason) }
                        }
                    }
                    Button("Cancel", role: .cancel) { model.dropSafety() }
                }
            } message: {
                Text("Reports go privately to the server's owner and moderators and to the people who run its sync server.")
            }
            .alert(doneWords, isPresented: showing { if case .done = $0 { return true } else { return false } }) {
                if case .done(let target, _, true) = model.safety, !model.blocked.contains(target.user) {
                    Button("Also block \(target.name)", role: .destructive) {
                        model.dropSafety()
                        Task { await model.setBlocked(target, true) }
                    }
                }
                Button("Done", role: .cancel) { model.dropSafety() }
            }
    }
}

extension View {
    func safetyFlow(_ place: ReportTarget.Place) -> some View {
        modifier(SafetyFlow(place: place))
    }
}
