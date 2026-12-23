#if VERIFY
  import AppKit
  import Launcher
  import Bindings

  extension Verification {
    private func verifyPartial() throws {
      let book = CurrencyBook()
      let test = Panel(tools: work.tools) { text, _, english in
        let rows = ["A", "B"].map { id in
          Hit(
            owner: "base64", identity: id, title: id, detail: "", kind: .history, value: id,
            icon: "text")
        }
        let partial = book.lookup(input: text, inside: false, english: english)
        return SearchBatch(hits: partial.hits + rows, pending: partial.pending)
      }
      test.pasteboard = board
      test.replaceQuery("1万美元")
      wait { test.ready }
      check(test.titles == ["A", "B"], "网络未就绪时首批可以操作")
      key(125, in: test)
      check(test.selectedTitle == "B", "已选中第二行")
      wait { test.titles.count == 3 }
      check(test.selectedTitle == "B" && test.selection == 2, "慢响应插入后仍选中原行")
      test.replaceQuery("1万美元")
      wait { test.ready }
      check(test.titles == ["72500.00", "A", "B"], "缓存快速路径仍可用")
    }

    private func verifyGlobalLimit() {
      let query = "1万美元"
      // 让 13 个工具同分命中。汇率答案没有同名入口可替换，必须挤出末项。
      let entries = work.tools.filter { $0.id != "currency" }.prefix(13).map { tool in
        var entry = tool.entry
        entry.aliases = [query]
        return entry
      }
      let engine = Engine(
        files: work.files, clips: work.clips, math: work.math, rates: CurrencyBook(), tools: entries
      )
      let batch = engine.query(input: query, ticket: Ticket(), english: false)
      let first = entries.prefix(12).map(\.name)
      check(
        batch.pending != nil && batch.hits.map(\.title) == first,
        "全局初排按注册顺序保留前 12 个同分工具")
      let test = Panel(tools: work.tools) { text, _, _ in
        text == query ? batch : SearchBatch(hits: [], pending: nil)
      }
      test.pasteboard = board
      test.replaceQuery(query)
      wait { test.titles.first == "72500.00" }
      check(test.titles == ["72500.00"] + first.dropLast(), "异步答案和工具共用 12 个位置")
    }

    func verifyAnswers() throws {
      func open(_ id: String) {
        check(panel.open(id), "打开 " + id)
        wait { panel.ready }
      }
      func home() {
        for _ in 0..<3 where panel.currentTool != nil { key(53) }
        check(panel.currentTool == nil, "返回主界面")
        wait { panel.ready }
      }
      try verifyPartial()
      verifyGlobalLimit()
      func copied() -> String? { board.string(forType: .string) }
      func copyResult(_ expected: String) {
        let previous = panel.noticeCount
        key(36)
        let label = panel.lastNotice?.subviews.compactMap { $0 as? NSTextField }.first
        check(
          copied() == expected && panel.noticeCount == previous + 1
            && (panel.queuedNotices.last ?? label?.stringValue) == "已复制",
          "\(panel.currentTool ?? "主窗") 回车复制且触发新提示")
      }
      search("YQ==")
      check(!panel.titles.contains("a"), "短 Base64 在全局不触发")
      search("SGVsbG8=")
      check(panel.titles.contains("Hello") && !panel.titles.contains("Base64"), "全局解码并抑制重复入口")
      try snapshot("global-base64")
      search("")
      open("base64")
      try snapshot("base64")
      search("SGVsbG8=")
      check(panel.titles == ["Hello", "U0dWc2JHOD0="], "解码优先，编码第二")
      try snapshot("base64-hello")
      search("YQ==")
      check(panel.titles == ["a", "WVE9PQ=="], "扩展内接受短串")
      key(125)
      copyResult("WVE9PQ==")
      if let notice = panel.lastNotice {
        try snapshot("copied", of: notice)
        check(
          notice.window?.ignoresMouseEvents == true && notice.window?.isKeyWindow == false,
          "复制反馈不夺焦点")
      }
      panel.replaceQuery("中文")
      key(36)
      wait { panel.ready }
      check(copied() == Data("中文".utf8).base64EncodedString(), "输入后立即回车不执行旧行")
      search("AA==")
      check(panel.titles == ["QUE9PQ=="], "过滤控制码")
      home()
      open("time")
      check(panel.titles.count == 4, "当前时间四种格式")
      try snapshot("time")
      search("1704067200")
      check(
        panel.titles.count == 5 && panel.titles[2] == "1704067200000"
          && panel.titles[4] == "Mon, 01 Jan 2024 00:00:00 GMT", "Unix 秒与 UTC 互转")
      try snapshot("time-utc")
      key(125)
      key(125)
      copyResult("1704067200000")
      search("2024-01-01")
      check(panel.titles[3].hasPrefix("2024-01-01T00:00:00"), "纯日期保留本地午夜")
      try snapshot("time-day")
      search("hello")
      check(panel.titles.isEmpty, "无效日期无结果")
      try snapshot("time-bad")
      home()
      open("uuid")
      let values = panel.titles
      check(
        values.count == 2 && UUID(uuidString: values[0]) != nil && values[1].count == 21, "新标识符有效")
      try snapshot("uuid")
      copyResult(values[0])
      home()
      open("uuid")
      check(panel.titles != values, "重新进入生成新标识")
      home()
      open("ip")
      check(panel.titles == ["192.0.2.1", "中国 上海 上海", "Example ISP", "Voidnix"], "模拟 IP 响应及字段次序")
      try snapshot("ip")
      search("地址")
      check(panel.titles.isEmpty, "非地址不请求")
      search("999.999.999.999")
      check(panel.titles.isEmpty, "IPv4 每段不得超出范围")
      search("2606:4700:0000::1")
      check(panel.selectedTitle == "2606:4700::1", "规范化 IPv6 地址")
      work.settings.setEnglish(true)
      wait { panel.ready }
      check(
        panel.titles == ["2606:4700::1", "China Shanghai Shanghai", "Example ISP", "Voidnix"],
        "切换语言重新请求英文地名，保留地址和字段次序")
      work.settings.setEnglish(false)
      wait { panel.ready }
      check(panel.titles.dropFirst().first == "中国 上海 上海", "切回中文不复用英文地点")
      panel.replaceQuery("8.8.8.2")
      settle(0.02)
      search("8.8.8.3")
      settle(0.24)
      check(panel.selectedTitle == "8.8.8.3", "上一请求取消，不覆写新地址")
      copyResult("8.8.8.3")
      let success = panel.noticeCount
      search("::1")
      check(panel.titles == ["::1"], "回环地址无需公网查询")
      try snapshot("ip-private")
      search("8.8.8.6")
      key(36)
      check(
        panel.noticeCount == success && copied() == "8.8.8.3" && panel.selectedTitle == "查询失败",
        "错误行不可复制")
      search("8.8.8.4")
      check(panel.selectedTitle == "网络请求失败", "离线响应")
      panel.replaceQuery("8.8.8.5")
      key(36)
      wait { panel.ready }
      settle()
      check(
        panel.selectedTitle == "网络请求失败" && panel.noticeCount == success && copied() == "8.8.8.3",
        "超时保留可重试错误，等待中按回车不会触发自动重试或覆盖剪贴板")
      key(36)
      wait { panel.ready }
      check(panel.selectedTitle == "8.8.8.5" && copied() == "8.8.8.3", "回车重试恢复结果，保留原查询")
      copyResult("8.8.8.5")
      panel.replaceQuery("8.8.8.2")
      key(53)
      wait { panel.ready }
      check(panel.currentTool == nil, "离开时丢弃网络响应")
      let before = now()
      panel.replaceQuery("1万美元")
      wait { panel.ready }
      print(String(format: "汇率模拟请求首批 %.2f ms", now() - before))
      wait { panel.titles.contains("72500.00") }
      check(!panel.titles.contains("汇率") && !panel.titles.contains("9100.00"), "全局仅一个换算结果")
      try snapshot("global-currency")
      search("")
      open("currency")
      check(panel.titles.count == 7 && panel.titles[0] == "7.2500", "美元参考列表与精度")
      try snapshot("currency")
      search("1万美元")
      check(
        panel.titles.count == 7 && panel.titles[0] == "72500.00" && panel.titles[2] == "1307500.00",
        "中文量词与货币顺序")
      try snapshot("currency-usd")
      search("人民币725")
      check(panel.titles.first == "100.00", "人民币换美元")
      copyResult("100.00")
      search("USD")
      check(panel.titles.isEmpty, "缺金额不请求汇率")
      home()
      open("calculator")
      search("1+2")
      copyResult("3")
      home()
      try snapshot("answers-home")
      print("即时工具验证通过 \(passed) 项")
    }
  }
#endif
