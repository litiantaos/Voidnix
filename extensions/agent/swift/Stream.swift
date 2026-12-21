import AppKit
import Launcher

/// 每一段助手正文只会追加。已收下的行不再扫描，末行在换行或流结束后才参与 Markdown 解析。
struct StreamBlocks {
  private enum Group { case body, list, quote }
  private var group = Group.body
  private var fence: Character?
  private var completed = [String]()
  private var current = ""
  private var gap = 0
  private var offset = 0
  private(set) var line = 0
  private(set) var tail = ""
  var blocks: [String] { current.isEmpty ? completed : completed + [current] }
  mutating func consume(_ text: String, streaming: Bool) {
    let bytes = text.utf8
    if offset > bytes.count { self = Self() }
    var cursor = bytes.index(bytes.startIndex, offsetBy: offset)
    while let end = bytes[cursor...].firstIndex(of: 10) {
      let value = String(decoding: bytes[cursor..<end], as: UTF8.self)
      append(value.last == "\r" ? String(value.dropLast()) : value)
      line += 1
      cursor = bytes.index(after: end)
    }
    offset = bytes.distance(from: bytes.startIndex, to: cursor)
    tail = String(decoding: bytes[cursor...], as: UTF8.self)
    if !streaming && !tail.isEmpty {
      append(tail)
      tail = ""
      offset = bytes.count
    }
  }
  private mutating func append(_ value: String) {
    let s = value.drop(while: \.isWhitespace)
    let indent = value.distance(from: value.startIndex, to: s.startIndex)
    let marker: Character? =
      indent > 3 ? nil : s.hasPrefix("```") ? "`" : s.hasPrefix("~~~") ? "~" : nil
    if let fence {
      current += "\n" + value
      if marker == fence {
        self.fence = nil
        group = .body
      }
      return
    }
    if s.isEmpty {
      gap += 1
      return
    }
    let kind: Group
    if indent <= 3, s.first == ">" {
      kind = .quote
    } else if indent <= 3 && Self.list(s) {
      kind = .list
    } else {
      kind = .body
    }
    let continuation = group != .body && (kind == group || indent >= 2)
    if gap > 0 && !current.isEmpty && !continuation {
      completed.append(current)
      current = ""
    }
    if !current.isEmpty { current += String(repeating: "\n", count: 1 + gap) }
    gap = 0
    current += value
    if !continuation { group = kind }
    fence = marker
  }
  private static func list(_ s: Substring) -> Bool {
    let rest: Substring
    if let first = s.first, "-*+".contains(first) {
      rest = s.dropFirst()
    } else {
      let digits = s.prefix(while: { $0.isASCII && $0.isNumber })
      guard (1...9).contains(digits.count), let end = s.dropFirst(digits.count).first,
        end == "." || end == ")"
      else { return false }
      rest = s.dropFirst(digits.count + 1)
    }
    return rest.first?.isWhitespace != false
  }
}

