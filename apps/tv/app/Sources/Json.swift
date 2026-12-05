import Foundation

enum Json: Decodable, Equatable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case list([Json])
    case object([String: Json])

    init(from decoder: Decoder) throws {
        let box = try decoder.singleValueContainer()
        if box.decodeNil() {
            self = .null
        } else if let value = try? box.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? box.decode(Double.self) {
            self = .number(value)
        } else if let value = try? box.decode(String.self) {
            self = .string(value)
        } else if let value = try? box.decode([Json].self) {
            self = .list(value)
        } else {
            self = .object(try box.decode([String: Json].self))
        }
    }

    static func parse(_ text: String) -> Json? {
        try? JSONDecoder().decode(Json.self, from: Data(text.utf8))
    }

    subscript(key: String) -> Json? {
        if case .object(let fields) = self, let found = fields[key], found != .null { return found }
        return nil
    }

    var text: String? {
        if case .string(let value) = self { return value }
        return nil
    }

    var number: Double? {
        if case .number(let value) = self { return value }
        return nil
    }

    var flag: Bool? {
        if case .bool(let value) = self { return value }
        return nil
    }

    var kind: String {
        if case .string(let value) = self { return value }
        if case .object(let fields) = self { return fields.keys.sorted().first ?? "empty" }
        return "other"
    }

    var items: [Json] {
        if case .list(let values) = self { return values }
        return []
    }

    var plain: Any {
        switch self {
        case .null: return NSNull()
        case .bool(let value): return value
        case .number(let value): return value == value.rounded() && abs(value) < 9e15 ? Int64(value) : value
        case .string(let value): return value
        case .list(let values): return values.map(\.plain)
        case .object(let fields): return fields.mapValues(\.plain)
        }
    }
}
