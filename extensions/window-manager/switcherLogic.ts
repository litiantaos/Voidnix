/**
 * 窗口切换器纯逻辑（无 Vue / Tauri 依赖，便于单测）。
 *
 * 数据由 Rust 枚举后注入：MRU 平铺序（聚焦窗口置顶、其余按 z 序 ≈ 最近使用）与初始
 * 选中权威在 Rust——首项是当前窗口（在列表内时）、次项即上一窗口（Cmd+Tab 语义）。
 * 这里只做选中下标的环形步进与钳位，不重排。
 */

export interface SwitcherWindow {
  /** CGWindowID，聚焦命令回传 */
  id: number
  /** 所属 app：聚焦命令回传 + 在 `SwitcherData.apps` 取名称 / 图标 */
  pid: number
  title: string
  /** Rust 侧缓存的缩略图 data URL（被收起 / 最小化窗口不可实时采集时的回退） */
  thumb?: string | null
}

export interface SwitcherApp {
  pid: number
  app: string
  /** app 图标 data URL（64×64 PNG） */
  icon?: string | null
}

export interface SwitcherData {
  /** MRU 平铺：首项当前窗口（在列表内时）、次项上一窗口 */
  windows: SwitcherWindow[]
  /** 去重 app 身份表（图标每 app 下发一次） */
  apps: SwitcherApp[]
  /** 是否已有屏幕录制权限（无则无实时缩略图） */
  thumbnails: boolean
  /** 初始选中的平铺下标（Rust 判定：当前窗口在列表内才选次项） */
  initialIndex: number
}

/** 环形步进（len 为 0 时恒 0） */
export function step(index: number, len: number, delta: number): number {
  if (len <= 0) return 0
  return (index + delta + len) % len
}

/** 下标钳到 `[0, len-1]`（len 为 0 时恒 0）：初始选中由 Rust 下发，列表可能已变化 */
export function clampIndex(index: number, len: number): number {
  if (len <= 0) return 0
  return Math.min(Math.max(index, 0), len - 1)
}

/** 卡片在网格里的布局位置（`offsetTop` / `offsetLeft`，同一包含块；DOM 序 = 数据序） */
export interface TilePos {
  top: number
  left: number
}

/**
 * `↑↓` 的目标下标：按实际换行取上 / 下一行（首尾行环形）中水平最近的卡片——末行不满时
 * 对齐最近列；只有一行时退化为环形步进 ±1，方向键在单行面板上不「没反应」
 */
export function rowTarget(pos: TilePos[], index: number, delta: 1 | -1): number {
  const cur = pos[index]
  if (!cur) return clampIndex(index, pos.length)
  const rows = [...new Set(pos.map((p) => p.top))].sort((a, b) => a - b)
  if (rows.length <= 1) return step(index, pos.length, delta)
  const targetTop = rows[(rows.indexOf(cur.top) + delta + rows.length) % rows.length]
  return pos
    .map((p, i) => ({ p, i }))
    .filter(({ p }) => p.top === targetTop)
    .sort((a, b) => Math.abs(a.p.left - cur.left) - Math.abs(b.p.left - cur.left))[0].i
}
