//! 剪辑窗口跨组件共享的数据类型（clip window / 面板 / 绘制模块）。

export interface ClipMeta {
  path: string
  durationUs: number
  width: number
  height: number
  displayWidth: number
  displayHeight: number
  fpsNum: number
  fpsDen: number
  videoCodec: string
  codecTag: string
  pixFmt: string
  rotation: number
  hasAudio: boolean
  audioCodec: string
  sampleRate: number
  channels: number
  sizeBytes: number
  container: string
  previewable: boolean
}

export interface MediaItem {
  path: string
  url: string
}

export interface MediaOpen {
  origin: string
  items: MediaItem[]
}

export interface ClipTimeline {
  spritePath: string
  frameWidth: number
  frameHeight: number
  count: number
  intervalUs: number
}

export interface LoadedClip {
  meta: ClipMeta
  url: string
  sprite: HTMLImageElement | null
  timeline: ClipTimeline | null
}

export interface ExportResult {
  outputPath: string
  sizeBytes: number
  durationUs: number
}
