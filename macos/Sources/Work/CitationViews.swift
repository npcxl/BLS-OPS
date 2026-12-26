import SwiftUI
import UniformTypeIdentifiers

struct FlowChipLayout: Layout {
  var spacing: CGFloat = 6
  var rowSpacing: CGFloat = 6

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let maxWidth = proposal.width ?? .infinity
    var x: CGFloat = 0
    var y: CGFloat = 0
    var rowHeight: CGFloat = 0
    var totalWidth: CGFloat = 0

    for view in subviews {
      let size = view.sizeThatFits(ProposedViewSize(width: maxWidth, height: nil))
      let w = min(size.width, maxWidth)
      if x > 0 && x + w > maxWidth {
        totalWidth = max(totalWidth, x - spacing)
        x = 0
        y += rowHeight + rowSpacing
        rowHeight = 0
      }
      x += w + spacing
      rowHeight = max(rowHeight, size.height)
    }
    totalWidth = max(totalWidth, max(0, x - spacing))
    return CGSize(width: proposal.width ?? totalWidth, height: y + rowHeight)
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    var x = bounds.minX
    var y = bounds.minY
    var rowHeight: CGFloat = 0

    for view in subviews {
      let size = view.sizeThatFits(ProposedViewSize(width: bounds.width, height: nil))
      let w = min(size.width, bounds.width)
      if x > bounds.minX && x + w > bounds.maxX {
        x = bounds.minX
        y += rowHeight + rowSpacing
        rowHeight = 0
      }
      view.place(
        at: CGPoint(x: x, y: y),
        proposal: ProposedViewSize(width: w, height: size.height))
      x += w + spacing
      rowHeight = max(rowHeight, size.height)
    }
  }
}

struct AntigravityReferenceChip: View {
  let item: TextReference
  let expanded: Bool
  let onToggle: () -> Void
  let onRemove: () -> Void
  @State private var hovering = false
  @State private var copied = false

  private var iconName: String {
    switch item.kind {
    case "远程路径", "远程文件": return "doc.text"
    case "命令输出": return "terminal"
    case "附件": return "paperclip"
    case "计划步骤": return "list.bullet"
    case "粘贴文本": return "doc.plaintext"
    default: return "text.quote"
    }
  }

  private var iconTint: Color {
    switch item.kind {
    case "远程路径", "远程文件", "附件": return .accentColor
    case "命令输出": return .orange
    case "计划步骤": return .green
    default: return .secondary
    }
  }

  private var lineCount: Int {
    item.text.replacingOccurrences(of: "\r\n", with: "\n")
      .replacingOccurrences(of: "\r", with: "\n")
      .components(separatedBy: "\n").count
  }

  private var previewText: String {
    let single = item.text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    let limit = 38
    return single.count > limit ? String(single.prefix(limit)) + "…" : single
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 6) {
        Button(action: onToggle) {
          HStack(spacing: 5) {
            Image(systemName: iconName)
              .font(.system(size: 10, weight: .semibold))
              .foregroundStyle(iconTint)
              .frame(width: 17, height: 17)
              .background(RoundedRectangle(cornerRadius: 4).fill(iconTint.opacity(0.12)))
            Text(item.kind)
              .font(.caption.weight(.medium))
              .foregroundStyle(.primary)
              .fixedSize()
            if !expanded {
              Text(previewText)
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(item.kind.contains("路径") || item.kind.contains("文件") ? .middle : .tail)
            }
            if lineCount > 1 {
              Text("\(lineCount) 行")
                .font(.caption2.monospacedDigit())
                .foregroundStyle(.secondary)
                .padding(.horizontal, 4)
                .padding(.vertical, 1)
                .background(Capsule().fill(Color.primary.opacity(0.06)))
                .fixedSize()
            }
          }
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(expanded ? "收起原文" : item.text)

        if expanded {
          Spacer(minLength: 6)
          Button(copied ? "已复制" : "复制原文", systemImage: copied ? "checkmark" : "doc.on.doc") {
            copyText(item.text)
            copied = true
            Task { @MainActor in
              try? await Task.sleep(for: .seconds(2))
              copied = false
            }
          }
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle(width: 20, height: 20, cornerRadius: 5))
          .font(.system(size: 10, weight: .medium))
          .foregroundStyle(copied ? Color.accentColor : .secondary)
          .help(copied ? "已复制" : "复制引用内容")
        }

        Button("移除" + item.kind, systemImage: "xmark", action: onRemove)
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle(width: 18, height: 18, cornerRadius: 9))
          .font(.system(size: 9, weight: .semibold))
          .foregroundStyle(.secondary)
          .help("移除" + item.kind)
      }

      if expanded {
        ScrollView {
          Text(item.text)
            .font(.caption.monospaced())
            .foregroundStyle(.primary)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxHeight: 120)
        .padding(8)
        .background(RoundedRectangle(cornerRadius: 7).fill(Color(nsColor: .textBackgroundColor)))
      }
    }
    .padding(.horizontal, 8)
    .padding(.vertical, expanded ? 7 : 4)
    .frame(maxWidth: expanded ? .infinity : nil, alignment: .leading)
    .background(
      RoundedRectangle(cornerRadius: 8)
        .fill(Color.primary.opacity(hovering ? 0.075 : 0.04))
    )
    .overlay(
      RoundedRectangle(cornerRadius: 8)
        .stroke(Color.primary.opacity(hovering ? 0.16 : 0.10), lineWidth: 1)
    )
    .onHover { hovering = $0 }
  }
}

struct AntigravityMediaChip: View {
  let part: MediaPart
  let onPreview: () -> Void
  let onRemove: () -> Void
  @State private var hovering = false

  private var thumbnail: NSImage? {
    guard let url = part.local, part.value["type"] == "image_url" else { return nil }
    return NSImage(contentsOf: url)
  }

  var body: some View {
    HStack(spacing: 6) {
      Button(action: onPreview) {
        HStack(spacing: 5) {
          if let thumb = thumbnail {
            Image(nsImage: thumb)
              .resizable()
              .scaledToFill()
              .frame(width: 18, height: 18)
              .clipShape(RoundedRectangle(cornerRadius: 4))
          } else {
            Image(systemName: part.value["type"] == "video_url" ? "film" : "photo")
              .font(.system(size: 10, weight: .semibold))
              .foregroundStyle(Color.accentColor)
              .frame(width: 18, height: 18)
              .background(RoundedRectangle(cornerRadius: 4).fill(Color.accentColor.opacity(0.12)))
          }
          Text(part.name)
            .font(.caption.weight(.medium))
            .lineLimit(1)
            .truncationMode(.middle)
        }
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .help("预览本机原文件")

      Button("移除", systemImage: "xmark", action: onRemove)
        .labelStyle(.iconOnly)
        .buttonStyle(WorkHoverIconButtonStyle(width: 18, height: 18, cornerRadius: 9))
        .font(.system(size: 9, weight: .semibold))
        .foregroundStyle(.secondary)
    }
    .padding(.horizontal, 8)
    .padding(.vertical, 4)
    .background(RoundedRectangle(cornerRadius: 8).fill(Color.primary.opacity(hovering ? 0.075 : 0.04)))
    .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(hovering ? 0.16 : 0.10), lineWidth: 1))
    .onHover { hovering = $0 }
  }
}