/// 正文使用共用 TextKit 文档，尚未结束的行单独呈现，换行才触发入场。
final class Reply: NSView {
  private let markdown = MarkdownView(usingTextLayoutManager: false)
  private lazy var scroll = NSScrollView.plain(markdown)
  private var source = StreamBlocks()
  private let tail = Readout()
  private var active = true
  private var height: CGFloat = 0
  override var isFlipped: Bool { true }
  override init(frame: NSRect) {
    super.init(frame: frame)
    markdown.isEditable = false
    markdown.isVerticallyResizable = false
    markdown.isHorizontallyResizable = false
    markdown.drawsBackground = false
    markdown.textContainer?.lineFragmentPadding = 0
    markdown.textContainer?.widthTracksTextView = true
    markdown.textContainer?.heightTracksTextView = false
    markdown.textContainer?.containerSize = NSSize(
      width: frame.width, height: .greatestFiniteMagnitude)
    markdown.copyCode = { [weak self] text in
      guard let panel = self?.window as? Panel else { return false }
      return panel.copy(text, notice: localized("已复制", "Copied"))
    }
    scroll.frame = bounds
    markdown.frame = bounds
    addSubview(scroll)
    addSubview(tail)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func update(_ value: String, streaming: Bool) -> CGFloat {
    let prior = source.line
    source.consume(value, streaming: streaming)
    if prior != source.line || !streaming {
      height = markdown.displayBlocks(source.blocks)
      scroll.isHidden = height == 0
    }
    var h = height
    tail.isHidden = !streaming
    if streaming {
      if h > 0 { h += 9 }
      h += tail.show(
        source.tail, width: bounds.width, y: h, streaming: true, entered: prior != source.line)
    } else if active {
      source = StreamBlocks()
      active = false
    }
    frame.size.height = h
    return h
  }
  #if VERIFY
    var parseCount: Int { markdown.parsedSegments }
    var content: String { markdown.string }
  #endif
}

/// 普通消息和工具输出使用相同的可选择正文。三行摘要贴底裁剪，命令输出可单独滚动。
final class Readout: NSScrollView {
  private let text = NSTextView(usingTextLayoutManager: false)
  private var outer = true
  private let fade = CAGradientLayer()
  override init(frame: NSRect) {
    super.init(frame: frame)
    drawsBackground = false
    automaticallyAdjustsContentInsets = false
    text.isEditable = false
    text.isSelectable = true
    text.drawsBackground = false
    text.isVerticallyResizable = false
    text.isHorizontallyResizable = false
    text.textContainer?.lineFragmentPadding = 0
    text.textContainer?.widthTracksTextView = true
    text.textContainer?.heightTracksTextView = false
    documentView = text
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func scrollWheel(with event: NSEvent) {
    if outer { nextResponder?.scrollWheel(with: event) } else { super.scrollWheel(with: event) }
  }
  @discardableResult func show(
    _ value: String, width: CGFloat, y: CGFloat = 0, x: CGFloat = 0, size: CGFloat = 14,
    color: NSColor = Style.primary, clamp: Bool = false, console: Bool = false,
    streaming: Bool = false, entered: Bool = false
  ) -> CGFloat {
    let line: CGFloat = size == 14 ? 23.1 : clamp ? 16.5 : 18
    let paragraph = NSMutableParagraphStyle()
    paragraph.minimumLineHeight = line
    paragraph.maximumLineHeight = line
    paragraph.lineBreakMode = .byWordWrapping
    let font = Style.font(size)
    let attrs: [NSAttributedString.Key: Any] = [
      .font: font, .foregroundColor: color, .paragraphStyle: paragraph,
      .baselineOffset: max(0, (line - font.ascender + font.descender) / 2),
    ]
    let box = text.textContainer!
    let manager = text.layoutManager!
    let selected = text.selectedRange()
    if frame.width != width { frame.size.width = width }
    text.frame.size.width = width
    box.containerSize = NSSize(width: width, height: .greatestFiniteMagnitude)
    text.textStorage?.setAttributedString(NSAttributedString(string: value, attributes: attrs))
    if selected.length > 0 && NSMaxRange(selected) <= value.utf16.count {
      text.setSelectedRange(selected)
    }
    manager.ensureLayout(for: box)
    let height = ceil(max(line, manager.usedRect(for: box).height))
    let h = clamp ? min(50, height) : console ? min(160, height) : height
    outer = !console || h >= height
    frame = NSRect(x: x, y: y, width: width, height: h)
    text.frame.size = NSSize(width: width, height: height)
    if clamp { contentView.scroll(to: NSPoint(x: 0, y: height - h)) }
    if streaming && Style.motion && manager.numberOfGlyphs > 0 {
      text.wantsLayer = true
      var end = manager.lineFragmentUsedRect(
        forGlyphAt: manager.numberOfGlyphs - 1, effectiveRange: nil)
      end.size.width = max(end.width, 1)
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      fade.frame = text.bounds
      fade.startPoint = CGPoint(x: 0, y: 0.5)
      fade.endPoint = CGPoint(x: 1, y: 0.5)
      fade.colors = [
        NSColor.black.cgColor, NSColor.black.cgColor,
        NSColor.black.withAlphaComponent(0.45).cgColor, NSColor.clear.cgColor,
      ]
      fade.locations = [
        0, NSNumber(value: max(0, end.maxX - size * 3.5) / width),
        NSNumber(value: max(0, end.maxX - size * 1.4) / width),
        NSNumber(value: min(1, end.maxX / width)),
      ]
      // 仅作用于末行，已排完的各行保持不透明。
      if end.minY > 0 {
        let head = CALayer()
        head.frame = CGRect(x: 0, y: 0, width: width, height: end.minY)
        head.backgroundColor = NSColor.black.cgColor
        fade.sublayers = [head]
      } else {
        fade.sublayers = nil
      }
      text.layer?.mask = fade
      CATransaction.commit()
      if entered { text.enter() }
    } else {
      text.layer?.mask = nil
    }
    return h
  }
}
extension NSView {
  func enter(delay: Double = 0) {
    guard Style.motion, window?.isVisible == true else { return }
    wantsLayer = true
    let alpha = CABasicAnimation(keyPath: "opacity")
    alpha.fromValue = 0
    alpha.toValue = 1
    let position = CABasicAnimation(keyPath: "transform.translation.y")
    position.fromValue = 4
    position.toValue = 0
    let group = CAAnimationGroup()
    group.duration = Style.slow
    group.animations = [alpha, position]
    group.timingFunction = Style.easeOut
    group.beginTime = CACurrentMediaTime() + delay
    group.fillMode = .backwards
    layer?.add(group, forKey: "entry")
  }
}
