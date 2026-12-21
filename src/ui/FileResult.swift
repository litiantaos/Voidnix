import AppKit
import Bindings

/// 文件行保留最后一级目录。长路径只截断前缀，完整地址仍用于打开和复制。
extension Result {
  var parent: (head: String, tail: String)? {
    guard group == .file else { return nil }
    var path = detail
    if path.hasPrefix("/Users/") {
      path = "~" + String(path.dropFirst(7).drop(while: { $0 != "/" }))
    }
    guard let slash = path.lastIndex(of: "/"), slash != path.startIndex else { return (path, "") }
    return (String(path[...slash]), String(path[path.index(after: slash)...]))
  }

  @MainActor var glyph: (String, NSColor) {
    guard group == .file, case .choose(let hit) = action else {
      return (icon, group == .tool ? Style.accent : Style.muted)
    }
    let path = hit.identity.lowercased()
    if hit.kind == .folder {
      let name = title.lowercased()
      if name.hasSuffix(".app") || path.contains(".app/") {
        return ("apps-2-fill", NSColor(43, 127, 255))
      }
      if name.hasPrefix(".git") || path.contains("/.git/") {
        return ("git-branch-fill", NSColor(255, 105, 0))
      }
      if name.hasSuffix(".xcodeproj") || name.hasSuffix(".xcworkspace") {
        return ("code-s-slash-fill", NSColor(255, 105, 0))
      }
      return ("folder-fill", NSColor(113, 113, 123))
    }
    switch path.split(separator: ".", omittingEmptySubsequences: false).last {
    case "png", "jpg", "jpeg", "gif", "svg", "webp", "ico", "bmp", "heic", "tiff":
      return ("image-fill", NSColor(194, 122, 255))
    case "js", "ts", "jsx", "tsx", "vue", "json", "rs", "py", "html", "css", "scss", "less", "cpp",
      "c", "h", "go", "java", "kt", "swift", "rb", "php", "sql", "yaml", "yml", "toml", "xml",
      "dart":
      return ("code-fill", NSColor(240, 177, 0))
    case "txt", "md", "mdx", "csv", "log": return ("file-text-fill", Style.muted)
    case "pdf": return ("file-pdf-fill", Style.danger)
    case "doc", "docx", "pages": return ("file-word-fill", NSColor(43, 127, 255))
    case "xls", "xlsx", "numbers": return ("file-excel-fill", Style.success)
    case "ppt", "pptx", "key": return ("file-ppt-fill", NSColor(255, 105, 0))
    case "zip", "rar", "7z", "tar", "gz", "bz2", "xz": return ("file-zip-fill", Style.danger)
    case "mp3", "wav", "flac", "m4a", "aac", "ogg": return ("music-fill", NSColor(251, 100, 182))
    case "mp4", "mkv", "avi", "mov", "webm": return ("video-fill", NSColor(124, 134, 255))
    case "sh", "bash", "zsh", "fish": return ("terminal-box-fill", Style.success)
    case "dmg", "pkg", "exe", "msi", "apk": return ("box-3-fill", NSColor(255, 137, 4))
    case "psd", "ai", "sketch", "fig", "xd": return ("brush-fill", NSColor(246, 51, 154))
    case "ttf", "otf", "woff", "woff2": return ("font-size-2", NSColor(0, 187, 167))
    default: return ("file-fill", Style.muted)
    }
  }
}
