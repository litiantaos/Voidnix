#if VERIFY
  import AppKit
  import Launcher
  import ExtProxy

  extension Verification {
    func verifyProxy() throws {
      let feature = work.installed.proxy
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
      feature.fixtureSubscriptions(true)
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
      feature.fixtureSubscriptions(false)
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
      print("代理验证通过 \(passed) 项")
    }
  }
#endif
