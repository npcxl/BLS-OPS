import Foundation

typealias Args = [String: JSON]
enum JSON: Codable, Sendable, Equatable, ExpressibleByStringLiteral, ExpressibleByBooleanLiteral,
  ExpressibleByIntegerLiteral
{
  case string(String)
  case int(Int64)
  case number(Double)
  case bool(Bool)
  case array([JSON])
  case object(Args)
  case null
  init(stringLiteral value: String) { self = .string(value) }
  init(booleanLiteral value: Bool) { self = .bool(value) }
  init(integerLiteral value: Int64) { self = .int(value) }
  init(from decoder: Decoder) throws {
    let c = try decoder.singleValueContainer()
    if c.decodeNil() {
      self = .null
    } else if let v = try? c.decode(Bool.self) {
      self = .bool(v)
    } else if let v = try? c.decode(Int64.self) {
      self = .int(v)
    } else if let v = try? c.decode(Double.self) {
      self = .number(v)
    } else if let v = try? c.decode(String.self) {
      self = .string(v)
    } else if let v = try? c.decode(Args.self) {
      self = .object(v)
    } else {
      self = .array(try c.decode([JSON].self))
    }
  }
  func encode(to encoder: Encoder) throws {
    var c = encoder.singleValueContainer()
    switch self {
    case .null: try c.encodeNil()
    case .string(let x): try c.encode(x)
    case .int(let x): try c.encode(x)
    case .number(let x): try c.encode(x)
    case .bool(let x): try c.encode(x)
    case .array(let x): try c.encode(x)
    case .object(let x): try c.encode(x)
    }
  }
  var object: Args {
    if case .object(let x) = self { return x }
    return [:]
  }
  var list: [JSON] {
    if case .array(let x) = self { return x }
    return []
  }
  subscript(_ key: String) -> JSON { object[key] ?? .null }
  var text: String {
    switch self {
    case .string(let s): s
    case .null: ""
    default: serialized
    }
  }
  var flag: Bool { self == .bool(true) }
  var serialized: String {
    String(decoding: (try? JSONEncoder().encode(self)) ?? Data(), as: UTF8.self)
  }
  func decode<T: Decodable>(_ type: T.Type) throws -> T {
    try JSONDecoder().decode(type, from: JSONEncoder().encode(self))
  }
  static func encode(_ model: some Encodable) throws -> Self {
    try JSONDecoder().decode(Self.self, from: JSONEncoder().encode(model))
  }
  static var now: Self { .int(Int64(Date().timeIntervalSince1970 * 1000)) }
}
struct Server: Codable, Identifiable, Sendable {
  let id, name, host, username: String
  let port: Int
  let credential_id: String?
}
struct Provider: Codable, Identifiable, Sendable {
  let id, name, model, base_url: String
  let enabled, is_default: Bool
  let model_ids: [String]?
  var catalog_fetched_at: Int64? = nil
  var allow_insecure_http: Bool? = nil
  var context_window: Int?
  var context_budgets: [Int]?
}
struct ExtremeWorkspace: Codable, Identifiable, Sendable {
  var id = "native-" + UUID().uuidString
  var title: String
  var serverId: String
  var legacyID: String?
  var pinned = false
  var turns: [Turn] = []
  var updatedAt = Int64(Date().timeIntervalSince1970 * 1000)
  var draft = "" { didSet { if draft.isEmpty { pasted = nil } } }
  var pasted: Bool?
  var database: DatabaseTarget?
  var preference: String?
  var customTitle: Bool?
  var permissionMode: String?
  var queueWhileBusy: Bool?
  var disabledSkills: Set<String>?
  var mcpChoices: [String: McpChoices]?
  var modelChoice: ChatModel?

  var draftContext: RequestContext?
  var outbox: [QueuedMessage]?
  var queue: [QueuedMessage] { outbox ?? [] }
  var current: Turn? { turns.last }
}
struct Turn: Codable, Sendable, Identifiable {
  var id = UUID().uuidString
  let prompt: String
  var answer = ""
  var status = "running"
  var steps: [JSON] = []
  var plan: JSON?
  var services: [JSON] = []
  var serviceGroups: [ServiceGroup]?
  var outcome: JSON?
  var usage: JSON?
  var model: String?
  var phase: String?
  var reasoning: String?
  var thinkingStarted: Int64?
  var thinkingMs: Int64?
  var started: Int64?
  var finished: Int64?
  var notes: [TurnNote]?
  var preceding: [StepText]?
  var planRequired, streamingText, batchOpen: Bool?
  var deployment: Bool?
  var archived: Bool?
  var filenames: [String]?
  var questionDraft: QuestionDraft?
  var failureReason: String?
  var workingDirectory: String?
  var local: Bool?
  var active: Bool { ["running", "waiting"].contains(status) }
}
struct AgentSnapshot: Codable, Sendable {
  let taskId, status, content, cwd, server, sessionId: String
  let updatedAt: Int64
  let error: String?
  let steps: [JSON]
  let pendingApproval, pendingQuestion, plan, context: JSON?
  let serviceLists: [JSON]?
  let outcome: JSON?
  let model, runtimePhase: String?
}
struct AgentEvent: Codable, Sendable {
  let taskId, kind: String
  let content, message, callId: String?
  let context: JSON?
  var serviceList: JSON?
  var stepIndex, exitCode, elapsedMs: Int?
  var serverId, risk, planStepId, groupId, childId, category: String?
  var childRun, plan: JSON?
  var stdout, stderr, tool, summary, command, path, state, phase, runtimePhase: String?
}
struct ExtremeMemory: Codable, Identifiable, Sendable {
  var id = UUID().uuidString
  var title = "", content = "", scope = "global", source = "user"
  var serverId: String?
  var workspaceId: String?
  var updatedAt: Int64 = 0
}
struct ExtremeService: Codable, Sendable, Identifiable {
  var id: String { serviceId }
  let serviceId, name, statusText, serverName, sessionId: String
  let actions: [JSON]
}
struct McpServer: Codable, Identifiable, Sendable {
  let id, name: String
  let tools: [JSON]?
  let enabled, defaultEnabled: Bool
  let status: String
  let binding: JSON?
  let error: String?
  var catalogId, transport, command, url, protocolVersion: String?
  var args, warnings: [String]?
  var env, headers, resources, prompts: [JSON]?
}
struct RemoteFile: Codable, Identifiable, Sendable, Equatable {
  var id: String { path }
  let name, path, kind: String
  let size: UInt64
}
struct WorkError: LocalizedError, Sendable {
  let message: String
  init(_ message: String) { self.message = message }
  var errorDescription: String? { message }
}

struct TurnNote: Codable, Sendable, Identifiable {
  var id = UUID().uuidString
  let kind: String
  let title: String
  let detail: String
  var position: Int = 0
  var callID: String?
}
struct QueuedMessage: Codable, Sendable, Identifiable {
  var id = UUID().uuidString
  var text: String
  var policyKey: String
  var context: RequestContext?
  var filenames: [String]?
  var error: String?
}

struct ChatModel: Codable, Sendable {
  let provider, model, effort: String
  var budget: Int?
}
struct StepText: Codable, Sendable {
  let before: Int
  let text: String
}
