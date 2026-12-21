#if VERIFY
  extension Feature {
    package var hasYoudao: Bool { config.value.youdao }
    package var modelsCount: Int { selected.count }
    package var busy: Bool { running }
    package var reading: Int? { speaking }
    package var results: [String] { answers.map(\.text) }
    package var failures: Int { answers.filter(\.failed).count }
  }
#endif
