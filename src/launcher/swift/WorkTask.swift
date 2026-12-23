import Bindings
import Foundation

extension WorkTaskProtocol {
  /// 每个任务只有一个读取者。取消等待不取消后台工作，由持有任务的服务负责取消和回收。
  @MainActor package func wait(_ progress: @MainActor (WorkProgress) -> Void = { _ in }) async
    -> WorkProgress
  {
    while !Task.isCancelled, let event = await next(), !Task.isCancelled {
      if event.state != .running { return event }
      progress(event)
    }
    let cancelled = Task.isCancelled
    return WorkProgress(
      state: cancelled ? .cancelled : .failed, fraction: nil,
      detail: cancelled ? "" : localized("任务意外中断", "Task ended unexpectedly"),
      outputs: [], processed: 0, skipped: 0)
  }
}

extension WorkProgress {
  /// 只有生成文件的任务要求成功时同时交回路径。
  package var outputURL: URL {
    get throws {
      if state == .cancelled { throw CancellationError() }
      if state == .failed { throw ServiceError.Failed(reason: detail) }
      guard state == .completed, let path = outputs.first, !path.isEmpty else {
        throw CocoaError(.fileReadCorruptFile)
      }
      return URL(fileURLWithPath: path)
    }
  }
}
