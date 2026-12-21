#if VERIFY
  import AppKit
  import Launcher
  import Bindings

  extension Feature {
    package var urls: [URL] { inputs }
    package var selectedItem: String? { page?.list.selection }
    package var compressing: Bool { packing }
    package var idle: Bool { phase == .idle && runner == nil && inspection == nil }
    package var done: Bool { phase == .done }
    package var ready: Bool { canRun }
    package var selectedEntry: String? { page?.tree?.selected }
    package var entries: [String] { page?.tree?.names ?? [] }
    package var preview: String? { page?.tree?.kind }
    package var encrypted: Bool { !password.isEmpty || contents?.encrypted == true }
    package var prompting: Bool { waiting }
    package var outputName: String { name }
    package var preset: UInt8 { level }
    package func row(_ id: String) { page?.list.reveal(id) }
    package func config(
      seven: Bool = false, level: UInt8 = 1, name: String? = nil, folder: URL? = nil
    ) {
      guard !busy else { return }
      self.level = level
      if let name {
        self.name = name
        manual = true
      }
      if let folder { destination = folder.path }
      setFormat(seven ? .sevenZ : .zip)
    }
    package func add(_ urls: [URL]) { append(urls) }
  }
#endif
