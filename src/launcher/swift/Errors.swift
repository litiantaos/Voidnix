import Bindings
import Foundation

// UniFFI 默认的 LocalizedError 会向用户展示枚举类型和关联值。
// 在展示层统一取服务给出的说明，扩展只处理需要区别对待的失败。
extension ServiceError: LocalizedError {
  public var errorDescription: String? {
    switch self {
    case .Failed(let reason): reason
    }
  }
}

extension StorageError: LocalizedError {
  public var errorDescription: String? {
    switch self {
    case .Failure(let reason): reason
    case .Stale: "记录已失效"
    }
  }
}
