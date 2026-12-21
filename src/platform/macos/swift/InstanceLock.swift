import Foundation

/// 锁的生存期与打开的描述符一致。保留文件名，防止新进程锁住另一个 inode。
package final class InstanceLock {
  private let file: FileHandle

  package init?(_ directory: URL) throws {
    let path = try directory.privateDirectory().appendingPathComponent(".instance.lock")
    var info = stat()
    let descriptor = open(path.path, O_CREAT | O_RDWR | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK, 0o600)
    guard descriptor >= 0 else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
    let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    guard fstat(descriptor, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
      info.st_uid == geteuid(), info.st_nlink == 1
    else {
      throw POSIXError(.EPERM)
    }
    if flock(descriptor, LOCK_EX | LOCK_NB) != 0 {
      if errno == EWOULDBLOCK { return nil }
      throw POSIXError(.init(rawValue: errno) ?? .EIO)
    }
    file = handle
  }
}
