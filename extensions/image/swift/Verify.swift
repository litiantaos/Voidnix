#if VERIFY
  import AppKit
  import Launcher
  extension Feature {
    package var token: String { options.value.briaToken }
    package var urls: [URL] { images }
    package var focused: URL? { current }
    package var stitched: URL? { combined }
    package var generated: [URL: URL] { results }
    package var folder: URL { cache }
    package var idle: Bool { !busy && probe == nil }
    package var ready: Bool { page?.header.preview.ready == true }
    package var selectedRow: String? { page?.list.selection }
    package var done: Bool { phase == .done }
    package var stitching: Bool { stitch }
    package var stage: String { detail }
    package var hasTransition: Bool { page?.header.preview.animating == true }
    package func choose(_ file: URL) { select(file) }
    package func insert(_ files: [URL]) { append(files) }
    package func options(vertical: Bool, edge: UInt32, gap: Int32) {
      guard !busy else { return }
      self.vertical = vertical
      self.edge = edge
      self.gap = gap
      page?.refresh()
    }
    package func configure(cloud: Bool, token: String = "", maxEdge: UInt32 = 2048) {
      let changed = (engine == "bria") != cloud || options.value.briaMaxEdge != maxEdge
      options.value.removeBgEngine = cloud ? "bria" : "vision"
      options.value.briaToken = token
      options.value.briaMaxEdge = maxEdge
      if changed { engineChanged() } else { page?.refresh() }
    }
  }
#endif
