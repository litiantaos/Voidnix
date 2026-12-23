#if VERIFY
  import AppKit
  import Bindings
  import Launcher

  extension Usage {
    static func read(_ store: ProviderStore, kind: String, key: String, endpoint: String)
      async throws -> Usage
    {
      try await Task.sleep(for: .milliseconds(120))
      if key.hasPrefix("backup") { return .failure("请求失败: timeout") }
      if kind == "deepseek-balance" {
        return .balance(
          .init(
            isAvailable: !key.hasPrefix("low"),
            balanceInfos: [
              .init(
                currency: "CNY", totalBalance: "110.42", grantedBalance: "10",
                toppedUpBalance: "100.42")
            ], error: nil))
      }
      let now = Int64(Date().timeIntervalSince1970 * 1000)
      return .quota(
        .init(
          level: "max",
          fiveHour: key.hasPrefix("weekly")
            ? nil : .init(percentage: 78, nextResetTime: now + 10_800_000),
          weekly: .init(percentage: 42, nextResetTime: now + 345_600_000), totalCalls: 1234,
          totalTokens: 1_234_567,
          tokensSeries: [
            4, 10, 5, 4, 8, 22, 8, 0, 12, 45, 23, 17, 31, 34, 36, 12, 8, 8, 15, 13, 19, 12, 38, 15,
            19, 7, 4, 29, 32, 3,
          ], error: nil))
    }
  }
  extension Feature {
    package var idle: Bool { !busy }

    package func installExample() throws {
      let rows = [
        ProviderDefinition(
          id: "z", name: "智谱", chatEndpoint: "https://open.bigmodel.cn/api/coding/paas/v4",
          responsesEndpoint: "https://open.bigmodel.cn/api/v1",
          anthropicEndpoint: "https://open.bigmodel.cn/api/anthropic", models: ["glm-5", "glm-4"],
          keys: [
            .init(id: "a", label: "主号", apiKey: "sample-key-123456"),
            .init(id: "b", label: "备用", apiKey: "backup-key-123456"),
          ], usageKind: ""),
        ProviderDefinition(
          id: "d", name: "DeepSeek", chatEndpoint: "https://api.deepseek.com/v1",
          responsesEndpoint: "", anthropicEndpoint: "", models: ["deepseek-chat"],
          keys: [.init(id: "c", label: "默认", apiKey: "token1-123456")], usageKind: ""),
      ]
      try credentialsStore.save(rows, persist: store.save)
      publish(rows)
    }
  }

  extension Feature {
    package func ready(in view: NSView) -> Bool {
      func find(_ root: NSView) -> [Meter] {
        if let meter = root as? Meter { return [meter] }
        return root.subviews.flatMap { find($0) }
      }
      let items = find(view)
      return items.count == providers.reduce(0) { $0 + $1.keys.count }
        && items.allSatisfy { !$0.usage.loading }
    }
    package func verifyFormatting(_ check: (Bool, String) -> Void) {
      check(
        Meter.remaining(180000, "5h", now: 0) == "3m"
          && Meter.remaining(180000, "7d", now: 0) == "0.1h", "短时间窗口")
      check(
        Meter.remaining(72_000_000, "5h", now: 0) == "20h"
          && Meter.remaining(129_600_000, "7d", now: 0) == "1.5d", "窗口倒计时")
      check(
        Meter.remaining(0, "7d", now: 0) == "—" && Meter.remaining(1000, "5h", now: 1) == "0h",
        "无效和已到期时间")
      check(
        [0, 1200, 3_456_000, 2e9].map { Meter.compact($0) } == ["0", "1.2K", "3.5M", "2B"], "紧凑用量单位"
      )
      check(
        [Double.nan, -5, 70.5, 150].map { Meter.percent(.init(percentage: $0, nextResetTime: 0)) }
          == [0, 0, 71, 100], "百分比舍入与限幅")
      check(ProviderDefinition.label("https://api.example.com/v1") == "EXAMPLE", "按域名生成提供商名")
      var provider = providers[0]
      provider.chatEndpoint = "https://notdeepseek.com/"
      check(provider.monitor.isEmpty, "拒绝近似域名的自动用量查询")
      let total = Usage.quota(
        .init(
          level: "unknown", fiveHour: nil, weekly: nil, totalCalls: 12, totalTokens: 0,
          tokensSeries: [], error: nil))
      check(
        total.windows.isEmpty && total.summary?.totalCalls == 12 && total.level.isEmpty,
        "仅返回调用次数时 30d 卡独立显示")
    }
  }
#endif
