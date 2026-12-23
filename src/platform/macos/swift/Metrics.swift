#if VERIFY
  import Foundation

  package func mebibytes(_ bytes: some BinaryInteger) -> Double {
    Double(bytes) / 1_048_576
  }

  package func peakMemory() -> Double {
    mebibytes(vmUsage().ledger_phys_footprint_peak)
  }
  package func vmUsage() -> task_vm_info_data_t {
    var info = task_vm_info_data_t()
    let status = withUnsafeMutableBytes(of: &info) { bytes in
      var count = mach_msg_type_number_t(bytes.count / MemoryLayout<integer_t>.size)
      return task_info(
        mach_task_self_, task_flavor_t(TASK_VM_INFO),
        bytes.bindMemory(to: integer_t.self).baseAddress!, &count)
    }
    precondition(status == KERN_SUCCESS)
    return info
  }

  package func processUsage(_ pid: pid_t) -> rusage_info_v0? {
    var info = rusage_info_v0()
    let code = withUnsafeMutablePointer(to: &info) {
      proc_pid_rusage(
        pid, RUSAGE_INFO_V0,
        UnsafeMutableRawPointer($0).assumingMemoryBound(to: rusage_info_t?.self))
    }
    return code == 0 ? info : nil
  }

  /// 宿主在等待子进程结束后记录结果。更新器需要等宿主退出，由它自己记录。
  package struct WorkerRun {
    private let start = ProcessInfo.processInfo.systemUptime
    package init() {}

    package func report(_ process: Process) {
      let reason = process.terminationReason == .exit ? "exit" : "signal"
      let name = process.executableURL?.lastPathComponent ?? "worker"
      print(
        summary(
          name, pid: process.processIdentifier, status: process.terminationStatus, reason: reason))
    }

    func summary(_ name: String, pid: pid_t, status: Int32, reason: String = "exit") -> String {
      let end = ProcessInfo.processInfo.systemUptime
      return String(
        format: "%@ pid=%d start=%.6f end=%.6f elapsed=%.2fms %@=%d",
        name, pid, start, end, (end - start) * 1000, reason, status)
    }
  }

  /// 同一轮的两次读取都成功才计入统计。不能把两个进程各自的历史峰值相加。
  package func measureFootprint(_ task: Process, name: String) async {
    let pid = task.processIdentifier
    var parent: UInt64 = 0
    var child: UInt64 = 0
    var samples = 0
    while task.isRunning && !Task.isCancelled {
      if let a = processUsage(getpid())?.ri_phys_footprint,
        let b = processUsage(pid)?.ri_phys_footprint
      {
        if a + b > parent + child {
          parent = a
          child = b
        }
        samples += 1
      }
      try? await Task.sleep(for: .milliseconds(5))
    }
    guard samples > 0 else {
      print("\(name) pid=\(pid) 未取得同刻样本")
      return
    }
    print(
      String(
        format: "%@同刻峰值 %.2f MiB，宿主 %.2f MiB，独立进程 %.2f MiB，共 %d 次，pid=%d",
        name, mebibytes(parent + child), mebibytes(parent), mebibytes(child), samples, pid))
  }
#endif
