import SwiftUI

struct PlanGroup: Identifiable {
  let id: String
  let phase: String
  var items: [JSON]
  var done: Int { items.filter { $0["state"] == "done" }.count }
}
extension Turn {
  var planGroups: [PlanGroup] {
    var groups = [PlanGroup]()
    for (i, item) in planSteps.enumerated() {
      let phase = item["phase"].text.trimmingCharacters(in: .whitespacesAndNewlines)
      if !phase.isEmpty, let n = groups.firstIndex(where: { $0.phase == phase }) {
        groups[n].items.append(item)
      } else {
        groups.append(
          PlanGroup(id: phase.isEmpty ? "leaf-\(i)" : "phase-" + phase, phase: phase, items: [item])
        )
      }
    }
    return groups
  }
  var planHeading: String {
    let groups = planGroups
    if planSteps.contains(where: { !$0["phase"].text.isEmpty || !$0["fallbackFor"].text.isEmpty }) {
      return
        "主计划  \(groups.filter{$0.done==$0.items.count}.count)/\(groups.count)  \(planSteps.count) 个子步骤"
    }
    return "计划步骤  " + planProgress
  }
  func attempts(of step: JSON) -> [JSON] {
    var id = step["fallbackFor"].text
    var seen = Set<String>()
    var result = [JSON]()
    while !id.isEmpty, seen.insert(id).inserted,
      let old = plan?["steps"].list.first(where: { $0["id"].text == id && $0["superseded"].flag })
    {
      result.append(old)
      id = old["fallbackFor"].text
    }
    return result.reversed()
  }
}
struct PlanTree: View {
  let store: Workspace
  let turn: Turn
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 5) {
        ForEach(turn.planGroups) { group in
          if group.phase.isEmpty {
            items(group)
          } else {
            DisclosureGroup {
              items(group)
            } label: {
              HStack {
                Text(group.phase).lineLimit(1)
                Spacer()
                Text("\(group.done)/\(group.items.count)").monospacedDigit().foregroundStyle(
                  .secondary)
              }
            }
          }
        }
      }.padding(.horizontal, 6)
    }.frame(height: min(124, CGFloat(turn.planSteps.count) * 30))
  }
  func items(_ group: PlanGroup) -> some View {
    ForEach(group.items.indices, id: \.self) { i in
      let item = group.items[i]
      PlanStepRow(store: store, turn: turn, step: item)
      let previous = turn.attempts(of: item)
      if !previous.isEmpty {
        DisclosureGroup("已替代的尝试") {
          ForEach(previous.indices, id: \.self) { n in
            PlanStepRow(store: store, turn: turn, step: previous[n])
          }
        }
      }
    }
  }
}
