#if VERIFY
  import Foundation

  package func peakMemory() -> Double {
    Double(vmUsage().ledger_phys_footprint_peak) / 1_048_576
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

  /// 只在验证包内按同一时刻采样，避免把不同阶段的历史峰值相加。
  package func measureFootprint(_ task: Process, name: String) async {
    var peak: UInt64 = 0
    var parent: UInt64 = 0
    var child: UInt64 = 0
    var samples = 0
    func footprint(_ pid: pid_t) -> UInt64 {
      var info = rusage_info_v0()
      let code = withUnsafeMutablePointer(to: &info) {
        proc_pid_rusage(
          pid, RUSAGE_INFO_V0,
          UnsafeMutableRawPointer($0).assumingMemoryBound(to: rusage_info_t?.self))
      }
      return code == 0 ? info.ri_phys_footprint : 0
    }
    while task.isRunning && !Task.isCancelled {
      let a = footprint(getpid())
      let b = footprint(task.processIdentifier)
      if a + b > peak {
        peak = a + b
        parent = a
        child = b
      }
      samples += 1
      try? await Task.sleep(for: .milliseconds(5))
    }
    print(
      String(
        format: "\(name)同刻峰值 %.2f MiB，宿主 %.2f MiB，独立进程 %.2f MiB，共 %d 次", Double(peak) / 1_048_576,
        Double(parent) / 1_048_576, Double(child) / 1_048_576, samples))
  }

#endif
