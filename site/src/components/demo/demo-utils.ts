// 播放器与逐帧导出共用。保持无 DOM 依赖，供 Node 直接导入。
export const FPS = 30
export const WIDTH = 1280
export const HEIGHT = 720
export const CLIPBOARD_EXAMPLE = `const FPS = ${FPS}`

const KEY_START = 6
export const KEY_DURATION = 20
export const APP = 24
export const APP_END = 52

// dur 是总帧数，dis 是开始退场的段内帧号。
let offset = 0
export const SEGMENTS = ([
  { id: 'search', dur: 160, dis: 132, key: 'Space' },
  { id: 'clipboard', dur: 190, dis: 116, key: 'C' },
  { id: 'agent', dur: 200, dis: 168, key: 'A' },
  { id: 'shot', dur: 350, dis: 312, key: 'S' },
  { id: 'snap', dur: 160, dis: 132, key: null },
  { id: 'finder', dur: 160, dis: 132, key: 'F', keyStart: 18 },
] as const).map((segment) => {
  const timed = { keyStart: KEY_START, ...segment, offset }
  offset += segment.dur
  return timed
})
export const TOTAL_FRAMES = offset
export type SegId = (typeof SEGMENTS)[number]['id']

// ── 数学工具 ──
export const clamp = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v))
export const lerp = (a: number, b: number, t: number): number => a + (b - a) * t
export const easeOut = (t: number): number => 1 - Math.pow(1 - t, 3)
export const easeInOut = (t: number): number =>
  t < 0.5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2

export function spring(
  f: number,
  start: number,
  stiffness = 120,
  damping = 18,
  mass = 0.6,
): number {
  const t = Math.max(0, (f - start) / FPS)
  if (t <= 0) return 0
  const w0 = Math.sqrt(stiffness / mass)
  const z = damping / (2 * Math.sqrt(stiffness * mass))
  const wd = w0 * Math.sqrt(Math.max(0, 1 - z * z))
  return 1 - Math.exp(-z * w0 * t) * Math.cos(wd * t)
}

export function typeSlice(f: number, start: number, end: number, text: string): string {
  const p = clamp((f - start) / (end - start), 0, 1)
  return text.substring(0, Math.ceil(p * text.length))
}

// 全局帧 → (段序号, 段内帧)，capture / all 模式共用
export function globalToSeg(globalFrame: number): { segIdx: number; lf: number } {
  const frame = ((globalFrame % TOTAL_FRAMES) + TOTAL_FRAMES) % TOTAL_FRAMES
  const segIdx = SEGMENTS.findIndex((seg) => frame < seg.offset + seg.dur)
  return { segIdx, lf: frame - SEGMENTS[segIdx].offset }
}
