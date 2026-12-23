#if VERIFY
  import AppKit
  import Launcher

  extension Verification {
    /// 读取实际挂载的控件。按钮相对父视图的位置与绘制图标的局部坐标分别检查。
    func verifyControlLayout(in bar: NSView, name: String) {
      let nodes = descendants(view)
      let visible = nodes.compactMap { $0 as? Button }.filter {
        !$0.isHiddenOrHasHiddenAncestor && !$0.visibleRect.isEmpty
      }
      var slots = [NSRect]()
      var issues = [String]()
      for case let label as NSTextField in nodes
      where !label.isEditable && !label.isHiddenOrHasHiddenAncestor && !label.visibleRect.isEmpty
        && label.clipsCaption
      {
        issues.append("标签截断 " + String(label.stringValue.prefix(36)))
      }
      if !input.isHiddenOrHasHiddenAncestor, !input.frame.isEmpty { slots.append(input.frame) }
      for button in visible {
        let label = button.label.isEmpty ? button.symbol : button.label
        if button.isDescendant(of: bar) {
          let slot = button.convert(button.bounds, to: bar)
          if !bar.bounds.contains(slot) || abs(slot.midY - bar.bounds.midY) > 0.5
            || slots.contains(where: { $0.intersects(slot.insetBy(dx: 0.5, dy: 0.5)) })
          {
            issues.append("搜索栏 " + label)
          }
          slots.append(slot)
        }
        if !button.symbol.isEmpty, let image = button.subviews.first {
          if !button.bounds.contains(image.frame)
            || abs(image.frame.midY - button.bounds.midY) > 0.5
            || (button.label.isEmpty && abs(image.frame.midX - button.bounds.midX) > 0.5)
          {
            issues.append("图标 " + label)
          }
        }
        if !button.label.isEmpty, button.accessibilityRole() != .popUpButton {
          let needed =
            button.label.textWidth(12, .medium)
            + (button.symbol.isEmpty ? 0 : Style.iconSize + Style.spacing)
          if needed > button.bounds.width - 8 + 0.5 { issues.append("截断 " + label) }
        }
      }
      check(issues.isEmpty, name + " 搜索栏无重叠、按钮文字与图标完整居中 " + issues.joined(separator: "、"))
    }

    func verifyLayout() throws {
      panel.present()
      wait { panel.ready }
      autoreleasepool {
        let icon = Button("add-line", width: 52)
        let action = Button.action("Add", icon: "add-line") {}
        let bar = NSView.toolbar(icon, action)
        view.place(bar, Style.inset, Style.chrome, bar.frame.width, bar.frame.height)
        defer { bar.removeFromSuperview() }
        for width: CGFloat in [52, 36, 28] {
          icon.frame.size.width = width
          icon.layoutSubtreeIfNeeded()
          check(icon.subviews.first?.frame.midX == width / 2, "图标按钮改宽后仍居中")
        }
        check(abs(action.frame.minX - 52 - Style.spacing) < 0.01, "工具栏按钮间距")
        let code = NSTextField.caption("00:00:01:00", size: 12, weight: .medium)
        bar.addSubview(code)
        code.frame.size = code.captionSize
        check(!code.clipsCaption, "单行标签完整显示到帧的时间码")
        code.frame.size.width /= 2
        check(code.clipsCaption, "捕获外框无重叠但文字截断的标签")
        icon.toolTip = "动作"
        check(icon.accessibilityLabel() == "动作", "动态提示同步辅助功能名称")
      }
      for message in [
        "已复制", "Task complete", String(repeating: "输出失败\n", count: 700),
        String(repeating: "A", count: 100_000),
      ] {
        let sample = Panel(tools: []) { _, _, _ in throw CocoaError(.featureUnsupported) }
        sample.message(message, error: true)
        guard let card = sample.lastNotice,
          let label = card.subviews.compactMap({ $0 as? NSTextField }).first,
          let icon = card.subviews.compactMap({ $0 as? NSImageView }).first
        else {
          check(false, "独立提示包含文本与图标")
          return
        }
        let bounds = card.bounds
        check(
          bounds.width <= 384 && bounds.height <= 88 && label.stringValue.count <= 512
            && abs(icon.frame.midY - bounds.midY) <= 0.5
            && abs(label.frame.midY - bounds.midY) <= 0.5
            && icon.frame.minX == bounds.maxX - label.frame.maxX
            && label.frame.minX - icon.frame.maxX == Style.spacing,
          "短提示和长错误保持对齐且高度受限（\(message.utf8.count) 字节）")
      }
      verifyFileControls()
      try verifySearchNavigation()
      verifyTextPreview()
      for english in [false, true] {
        work.settings.setEnglish(english)
        for dark in [false, true] {
          work.settings.setTheme(dark ? 2 : 1)
          let name = (english ? "en" : "zh") + (dark ? "-dark" : "-light")
          try verifyFormLayout(name)
          try verifyTextInput(name)
        }
      }
      print("组件布局与输入验证通过 \(passed) 项")
    }
    private func verifyFileControls() {
      let files = [URL(fileURLWithPath: "/a"), URL(fileURLWithPath: "/b")]
      var selected: URL?
      var moved = [Int]()
      let picker = FilePanel(clear: {}, append: {}, remove: { _ in })
      view.addSubview(picker)
      defer { picker.removeFromSuperview() }
      picker.update(files, locked: false, select: { selected = $0 }, move: { moved = [$0, $1] })
      picker.heading("文件列表", detail: " (2)")
      settle()
      guard let list = picker.subviews.compactMap({ $0 as? NSScrollView }).first?.documentView
      else {
        check(false, "文件列表滚动区")
        return
      }
      let buttons = list.subviews.compactMap { $0 as? Button }
      let height = Style.controlHeight + Style.spacing
      check(buttons.count == 6 && list.bounds.height == 2 * height + 1, "文件列表按钮和分隔线占位")
      for i in files.indices {
        let row = buttons[(3 * i)..<(3 * i + 3)]
        let y = CGFloat(i) * (height + 1) + height / 2
        check(
          row.allSatisfy { $0.frame.midY == y && $0.frame.height == Style.controlHeight }
            && zip(row, row.dropFirst()).allSatisfy {
              $1.frame.minX - $0.frame.maxX == Style.spacing
            }
            && row.last?.frame.maxX == list.bounds.maxX, "文件行操作居中，按钮等距并右对齐")
        pointer(.leftMouseDown, in: list, at: NSPoint(x: Style.inset, y: y))
        check(selected == files[i], "文件点击命中对应行")
      }
      buttons[1].click?()
      check(moved == [0, 1] && !buttons[0].enabled && !buttons[4].enabled, "文件移动方向及首末项边界")
      picker.update(files, locked: true)
      check(
        list.subviews.isEmpty
          && !descendants(picker).contains { $0 is Button && !$0.isHiddenOrHasHiddenAncestor },
        "处理时收起可修改文件的按钮")
      for compact in [false, true] {
        let group = ProgressGroup(compact: compact)
        let bar = group.cancelling {}
        guard let track = group.subviews.first, let button = bar.subviews.last else {
          check(false, "进度控件缺失")
          return
        }
        check(
          track.frame.midY == group.bounds.midY && button.frame.midY == group.frame.midY
            && button.frame.minX - group.frame.maxX == Style.inset
            && bar.bounds.maxX == button.frame.maxX
            && (compact
              ? track.frame.maxX == group.bounds.maxX : track.frame.minX == group.bounds.minX),
          "进度条、数字与取消按钮按紧凑或常规顺序居中")
      }
      var updates = [Int]()
      let slider = ValueSlider(value: 1, range: 0...2, hint: "数值") { updates.append($0) }
      _ = slider.accessibilityPerformIncrement()
      _ = slider.accessibilityPerformIncrement()
      _ = slider.accessibilityPerformDecrement()
      check(updates == [2, 1] && slider.frame.height == Style.controlHeight, "滑块与按钮等高且不重复提交边界值")
    }

    private func verifyEmptyState(_ text: String) {
      func label() -> NSView? {
        descendants(view).first {
          !$0.isHiddenOrHasHiddenAncestor && $0.accessibilityRole() == .staticText
            && $0.accessibilityValue() as? String == text
        }
      }
      wait { label() != nil }
      settle()
      guard let title = label(), let group = title.superview, let icon = group.subviews.first else {
        check(false, "空状态缺少可访问的标题")
        return
      }
      let rect = group.convert(group.bounds, to: view)
      check(
        abs(rect.midX - view.bounds.midX) <= 0.5
          && abs(rect.midY - view.bounds.midY - Style.chrome / 2) <= 0.5
          && title.frame.midX == icon.frame.midX
          && title.frame.minY - icon.frame.maxY == Style.inset,
        text + " 图标与标题对齐，整体居中于搜索栏下方")
    }
    private func verifySearchNavigation() throws {
      panel.makeFirstResponder(input)
      search("vxnothing__qa")
      verifyEmptyState("无结果")
      search("/")
      let editor = input.currentEditor()
      let first = descendants(view).first {
        $0.accessibilityRole() == .row && $0.isAccessibilitySelected()
      }
      check(
        first?.accessibilityLabel() == "剪贴板" && first?.accessibilityPerformPress() == true,
        "可从选中行执行首个工具")
      check(
        panel.currentTool == "clipboard" && input.placeholderAttributedString?.string == "搜索复制记录",
        "进入剪贴板更新搜索提示")
      check(
        input.accessibilityLabel() == input.placeholderAttributedString?.string && editor != nil
          && editor === input.currentEditor(), "进入扩展时搜索提示与读屏名称同步，复用输入焦点")
      verifyEmptyState("暂无剪贴板记录")
      // 系统编辑器复用时会将宽度对齐屏幕像素。检查提示的实际右边界，忽略字形抗锯齿差异。
      func promptEdge() throws -> CGFloat {
        guard let bitmap = input.bitmapImageRepForCachingDisplay(in: input.bounds) else {
          throw CocoaError(.fileReadUnknown)
        }
        input.cacheDisplay(in: input.bounds, to: bitmap)
        for x in (0..<bitmap.pixelsWide).reversed() {
          if (0..<bitmap.pixelsHigh).contains(where: {
            (bitmap.colorAt(x: x, y: $0)?.alphaComponent ?? 0) > 0.1
          }) {
            return CGFloat(x) * input.bounds.width / CGFloat(bitmap.pixelsWide)
          }
        }
        throw CocoaError(.fileReadUnknown)
      }
      let reused = try promptEdge()
      panel.makeFirstResponder(nil)
      panel.makeFirstResponder(input)
      let refocused = try promptEdge()
      check(refocused > 0 && abs(reused - refocused) <= 1, "复用编辑器与重新聚焦后绘制同一提示")
      guard
        let select = descendants(view).first(where: {
          $0.accessibilityRole() == .popUpButton && $0.isAccessibilityElement()
            && !$0.isHiddenOrHasHiddenAncestor
        })
      else {
        check(false, "剪贴板可访问的类型筛选")
        return
      }
      check(select.accessibilityPerformShowMenu() && select.isAccessibilityExpanded(), "可展开下拉菜单")
      let menu = descendants(view).first(where: { $0.accessibilityRole() == .menu })
      let active = panel.accessibilityChildren()?.compactMap { $0 as? NSView }
      check(active?.count == 1 && active?.first === menu, "菜单展开后不再读出背后的按钮")
      let options = menu?.accessibilityChildren() as? [NSAccessibilityElement] ?? []
      check(
        options.compactMap { $0.accessibilityLabel() } == panel.dropdownOptions
          && options.count == 4, "下拉菜单可读选项与键盘选项相同")
      key(125)
      check(
        options[1].isAccessibilitySelected() && options[1].accessibilityPerformPress()
          && !panel.modal, "键盘与辅助功能共享选项和确认动作")
      settle()
      panel.settings(true)
      settle()
      check(
        input.accessibilityLabel() == "搜索设置"
          && descendants(view).contains {
            $0.accessibilityRole() == .row && $0.accessibilityLabel()?.contains("记录保留时长") == true
          }, "设置行可读且搜索框进入子页")
      let settings = descendants(view).compactMap { $0 as? SettingsView }.first(where: {
        !$0.isHiddenOrHasHiddenAncestor
      })
      let labels = settings?.accessibilityChildren()?.compactMap { $0 as? NSView }.filter {
        $0.accessibilityRole() == .row
      }
      check(
        labels?.count == 3 && labels?.first?.accessibilityLabel()?.contains("快捷键") == true
          && labels?.last?.accessibilityLabel()?.contains("清空") == true, "设置辅助功能顺序与画面从上到下一致")
      key(53)
      key(53)
      wait { panel.ready }
      check(
        panel.currentTool == nil
          && input.accessibilityLabel() == input.placeholderAttributedString?.string,
        "返回主页面恢复提示")
    }

    private func verifyTextPreview() {
      let frame = view.bounds.insetBy(dx: Style.inset, dy: Style.inset)
      for value in ["双语预览 abc", "第一行\nSecond line", String(repeating: "voidnix", count: 2500)] {
        autoreleasepool {
          let preview = NSScrollView.textPreview(value, in: frame)
          view.addSubview(preview)
          defer { preview.removeFromSuperview() }
          settle()
          guard let reader = preview.documentView as? NSTextView else {
            check(false, "预览文本视图")
            return
          }
          check(!reader.isEditable && reader.isSelectable && reader.string == value, "预览只读且可完整选取")
          check(abs(reader.frame.width - preview.contentSize.width) < 1, "文本预览不产生横向溢出")
          if value.count < 100 {
            let measured = reader.attributedString().boundingRect(
              with: frame.size, options: .usesLineFragmentOrigin)
            let inset = reader.textContainerInset
            check(
              abs(inset.width + measured.width / 2 - frame.width / 2) <= 1
                && abs(inset.height + measured.height / 2 - frame.height / 2) <= 1,
              "短文本预览水平和垂直居中")
          } else {
            check(
              reader.textContainerInset == .zero && preview.documentVisibleRect.minY < 1,
              "长文本从顶部显示")
            reader.scrollRangeToVisible(NSRange(location: reader.string.utf16.count - 1, length: 1))
            settle()
            check(preview.documentVisibleRect.minY > 0, "无空格长文本换行且末尾可达")
          }
        }
      }
    }
    private func verifyFormLayout(_ name: String) throws {
      let message = localized(
        "两次输入的密码必须一致，请重新确认密码。", "The passwords do not match. Enter the same password twice to save."
      )
      let description = localized(
        "两次输入一致后确定，均留空则清除密码",
        "Enter twice to confirm. Leave both fields blank to clear the password.")
      var saved = 0
      var cancelled = 0
      panel.form(
        localized("密码", "Password"),
        fields: [
          Field(localized("密码", "Password"), secret: true),
          Field(localized("确认密码", "Confirm password"), secret: true),
        ], size: .small, delete: { cancelled += 1 }, footnote: description,
        onCancel: { cancelled += 1 },
        submit: { values in
          guard values[0] == values[1] else { return message }
          saved += 1
          return nil
        })
      settle()
      guard fields().count == 2, let host = fields()[0].enclosingScrollView?.superview,
        let label = host.subviews.compactMap({ $0 as? NSTextField }).first(where: {
          $0.stringValue == description
        }), let bar = input.superview
      else {
        check(false, "未挂载双密码弹窗")
        return
      }
      func checkFooter() {
        let buttons = host.subviews.compactMap { $0 as? Button }.sorted {
          $0.frame.minX < $1.frame.minX
        }
        let needed =
          label.cell?.cellSize(
            forBounds: NSRect(x: 0, y: 0, width: label.bounds.width, height: 2000)
          ).height ?? 0
        check(
          buttons.count == 3
            && buttons.allSatisfy { abs($0.frame.midY - buttons[0].frame.midY) < 0.5 }
            && zip(buttons, buttons.dropFirst()).allSatisfy {
              $1.frame.minX - $0.frame.maxX >= Style.spacing - 0.5
            }
            && label.frame.maxY <= buttons[0].frame.minY && label.frame.height >= needed - 0.5
            && needed > 0,
          "小弹窗底栏按钮同高、说明完整且无重叠")
        verifyControlLayout(in: bar, name: name)
      }
      checkFooter()
      fields()[0].stringValue = "A"
      key(76)
      settle()
      check(
        panel.modal && label.stringValue == message && saved == 0 && cancelled == 0,
        "小键盘回车触发校验并保留草稿")
      checkFooter()
      try snapshot("form-error-" + name)
      fields()[1].stringValue = "A"
      key(36)
      check(!panel.modal && saved == 1 && cancelled == 0, "主键回车只保存一次")
    }

    private func verifyTextInput(_ name: String) throws {
      var result: String?
      panel.dialog(localized("编辑文本", "Edit Text"), "", edit: "") { result = $0 }
      settle()
      guard let editor = panel.firstResponder as? NSTextView,
        let area = editor.enclosingScrollView?.superview as? TextArea,
        let hint = area.subviews.first(where: { $0 is TextHint })
      else {
        check(false, "通用编辑弹窗缺少文本焦点")
        return
      }
      let range = NSRange(location: NSNotFound, length: 0)
      editor.setMarkedText(
        "pin", selectedRange: NSRange(location: 3, length: 0), replacementRange: range)
      check(editor.hasMarkedText() && hint.isHidden, "通用编辑框拼音预编辑隐藏提示")
      editor.insertText("", replacementRange: editor.markedRange())
      check(editor.string.isEmpty && !hint.isHidden, "取消预编辑恢复提示")
      let sample = String(repeating: "Native 文本\n", count: 48)
      editor.insertText(sample, replacementRange: range)
      settle()
      editor.scrollRangeToVisible(NSRange(location: sample.utf16.count, length: 0))
      check(editor.enclosingScrollView!.contentView.bounds.minY > 0, "长文本滚动到末行")
      try snapshot("edit-" + name)
      key(76, .command)
      check(!panel.modal && result == sample, "命令键加小键盘回车提交完整文本")
      panel.dialog("Edit", "", edit: sample) { _ in result = nil }
      key(53)
      check(!panel.modal && result == sample, "编辑取消不提交")
    }
  }
#endif
