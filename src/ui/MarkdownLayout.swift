import AppKit

/// Foundation 一次解析整篇。块、嵌套关系、强调与链接来自同一份语法树。
struct MarkdownLayout {
  enum Ornament {
    case heading(Int)
    case quote(top: CGFloat, bottom: CGFloat)
    case inlineCode
    case rule(offset: CGFloat)
    case code(String, String, scroll: Bool)
    case marker(String)
    case task(Bool)
  }
  struct Decoration {
    let kind: Ornament
    let range: NSRange
    let indent: CGFloat
  }
  let text = NSMutableAttributedString()
  var decorations = [Decoration]()
  private var lastList: Int?
  private var lastItem: Int?
  private var lastDepth = 0
  private var lastQuote: (id: Int, index: Int, top: CGFloat)?
  private var table: NSTextTable?
  private var lastTable: Int?
  private var tableHasGap = false
  private var after: CGFloat = 0

  var bottomInset: CGFloat { after }
  init(_ source: AttributedString) {
    for (intent, range) in source.runs[\.presentationIntent] {
      if Task.isCancelled { break }
      block(source[range], intent)
    }
    // 表格靠段落分隔单元格。其余末段删掉占位换行，避免 TextKit 再重复一次段前距。
    if lastTable == nil, text.length > 1 {
      text.deleteCharacters(in: NSRange(location: text.length - 1, length: 1))
    }
  }
  private mutating func block(_ slice: AttributedSubstring, _ intent: PresentationIntent?) {
    var depth = 0
    var indent: CGFloat = 0
    var level = 0
    var marker: String?
    var item: Int?
    var list: Int?
    var quote: Int?
    var quoteX: CGFloat = 0
    var rule = false
    var code = false
    var scroll = false
    var language: String?
    var columns = 0
    var row = 0
    var col = 0
    var tableId: Int?
    if let intent {
      for part in intent.components.reversed() {
        switch part.kind {
        case .header(let n): level = n
        case .blockQuote:
          guard quote == nil else { continue }
          quote = part.identity
          quoteX = indent
          indent += 11.5
        case .thematicBreak: rule = true
        case .codeBlock(let lang):
          code = true
          language = lang
        case .orderedList, .unorderedList:
          depth += 1
          if list == nil { list = part.identity }
          marker = part.kind == .orderedList ? "1." : "•"
        case .listItem(let n):
          if marker != "•" { marker = "\(n)." }
          indent += marker == "•" ? 15.1 : 7.35 * CGFloat(marker?.count ?? 2) + 4.9
          item = part.identity
        case .table(let info):
          columns = info.count
          tableId = part.identity
        case .tableCell(let i): col = i
        case .tableRow(let n): row = n
        default: break
        }
      }
    }
    let sameList = list != nil && list == lastList
    let sameQuote = quote != nil && quote == lastQuote?.id
    let sameTable = tableId != nil && tableId == lastTable
    // TextKit 会忽略首段的段前距。文档从代码块或引用开始时给顶部装饰保留高度。
    let leading = text.length == 0 && (code || quote != nil)
    if leading {
      let spacer = NSMutableParagraphStyle()
      spacer.maximumLineHeight = 1
      text.append(
        NSAttributedString(
          string: "\n", attributes: [.font: Style.font(1), .paragraphStyle: spacer]))
    }
    let start = text.length
    var raw = String(slice.characters)
    var gap: CGFloat = start == 0 || sameTable || sameList || sameQuote ? 0 : 9.1
    if sameList && item != lastItem { gap += 2.8 }
    if !sameList && lastList != nil { gap += 2.8 * CGFloat(lastDepth) }
    if !sameList && list != nil { gap += 2.8 }
    if sameList && depth < lastDepth { gap += 2.8 * CGFloat(lastDepth - depth) }
    let style = NSMutableParagraphStyle()
    var ornament: Ornament?
    var markX: CGFloat = 0
    var size: CGFloat = 14
    var height: CGFloat = 23.1
    var weight = NSFont.Weight.regular
    var color = Style.primary
    var skip = 0
    if let marker, item != lastItem {
      if raw.hasPrefix("[ ] ") || raw.lowercased().hasPrefix("[x] ") {
        skip = 4
        markX = indent - 7.4
        indent = markX + 21
        ornament = .task(!raw.hasPrefix("[ ] "))
      } else {
        markX = indent - (marker == "•" ? 15.1 : 7.35 * CGFloat(marker.count) + 4.9)
        ornament = .marker(marker)
      }
    }
    gap = leading ? -1 : gap + after
    after = 0
    // 引用是容器，列表标记、标题和代码块仍按各自的样式绘制。
    if let quote {
      style.tailIndent = -11.5
      gap += sameQuote ? -7.3 : 7.3
      after = 7.3
      if !sameQuote {
        let top: CGFloat = 7.3 + (code ? 46 : 0) + (list == nil ? 0 : 2.8)
        lastQuote = (quote, decorations.count, top)
        decorations.append(
          Decoration(
            kind: .quote(top: top, bottom: 0), range: NSRange(location: start, length: 0),
            indent: quoteX))
      }
    } else {
      lastQuote = nil
    }
    if level > 0 {
      size = 14 * ([1.28, 1.14, 1.05, 1, 1, 1][level - 1] as CGFloat)
      weight = level == 1 ? .bold : .semibold
      height = 1.35 * size
      if level <= 2 {
        ornament = .heading(level)
        markX = indent
        indent += size * (level == 1 ? 0.7 : 0.65)
      }
      if level > 3 { color = Style.secondary }
    } else if code {
      let token = language?.split(whereSeparator: \.isWhitespace).first.map(String.init) ?? ""
      let lang =
        token.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || "_+#.-".contains($0)) }
        ? token : ""
      if raw.last == "\n" { raw.removeLast() }
      let lines = raw.split(separator: "\n", omittingEmptySubsequences: false)
      let width = Style.width - 76 - indent
      scroll =
        lines.count > 12
        || lines.contains {
          $0.utf8.count > 48
            && (String($0) as NSString).size(withAttributes: [.font: Style.font(12)]).width
              > width
        }
      ornament = .code(lang, raw, scroll: scroll)
      markX = indent
      indent += 13
      gap += 46
      after += 11
      height = scroll ? min(236, 18.6 * CGFloat(lines.count) + 4) : 18.6
      size = 12
      style.tailIndent -= 13
      style.lineBreakMode = .byCharWrapping
    } else if rule {
      ornament = .rule(offset: 0)
      height = 1
      size = 1
    } else if columns > 0 {
      if !sameTable {
        tableHasGap = start > 0
        let t = NSTextTable()
        t.numberOfColumns = columns
        t.layoutAlgorithm = .fixedLayoutAlgorithm
        t.collapsesBorders = true
        t.setContentWidth(100, type: .percentageValueType)
        table = t
      }
      if let table {
        let cell = NSTextTableBlock(
          table: table, startingRow: row, rowSpan: 1, startingColumn: col, columnSpan: 1)
        cell.setContentWidth(100 / CGFloat(columns), type: .percentageValueType)
        cell.setWidth(6, type: .absoluteValueType, for: .padding)
        for edge: NSRectEdge in [.minX, .maxX] {
          cell.setWidth(8, type: .absoluteValueType, for: .padding, edge: edge)
        }
        if row > 0 {
          // 行线和段间分隔线统一合成。保留原本 6 pt 的内边距和 1 pt 的线宽。
          cell.setWidth(7, type: .absoluteValueType, for: .padding, edge: .minY)
          if col == 0 { ornament = .rule(offset: -7) }
        }
        if row == 0 && tableHasGap {
          cell.setWidth(15.1, type: .absoluteValueType, for: .padding, edge: .minY)
        }
        style.textBlocks = [cell]
      }
      gap = 0
      height = 21.95
      size = 13.3
      if row == 0 {
        weight = .semibold
        color = Style.secondary
      }
    }
    lastItem = item
    lastList = list
    lastDepth = depth
    lastTable = tableId
    style.firstLineHeadIndent = indent
    style.headIndent = indent
    style.paragraphSpacingBefore = gap
    style.minimumLineHeight = height
    style.maximumLineHeight = height
    let baseFont = Style.font(size, weight)
    let lift = max(0, (height - baseFont.ascender + baseFont.descender) / 2)
    let base: [NSAttributedString.Key: Any] = [
      .font: baseFont, .foregroundColor: color, .paragraphStyle: style, .baselineOffset: lift,
    ]
    if rule || code {
      let body =
        rule || scroll || raw.isEmpty
        ? "\u{200B}" : raw.replacingOccurrences(of: "\n", with: "\u{2028}")
      text.append(NSAttributedString(string: body, attributes: base))
    } else {
      for run in slice.runs {
        var value = String(slice[run.range].characters)
        if skip > 0 {
          let n = min(skip, value.count)
          value.removeFirst(n)
          skip -= n
        }
        if value.isEmpty { continue }
        let flags = run.inlinePresentationIntent ?? []
        if flags.contains(.inlineHTML) || flags.contains(.blockHTML) { continue }
        if flags.contains(.lineBreak) || flags.contains(.softBreak) { value = "\u{2028}" }
        if !flags.contains(.code) && value.contains("  ") {
          value = value.replacing(/[ ]{2,}/, with: " ")
        }
        var attrs = base
        if flags.contains(.stronglyEmphasized) { attrs[.font] = Style.font(size, .semibold) }
        if flags.contains(.emphasized) {
          attrs[.obliqueness] = 0.18
          attrs[.foregroundColor] = Style.secondary
        }
        if flags.contains(.strikethrough) { attrs[.strikethroughStyle] = 1 }
        if let url = run.link, ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "")
        {
          attrs[.link] = url
          attrs[.foregroundColor] = Style.accent
        }
        if flags.contains(.code) {
          attrs[.font] = Style.font(size * 0.88)
          value = "\u{2009}" + value + "\u{2009}"
          decorations.append(
            Decoration(
              kind: .inlineCode,
              range: NSRange(location: text.length, length: value.utf16.count), indent: 0))
        }
        text.append(NSAttributedString(string: value, attributes: attrs))
      }
    }
    if let lastQuote {
      let begin = decorations[lastQuote.index].range.location
      let bottom = after + (list == nil ? 0 : 2.8)
      decorations[lastQuote.index] = Decoration(
        kind: .quote(top: lastQuote.top, bottom: bottom),
        range: NSRange(location: begin, length: max(1, text.length - begin)), indent: quoteX)
    }
    if let ornament {
      decorations.append(
        Decoration(
          kind: ornament, range: NSRange(location: start, length: max(1, text.length - start)),
          indent: markX))
    }
    text.append(NSAttributedString(string: "\n", attributes: base))
  }
}
