#if VERIFY
  import AppKit
  import Bindings
  import ExtSystemStatus
  import Launcher

  extension Verification {
    func statusExample() -> (SystemStaticInfo, SystemSnapshot) {
      let info: SystemStaticInfo = .init(
        hostname: "Test Mac", osName: "macOS", osVersion: "26.2", model: "Mac16,1",
        cpuModel: "Apple M4", cpuCores: 10, gpuModel: "Apple M4", gpuCores: 10,
        totalMemory: 25_769_803_776,
        disks: [
          .init(
            name: "Macintosh HD", mountPoint: "/", fsType: "apfs", kind: "SSD", removable: false,
            total: 536_870_912_000)
        ])
      let data: SystemSnapshot = .init(
        cpuUsage: 14.2, cpuCoresUsage: [16, 25, 14, 56, 72, 81, 96, 44, 3, 35], cpuTemp: 47,
        usedMemory: 18_253_611_008, availableMemory: 7_516_192_768, totalMemory: 25_769_803_776,
        usedSwap: 629_145_600, totalSwap: 1_073_741_824, loadOne: 6, loadFive: 5, loadFifteen: 4.2,
        thermal: "nominal", lowPowerMode: false,
        disksUsage: [
          .init(
            name: "Macintosh HD", mountPoint: "/", kind: "SSD", removable: false,
            used: 485_331_304_448, total: 536_870_912_000)
        ],
        battery: .init(
          level: 72, state: "charging", cycles: 65, health: 96, timeToEmpty: nil, timeToFull: 68,
          adapterWatts: 70, temperature: 34.6), netUp: 55296, netDown: 3_145_728,
        localIp: "192.0.2.15", uptime: 183600,
        processes: [
          .init(name: "Demo", cpu: 88.4, memory: 917_504_000),
          .init(name: "Finder", cpu: 17.7, memory: 285_212_672),
          .init(name: "Mail", cpu: 1.2, memory: 241_172_480),
        ])
      return (info, data)
    }

    private func verifyMenuLabels() {
      let original = Language.english
      defer { Language.english = original }
      var sample = MenuSample(
        cpuUsage: 12.4, usedMemory: 7_000_000_000, totalMemory: 16_000_000_000, temperature: 48.6)
      Language.english = false
      check(sample.menuLabel == "CPU 12% · 内存 44% · 49°C", "菜单显示 CPU、内存和温度")
      Language.english = true
      check(sample.menuLabel == "CPU 12% · Memory 44% · 49°C", "英文菜单使用同一次采样")
      sample.cpuUsage = 8
      sample.usedMemory = 8_000_000_000
      sample.temperature = nil
      check(sample.menuLabel == "CPU 8% · Memory 50%", "英文菜单省略不可用温度")
      Language.english = false
      check(sample.menuLabel == "CPU 8% · 内存 50%", "菜单省略不可用温度")
      sample.cpuUsage = 3
      sample.usedMemory = 0
      sample.totalMemory = 0
      check(sample.menuLabel == "CPU 3%", "内存总量为零时不展示占比")
      sample = MenuSample(cpuUsage: 100, usedMemory: 1, totalMemory: 1, temperature: 100)
      for english in [false, true] {
        Language.english = english
        let menu = NSMenu()
        menu.addItem(MenuAction(sample.menuLabel))
        let width = sample.menuLabel.size(withAttributes: [.font: NSFont.menuFont(ofSize: 0)]).width
        check(menu.size.width >= width, "菜单宽度可容纳三位数的 CPU、内存和温度")
      }
    }

    func verifyStatus() throws {
      verifyMenuLabels()
      let feature = work.installed.systemStatus!
      let info: SystemStaticInfo
      var data: SystemSnapshot
      (info, data) = statusExample()
      feature.sample = (info, data)
      check(feature.visible && !feature.showingMenu, "未展示菜单时不建立采样器")
      check(work.menuSections.map(\.order).prefix(3).elementsEqual([30, 40, 110]), "状态行独立排序")
      search("/system-status")
      key(36)
      check(panel.currentTool == "system-status" && feature.rendered > 0, "从搜索进入系统状态")
      check(panel.frame.height == 540, "七张卡片高度")
      try snapshot("status")
      panel.appearance = NSAppearance(named: .darkAqua)
      try snapshot("status-dark")
      panel.appearance = NSAppearance(named: .aqua)
      settle()
      let boxes = feature.fields
      check(boxes.count == 3, "设备和内网中共有三个可复制字段")
      for (i, text) in [#"MacBook Pro 14" (M4, 2024)"#, info.hostname, data.localIp].enumerated() {
        feature.press(NSPoint(x: boxes[i].midX, y: boxes[i].midY))
        check(board.string(forType: .string) == text, "复制原始字段 \(i+1)")
      }
      action("设置")
      check(panel.isSettings && panel.frame.height == 520, "进入设置回到标准高度")
      try snapshot("status-settings")
      key(36)
      feature.setMenuVisible(true)
      check(!feature.showingMenu && !feature.visible, "关闭开关后没有采样")
      key(36)
      let menu = work.menuSections.first!
      wait { !menu.build().isEmpty }
      check(feature.showingMenu && menu.build()[0].title.hasPrefix("CPU "), "只开启指标摘要")
      let dynamic = (menu.build().first as? MenuAction)?.dynamicTitle
      Language.english = true
      check(dynamic?().contains("Memory ") == true, "已打开的菜单跟随英文设置")
      Language.english = false
      check(dynamic?().contains("内存 ") == true, "已打开的菜单切回中文")
      key(36)
      check(!feature.showingMenu && menu.build().isEmpty, "停用后立即清空摘要")
      feature.setMenuVisible(false)
      key(36)
      key(53)
      check(!panel.isSettings && !feature.showingMenu, "返回面板不绕过图标开关")
      data.battery = nil
      data.thermal = "serious"
      data.lowPowerMode = true
      data.localIp = ""
      data.netDown = 0
      data.netUp = 0
      data.usedSwap = 0
      data.totalSwap = 0
      data.disksUsage.append(
        .init(
          name: String(repeating: "External ", count: 10), mountPoint: "/Volumes/Example",
          kind: "HDD", removable: true, used: 0, total: 0))
      data.disksUsage.append(
        .init(
          name: "USB", mountPoint: "/Volumes/USB", kind: "Unknown", removable: true, used: 20,
          total: 100))
      feature.sample = (info, data)
      feature.displaySample()
      check(panel.frame.height == 570 && feature.fields.count == 2, "无电池、三块磁盘、热状态及无网络")
      settle(0.32)
      try snapshot("status-more")
      let count = min(
        5000, max(20, Int(ProcessInfo.processInfo.environment["VOIDNIX_STATUS_ROUNDS"] ?? "") ?? 60)
      )
      var latencies = [Double]()
      for i in 0..<count {
        autoreleasepool {
          data.netDown = Double((i * 473) % 30000)
          data.netUp = Double((i * 714) % 5000)
          data.cpuUsage = Float(i % 101)
          data.cpuCoresUsage = (0..<10).map { Float((i + $0 * 8) % 101) }
          feature.sample = (info, data)
          let start = now()
          feature.displaySample()
          view.layoutSubtreeIfNeeded()
          view.displayIfNeeded()
          CATransaction.flush()
          latencies.append(now() - start)
        }
        if i == 0 || i == 19 || i == count - 1 {
          print(String(format: "第 %d 次更新 %.2f MiB", i + 1, memory()))
        }
      }
      report("更新四类图表", latencies)
      settle(0.45)
      print(String(format: "图表动效完成 %.2f MiB", memory()))
      key(53)
      wait { panel.ready }
      check(feature.rendered == 0, "返回时面板和历史释放")
      feature.sample = nil
      let rounds = max(
        1, min(100, Int(ProcessInfo.processInfo.environment["VOIDNIX_STATUS_LIVE"] ?? "") ?? 1))
      var timings = [Double]()
      for i in 1...rounds {
        autoreleasepool {
          let t = now()
          key(36)
          wait { feature.rendered > 0 }
          timings.append(now() - t)
          if i == 1 {
            check(feature.sampling, "真实采集器开始")
            wait { feature.rendered >= 2 }
            panel.settings(true)
            check(!feature.sampling, "设置子屏停止轮询")
            panel.settings(false)
            wait { feature.rendered >= 3 }
            panel.activePage?.deactivate()
            check(!feature.sampling, "失焦后停止轮询")
            panel.reload()
            wait { feature.rendered >= 4 }
          }
          key(53)
          wait { panel.ready }
          precondition(!feature.sampling)
        }
        if i == 1 || i == rounds || i.isMultiple(of: 10) {
          settle(0.05)
          print(String(format: "真实采样第 %d 轮返回 %.2f MiB", i, memory()))
        }
      }
      report("进入到首个有效采样", timings)
      print("系统状态通过", passed, "项")
    }
  }
#endif
