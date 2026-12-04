/**
 * 窗口切换器纯逻辑（无 Vue / Tauri 依赖，便于单测）。
 *
 * 数据由 Rust 枚举后注入（分组、顺序与初始选中权威在 Rust：前台 app 组在前、组内聚焦
 * 窗口在前；当前窗口不在列表内时初始选中首项）。这里只做「平铺下标 → 卡片内坐标」的
 * 映射与应用级 / 卡片内窗口的键盘导航。
 */

export interface SwitcherWindow {
  /** CGWindowID，聚焦命令回传 */
  id: number
  title: string
  minimized: boolean
  fullscreen: boolean
  focused: boolean
  /** Rust 侧缓存的缩略图 data URL（被收起 / 最小化窗口不可实时采集时的回退） */
  thumb?: string | null
}

export interface SwitcherGroup {
  pid: number
  app: string
  /** app 图标 data URL（64×64 PNG） */
  icon?: string
  windows: SwitcherWindow[]
}

export interface SwitcherData {
  groups: SwitcherGroup[]
  /** 是否已有屏幕录制权限（无则无实时缩略图） */
  thumbnails: boolean
  /** 初始选中的平铺下标（Rust 判定：当前窗口在列表内才选次项） */
  initialIndex: number
}

/** 选中项 = 应用卡片下标 + 卡片内窗口下标 */
export interface Selection {
  gi: number
  wi: number
}

/** 分组顺序平铺 */
export function flatten(groups: SwitcherGroup[]): SwitcherWindow[] {
  return groups.flatMap((g) => g.windows)
}

export function selectionAt(groups: SwitcherGroup[], index: number): Selection {
  const total = flatten(groups).length
  if (total === 0) return { gi: 0, wi: 0 }
  const target = Math.min(Math.max(index, 0), total - 1)
  let offset = 0
  for (let gi = 0; gi < groups.length; gi++) {
    const n = groups[gi].windows.length
    if (target < offset + n) return { gi, wi: target - offset }
    offset += n
  }
  return { gi: 0, wi: 0 }
}

/** 环形步进（len 为 0 时恒 0） */
export function step(index: number, len: number, delta: number): number {
  if (len <= 0) return 0
  return (index + delta + len) % len
}

/** 切换到上 / 下一个应用卡片（环形），卡片内回到首窗口 */
export function moveGroup(groups: SwitcherGroup[], sel: Selection, delta: number): Selection {
  return { gi: step(sel.gi, groups.length, delta), wi: 0 }
}

/**
 * 卡片内切换到上 / 下一个窗口（环形）。单窗口卡片返回 null——调用方回退到切换应用，
 * 方向键在单窗口卡片上不会「没反应」。
 */
export function cycleWindow(
  groups: SwitcherGroup[],
  sel: Selection,
  delta: number,
): Selection | null {
  const len = groups[sel.gi]?.windows.length ?? 0
  if (len <= 1) return null
  return { gi: sel.gi, wi: step(sel.wi, len, delta) }
}
