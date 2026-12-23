#if VERIFY
  import AppKit
  import Launcher
  import ExtProxy

  extension Verification {
    func verifyProxy() throws {
      let feature = work.installed.proxy!
      let rounds = Int(ProcessInfo.processInfo.environment["VOIDNIX_PROXY_ROUNDS"] ?? "1") ?? 1
      check(panel.open("proxy"), "进入代理")
      wait { feature.checkingProxy.ready }
      check(
        feature.checkingProxy.selection == "enable" && !feature.checkingProxy.scheduled,
        "首次打开选中核心，空配置无自动更新")
      try snapshot("proxy")
      key(125)
      key(36)
      check(panel.modal, "回车打开规则选择")
      key(125)
      key(36)
      wait { feature.checkingProxy.mode == "global" }
      check(!panel.modal, "模式选择后菜单收起")
      key(125)
      key(36)
      check(
        panel.currentScreen == "subscriptions" && feature.checkingProxy.selection == "add",
        "订阅入口清除搜索，选择添加订阅")
      try snapshot("proxy-subscriptions")
      key(36)
      check(panel.modal && fields().count == 2, "添加订阅弹窗")
      try snapshot("proxy-form")
      var edits = fields()
      edits[1].stringValue = "https://a.nodes.invalid/sub"
      NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: edits[1])
      check(edits[0].stringValue == "nodes", "空名称根据链接域名自动填充")
      edits[0].stringValue = "手写"
      edits[1].stringValue = ""
      NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: edits[1])
      check(edits[0].stringValue == "手写", "保留手写名称")
      edits = []
      key(36)
      check(
        feature.subscriptionState.count == 2 && feature.subscriptionState.valid, "空链接保存草稿并统一解析到期时区")
      panel.replaceQuery("手写")
      key(36)
      action("删除")
      check(panel.modal, "删除订阅要求确认")
      key(36)
      wait { !feature.finishing }
      check(feature.subscriptionState.count == 1, "删除后保存激活订阅")
      panel.replaceQuery("完全无匹配")
      check(feature.checkingProxy.selection == nil, "未匹配订阅时清除选中")
      try snapshot("proxy-empty")
      panel.replaceQuery("")
      key(125)
      key(36, [.command])
      check(panel.modal, "⌘回车打开订阅操作")
      try snapshot("proxy-actions")
      key(36)
      check(panel.modal && fields().count == 2, "无节点回车打开编辑")
      try snapshot("proxy-edit")
      check(
        !descendants(view).contains {
          ($0 as? Button)?.accessibilityLabel() == "删除" && !$0.isHiddenOrHasHiddenAncestor
        }, "唯一订阅无删除入口")
      key(53)
      let directory = tmp.appendingPathComponent("extensions/proxy")
      try feature.fixtureSubscriptions(directory)
      let entries = feature.tool.menu?.build() ?? []
      check(entries.map(\.title) == ["打开扩展", "已连接", "订阅：本地测试", "节点：东京"], "已连接菜单显示可用订阅与当前节点")
      check(
        entries[2].submenu?.items.count == 2
          && (entries[3].submenu?.items.first as? MenuAction)?.checked == true,
        "空订阅不进菜单，节点带勾")
      try snapshot("proxy-expired")
      entries[2].submenu?.performActionForItem(at: 1)
      wait { !feature.finishing }
      check(feature.subscriptionState.active == "临时", "切换订阅在服务回执后持久化")
      let panels = Set(NSApp.windows.compactMap { ($0 as? NSPanel).map(ObjectIdentifier.init) })
      entries[3].submenu?.performActionForItem(at: 0)
      settle()
      check(
        feature.subscriptionState.active == "临时"
          && NSApp.windows.compactMap { $0 as? NSPanel }.allSatisfy {
            panels.contains(ObjectIdentifier($0))
          },
        "旧菜单的节点动作失效，不发起连接或报错")
      let loaded = try replayExtension(ExtProxy.Feature.self, at: directory)
      check(loaded.subscriptionState.active == "临时", "重开后载入已保存的订阅选择")
      let file = directory.appendingPathComponent("config.json")
      check(isPrivateFile(file), "含控制凭据的代理偏好仅属主可读写")
      let external = try Data(contentsOf: file) + Data("\n".utf8)
      try external.write(to: file, options: .atomic)
      loaded.tool.menu?.build()[2].submenu?.performActionForItem(at: 0)
      check(loaded.finishing && loaded.subscriptionState.active == "临时", "回执前保留原订阅")
      wait { !loaded.finishing }
      let menu = loaded.tool.menu?.build()[2]
      check(
        loaded.subscriptionState.active == "临时" && menu?.title == "订阅：临时"
          && (menu?.submenu?.items.last as? MenuAction)?.checked == true,
        "偏好写入冲突后保留订阅与菜单勾选")
      check(flushEdits() && (try? Data(contentsOf: file)) == external, "退出保存不重试失败的选择或覆盖外部修改")
      waitForFinish(loaded.finish())
      try feature.fixtureSubscriptions(nil)
      key(53)
      check(panel.currentScreen == nil && panel.currentTool == "proxy", "回主屏")
      action("代理设置")
      check(panel.isSettings, "齿轮进入设置")
      try snapshot("proxy-config")
      key(36)
      check(
        feature.checkingProxy.menu && feature.tool.menu?.build().map(\.title) == ["打开扩展", "开启代理"],
        "未启用代理菜单隐藏节点和单个订阅")
      key(36)
      check((feature.tool.menu?.build() ?? []).isEmpty, "关闭后不再生成菜单")
      action("代理设置")
      feature.fixture("ready")
      func showsInstallScope() -> Bool {
        descendants(view).contains {
          guard let text = ($0 as? MarkdownView)?.string else { return false }
          return ["LaunchDaemon", "/Library/PrivilegedHelperTools", "/Library/Logs"].allSatisfy(
            text.contains)
        }
      }
      action("代理设置")
      action("卸载")
      check(panel.modal && showsInstallScope(), "完全卸载列明系统插件、日志和数据范围")
      try snapshot("proxy-uninstall")
      key(53)
      action("代理设置")
      action("已关闭")
      check(panel.modal, "首次安装要求显式确认")
      try snapshot("proxy-confirm")
      check(showsInstallScope(), "首次授权显示完整 Markdown 安装范围")
      key(53)
      check(!panel.modal && !feature.finishing, "首次安装取消不启动服务")
      action("已关闭")
      key(36)
      check(!feature.finishing && feature.isolated && !panel.modal, "验证身份在确认后也不能安装守护服务")
      for (title, id) in [("连接", "connections"), ("规则", "rules"), ("日志", "logs")] {
        action(title)
        check(panel.currentScreen == id, "切换至" + title)
        try snapshot("proxy-" + id)
      }

      feature.fixture("logs")
      wait { feature.checkingProxy.logs == 500 }
      panel.replaceQuery("[500] ")
      check(feature.checkingProxy.logs == 0, "日志环形缓冲淘汰第 500 行")
      panel.replaceQuery("[501] ")
      check(feature.checkingProxy.logs == 1, "日志环形缓冲保留第 501 行")
      panel.replaceQuery("")
      feature.fixture("reset-streams")
      check(feature.checkingProxy.logs == 0 && panel.currentScreen == "logs", "同状态重启重新建立当前流")
      action("日志")
      check(panel.currentScreen == nil, "同一按钮返回主屏")
      feature.fixture("reset")
      key(53)
      wait { panel.ready }
      try snapshot("proxy-home")
      var loop = [Double]()
      for n in 1...max(1, rounds) {
        weak var released: NSObject?
        let started = now()
        try autoreleasepool {
          check(panel.open("proxy"), "重新打开代理")
          released = feature.verifyingPage
          wait { feature.checkingProxy.ready }
          feature.fixture("traffic")
          if n == 1 {

            try snapshot("proxy-overview")

            feature.fixture("error")

            try snapshot("proxy-error")
            check(
              descendants(view).contains {
                ($0 as? Button)?.label == "重连" && !$0.isHiddenOrHasHiddenAncestor
              }, "连接错误保留重连按钮")

            feature.fixture("updating")
            check(
              descendants(view).contains {
                ($0 as? Button)?.label == "75%" && ($0 as? Button)?.enabled == false
              }, "核心更新显示进度且不可重复触发")
            try snapshot("proxy-download")

            feature.fixture("reset")
            feature.fixture("traffic")

          }
          action("定位到选中节点")
          check(feature.checkingProxy.selection == "node.香港 02", "定位当前节点")
          if n == 1 { try snapshot("proxy-enabled") }
          panel.replaceQuery("东京 09")
          check(feature.checkingProxy.selection == "node.东京 09", "节点过滤")
          if n == 1 {
            check(
              descendants(view).contains {
                ($0 as? Button)?.accessibilityLabel() == "定位到选中节点"
                  && ($0 as? Button)?.enabled == false
              }, "选中节点被过滤后禁用定位")
            try snapshot("proxy-filter")
            panel.replaceQuery("xyz")
            try snapshot("proxy-no-results")
          }
          panel.replaceQuery("")
          for id in ["connections", "rules", "logs"] {
            panel.showScreen(id)
            feature.fixture(id)
            if id == "logs" {
              wait { feature.checkingProxy.logs == 500 }
              check(
                feature.checkingProxy.atEnd && feature.checkingProxy.offset > 0,
                "日志保留最近 500 条并跟随至底部")
            }
            if n == 1 { try snapshot("proxy-loaded-" + id) }
            if id == "logs", n == 1 {
              key(125)
              let offset = feature.checkingProxy.offset
              check(!feature.checkingProxy.atEnd, "向前阅读暂停自动跟随")
              feature.fixture("additional")
              wait { feature.checkingProxy.logs == 500 }
              check(feature.checkingProxy.offset == offset, "新日志不抢占阅读位置")
            }
            panel.replaceQuery("test744.invalid")
            check(feature.checkingProxy.logs == 1, "筛选命中唯一记录 " + id)
            panel.replaceQuery("")
          }
          panel.showScreen(nil)
          feature.fixture("reset")
          key(53)
        }
        wait { panel.ready && released == nil }
        check(feature.verifyingPage == nil, "切屏与退出释放代理视图")
        loop.append(now() - started)
        if metrics { try snapshot("proxy-round-\(n)") }
      }
      if loop.count > 1 { report("代理重负载循环（含模拟数据与界面等待）", Array(loop.dropFirst())) }
      settle(0.55)
      try snapshot("proxy-closed")
      try verifyProxyPreferences(file)
      try verifySubscriptionRemoval(file)
      try verifySubscriptionAddress(file)
      print("代理验证通过 \(passed) 项")
    }

    private func verifyProxyPreferences(_ file: URL) throws {
      let proxy = work.installed.proxy!
      func change(_ fields: [String: Any], from source: Data? = nil) throws -> Data {
        let bytes = try source ?? Data(contentsOf: file)
        guard var json = try JSONSerialization.jsonObject(with: bytes) as? [String: Any] else {
          throw CocoaError(.fileReadCorruptFile)
        }
        json.merge(fields) { _, next in next }
        let data = try JSONSerialization.data(withJSONObject: json)
        try data.write(to: file, options: .atomic)
        return data
      }

      panel.present("proxy")
      panel.settings(true)
      defer { panel.dismiss() }
      wait { proxy.checkingProxy.ready }
      check(flushEdits() && !proxy.checkingProxy.menu, "代理偏好已保存")
      let external = try change(["mode": "global"])
      key(36)
      wait { panel.modal }
      key(53)
      check(
        proxy.checkingProxy.menu && !flushEdits() && (try? Data(contentsOf: file)) == external,
        "取消代理偏好冲突后保留本地编辑，退出不覆盖外部文件")
      check(
        flushEdits(resolving: .reload) && !proxy.checkingProxy.menu
          && proxy.checkingProxy.mode == "global" && (try? Data(contentsOf: file)) == external,
        "重新载入整份代理偏好并刷新菜单")
      _ = try change(["mode": "rule"])
      key(36)
      wait { panel.modal }
      action("写回原文件")
      check(flushEdits(), "确认后写回代理偏好")
      let reopened = try replayExtension(
        ExtProxy.Feature.self, at: file.deletingLastPathComponent())
      check(
        reopened.checkingProxy.menu && reopened.checkingProxy.mode == "global",
        "写回保留整份内存设置")
      waitForFinish(reopened.finish())

      proxy.fixture("idle")
      let running = try change(["menubarVisible": false])
      panel.present("proxy")
      wait { !proxy.checkingProxy.menu }
      check(proxy.tool.menu?.build().isEmpty == true, "常驻直连时允许载入菜单偏好")
      let changes: [(String, Any)] = [
        ("activeSubscriptionId", "other"), ("subscriptions", []), ("mixedPort", 7893),
        ("controllerPort", 9093), ("secret", "test-only"),
      ]
      for (field, value) in changes {
        let count = panel.noticeCount
        _ = try change([field: value, "menubarVisible": true], from: running)
        panel.present("proxy")
        wait { panel.noticeCount > count }
        check(!proxy.checkingProxy.menu, "核心运行时拒绝部分载入 · \(field)")
      }
      let notices = panel.noticeCount
      let blocked = try change(["mode": "rule", "menubarVisible": true], from: running)
      panel.present("proxy")
      wait { panel.noticeCount > notices }
      check(
        !proxy.checkingProxy.menu && proxy.checkingProxy.mode == "global",
        "运行参数变化时提示并保留整份代理偏好")
      key(36)
      wait { panel.modal }
      key(53)
      check(
        !flushEdits(resolving: .reload) && proxy.checkingProxy.mode == "global"
          && (try? Data(contentsOf: file)) == blocked,
        "手动载入也不能绕过运行参数检查")
      proxy.fixture("reset")
      check(
        flushEdits(resolving: .reload) && proxy.checkingProxy.mode == "rule"
          && proxy.checkingProxy.menu && (try? Data(contentsOf: file)) == blocked,
        "停止核心后可重新载入整份偏好")

      try proxy.fixtureSubscriptions(file.deletingLastPathComponent())
      check(flushEdits(), "保存可切换的测试订阅")
      let items = proxy.tool.menu?.build()[2].submenu
      let edited = try change(["autoUpdateIntervalHours": 6])
      key(36)
      items?.performActionForItem(at: 1)
      check(proxy.finishing, "菜单设置待保存时开始切换订阅")
      wait { panel.modal && !proxy.finishing }
      key(53)
      check(
        !flushEdits() && !proxy.checkingProxy.menu && proxy.subscriptionState.active == "本地测试"
          && (try? Data(contentsOf: file)) == edited,
        "切换失败后退出保存仍保护外部修改和本地菜单编辑")
      check(
        flushEdits(resolving: .reload) && proxy.checkingProxy.menu
          && proxy.subscriptionState.active == "本地测试" && (try? Data(contentsOf: file)) == edited,
        "冲突解决后不重试已撤销的订阅选择")
    }

    private func editSubscription(_ name: String) {
      panel.replaceQuery(name)
      key(36, [.command])
      key(125)
      key(36)
    }

    private func verifySubscriptionAddress(_ file: URL) throws {
      let proxy = work.installed.proxy!
      let directory = file.deletingLastPathComponent()
      func firstRow() throws -> [String: Any] {
        let data = try JSONSerialization.jsonObject(with: Data(contentsOf: file))
        guard let rows = (data as? [String: Any])?["subscriptions"] as? [[String: Any]],
          let first = rows.first
        else { throw CocoaError(.fileReadCorruptFile) }
        return first
      }
      panel.present("proxy")
      panel.showScreen("subscriptions")
      defer { panel.dismiss() }
      try proxy.fixtureSubscriptions(directory)
      check(flushEdits(), "保存改址测试订阅")
      let initial = try firstRow()
      let cache = try activeCache(file)
      let original = try Data(contentsOf: cache)
      editSubscription("本地测试")
      fields()[0].stringValue = "改名"
      key(36)
      wait { !proxy.finishing }
      let renamed = try firstRow()
      check(
        !panel.modal && renamed["name"] as? String == "改名"
          && renamed["updatedAt"] as? String == initial["updatedAt"] as? String
          && (try? Data(contentsOf: cache)) == original, "只改名称不重新下载")
      editSubscription("改名")
      let before = try Data(contentsOf: file)
      let replacement = "https://nodes.test.invalid/replacement"
      fields()[1].stringValue = replacement
      key(36)
      panel.closeOverlay()
      check(!proxy.finishing, "取消下载中的改址不阻塞退出")
      editSubscription("改名")
      settle()
      check(
        panel.modal && fields()[1].stringValue == initial["url"] as? String
          && (try? Data(contentsOf: file)) == before && (try? Data(contentsOf: cache)) == original,
        "旧请求不写入文件或关闭重新打开的表单")
      fields()[0].stringValue = "新订阅"
      for url in ["", "https://nodes.test.invalid/broken", replacement] {
        fields()[1].stringValue = url
        if url == replacement { try (before + Data("\n".utf8)).write(to: file, options: .atomic) }
        key(36)
        wait { !proxy.finishing }
        check(
          panel.modal && fields()[0].stringValue == "新订阅" && fields()[1].stringValue == url
            && proxy.subscriptionState.active == "改名" && (try? Data(contentsOf: cache)) == original,
          "拒绝清空、下载失败或保存冲突时保留订阅与表单 · " + url)
      }
      check(
        flushEdits() && (try? Data(contentsOf: file)) == before + Data("\n".utf8),
        "改址保存冲突保留外部文件")
      key(53)
      try proxy.fixtureSubscriptions(directory)
      check(flushEdits(), "准备改址重试")
      let target = try activeCache(file)
      editSubscription("本地测试")
      fields()[1].stringValue = "invalid"
      key(36)
      wait { !proxy.finishing }
      check(panel.modal, "下载失败可在原表单重试")
      fields()[1].stringValue = replacement
      key(36)
      wait { !proxy.finishing }
      let saved = try firstRow()
      check(
        !panel.modal && saved["url"] as? String == replacement && saved["proxyCount"] as? Int == 1
          && saved["expiresAt"] as? String == "" && saved["lastError"] == nil
          && (saved["updatedAt"] as? String)?.isEmpty == false
          && (try? String(contentsOf: target, encoding: .utf8))?.contains("replacement") == true,
        "原表单重试成功后地址、统计及缓存一起生效")
    }

    private func activeCache(_ file: URL) throws -> URL {
      let json = try JSONSerialization.jsonObject(with: Data(contentsOf: file))
      guard let id = (json as? [String: Any])?["activeSubscriptionId"] as? String else {
        throw CocoaError(.fileReadCorruptFile)
      }
      return file.deletingLastPathComponent().appendingPathComponent("subs/\(id).yaml")
    }

    private func verifySubscriptionRemoval(_ file: URL) throws {
      let proxy = work.installed.proxy!
      let directory = file.deletingLastPathComponent()
      let manager = FileManager.default
      func remove(_ name: String) {
        editSubscription(name)
        action("删除")
        key(36)
        check(proxy.finishing && proxy.subscriptionState.active == name, "删除回执前保留当前选择")
        wait { !proxy.finishing }
      }
      panel.present("proxy")
      panel.showScreen("subscriptions")
      defer { panel.dismiss() }
      wait { proxy.checkingProxy.ready }
      try proxy.fixtureSubscriptions(directory)
      check(flushEdits(), "准备删除冲突测试的订阅")
      let before = try activeCache(file)
      let original = try Data(contentsOf: before)
      let external = try Data(contentsOf: file) + Data("\n".utf8)
      try external.write(to: file, options: .atomic)
      remove("本地测试")
      check(
        proxy.subscriptionState.count == 3 && proxy.subscriptionState.active == "本地测试"
          && proxy.tool.menu?.build()[2].title == "订阅：本地测试"
          && (try? Data(contentsOf: before)) == original, "保存冲突后保留原列表、选择、菜单和缓存")
      check(flushEdits() && (try? Data(contentsOf: file)) == external, "退出时不重试失败的删除")

      try proxy.fixtureSubscriptions(directory)
      check(flushEdits(), "保存删除测试的订阅")
      let old = try activeCache(file)
      remove("本地测试")
      let reopened = try replayExtension(ExtProxy.Feature.self, at: directory)
      check(
        reopened.subscriptionState.count == 2 && reopened.subscriptionState.active == "临时"
          && !manager.fileExists(atPath: old.path), "删除后重开可见完整列表和新选择，旧缓存已清理")
      waitForFinish(reopened.finish())

      let cache = try activeCache(file)
      let target = directory.appendingPathComponent("test.yaml")
      try manager.moveItem(at: cache, to: target)
      try manager.createSymbolicLink(at: cache, withDestinationURL: target)
      let notices = panel.noticeCount
      remove("临时")
      let saved = try replayExtension(ExtProxy.Feature.self, at: directory)
      check(
        saved.subscriptionState.count == 1 && saved.subscriptionState.active == "未命名订阅"
          && proxy.subscriptionState.count == 1, "核心停止后可删除当前订阅并只保留草稿")
      check(
        panel.noticeCount > notices
          && (try? manager.destinationOfSymbolicLink(atPath: cache.path))
            == target.path
          && (try? Data(contentsOf: target)) == original,
        "清理失败单独提示，保留链接和目标，不撤销删除")
      waitForFinish(saved.finish())
    }
  }
#endif
