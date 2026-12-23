#if VERIFY
  import AppKit
  import Bindings
  import Launcher

  extension Feature {
    package var checkingProxy:
      (
        ready: Bool, mode: String, menu: Bool, scheduled: Bool, selection: String?, logs: Int,
        atEnd: Bool, offset: CGFloat
      )
    {
      (
        core != nil && inspection == nil, document.value.mode, document.value.menubarVisible,
        scheduled != nil,
        page?.list.selection, page?.diagnostics.displayed ?? 0, page?.diagnostics.atEnd ?? false,
        page?.diagnostics.offset ?? 0
      )
    }
    package var subscriptionState: (count: Int, active: String, valid: Bool) {
      let rows = document.value.subscriptions
      let values = ["2024-01-15 12:30:45", "2024-01-15T12:30:45.000Z", "2024-01-15 20:30:45 +0800"]
        .compactMap(Subscription.from)
      return (
        rows.count, document.value.active?.title ?? "", values.count == 3 && Set(values).count == 1
      )
    }
    package func fixtureSubscriptions(_ directory: URL?) throws {
      guard !live, let page else { return }
      let options = Options()
      if let directory {
        let target = Subscription(name: "临时", proxyCount: 1)
        let sub = Subscription(
          name: "本地测试", url: "https://nodes.test.invalid", expiresAt: "2024-01-15T12:30:45.000Z",
          proxyCount: 320, lastError: "模拟网络连接失败")
        let cache = try directory.appendingPathComponent("subs").privateDirectory()
        for item in [sub, target] {
          try "proxies: [{name: test, type: ss}]".write(
            to: cache.appendingPathComponent(item.id + ".yaml"), atomically: true, encoding: .utf8)
        }
        document.value.subscriptions = [sub, target, Subscription()]
        document.value.activeSubscriptionId = sub.id
        document.value.menubarVisible = true
        state.enabled = true
        menuGroup = ProxyGroup(
          name: "节点", selected: "东京", nodes: [ProxyNode(name: "东京", delay: 55)])
      } else {
        menuGroup = nil
        document.value = options
        state = service.current()
      }
      page.render()
    }
    package var isolated: Bool {
      !live && !document.value.tunConfirmed && !state.running && !state.enabled
    }
    package var verifyingPage: NSObject? { page?.root }
    package func fixture(_ kind: String) {
      guard !live, let page else { return }
      switch kind {
      case "ready":
        core = CoreStatus(
          downloaded: true, version: "v1.19.27", downloading: false, daemonInstalled: false)
        page.render()
      case "idle":
        state.running = true
      case "traffic":
        core = CoreStatus(
          downloaded: true, version: "v1.19.27", downloading: false, daemonInstalled: true)
        state.enabled = true
        page.restart()
        page.groups = [
          ProxyGroup(
            name: "选择节点", selected: "香港 02",
            nodes: (1...320).map { n in
              let label = String(format: n % 2 == 0 ? "香港 %02d" : "东京 %02d", n)
              return ProxyNode(name: label, delay: UInt32(12 + n % 65))
            })
        ]
        for n in 0..<84 {
          page.traffic.append(
            up: UInt64(n * n * 34), down: UInt64(1800 + abs(sin(Double(n) * 0.26) * 2_400_000)))
        }
        page.render()
      case "error":
        error = "模拟连接中断"
        latest = UpdateInfo(hasUpdate: true, current: "1.0", latest: "2.0")
        page.render()
      case "updating":
        error = ""
        operation = .update
        state.received = 1500
        state.total = 2000
        page.render()
      case "reset-streams":
        completed(.restart)
      case "connections":
        page.diagnostics.connections(
          (1...2048).map { n in
            ProxyConnection(
              id: "\(n)", network: "tcp", host: "test\(n).invalid", address: "192.0.2.1",
              port: "80", process: "Test", node: "DIRECT", upload: 4096, download: 120104)
          })
      case "rules":
        page.diagnostics.rules(
          (1...8192).map { n in
            ProxyRule(
              kind: "DOMAIN", payload: "test\(n).invalid", proxy: n % 2 == 0 ? "DIRECT" : "选择节点")
          })
      case "logs":
        for n in 1...1000 {
          page.diagnostics.log(
            n % 2 == 0 ? "info" : "debug",
            "[\(n)] TCP 192.0.2.3:65409 → test\(n).invalid:443 match test proxy DIRECT")
        }
      case "additional": page.diagnostics.log("warning", "[1001] next frame")
      case "reset":
        operation = nil
        error = ""
        latest = nil
        state = service.current()
        core = CoreStatus(
          downloaded: false, version: "", downloading: false, daemonInstalled: false)
        page.restart()
      default: break
      }
    }
  }
#endif
