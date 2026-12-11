//! 滚动截屏会话状态与全局 static。

use std::sync::atomic::{AtomicBool, AtomicU64};

pub struct ScrollSession {
    pub sel_x: f64,
    pub sel_y: f64,
    pub sel_w: f64,
    pub sel_h: f64,
    pub pw: usize,
    pub ph_per_frame: usize,
    pub buf: Vec<u8>,
    pub total_rows: usize,
    pub prev_frame: Vec<u8>,
    pub overlay_window_id: u32,
    pub ns_window_addr: usize,
    pub ignoring_mouse: bool,
    pub emit_seq: u64,
    /// 底部固定带 B（屏幕像素）。检测锁定前为 0。
    pub bottom_fixed: usize,
    /// B 是否已锁定（锁定后 footer 高度不再变；变更高度不在当前范围）。
    pub bottom_locked: bool,
    /// 上一次检测到的 B 候选；连续两次相差 ≤2px 才锁定。
    pub band_candidate: Option<usize>,
    /// 已执行的 footer 检测次数。
    pub band_checks: u32,
    /// 上一次检测时的累计位移 S；防止同一位置每帧重复检测。
    pub band_last_check_delta: i64,
    /// 从首帧起的累计位移 S（向下为正，向上为负）。
    pub pending_delta: i64,
    pub toolbar_rect: Option<(f64, f64, f64, f64)>,
    pub static_streak: u32,
}

impl ScrollSession {
    pub fn row_bytes(&self) -> usize {
        self.pw * 4
    }
}

pub static SESSION: std::sync::Mutex<Option<ScrollSession>> = std::sync::Mutex::new(None);
pub static IS_RUNNING: AtomicBool = AtomicBool::new(false);
pub static LAST_EMIT_NS: AtomicU64 = AtomicU64::new(0);
pub static PENDING_TOOLBAR: std::sync::Mutex<Option<(f64, f64, f64, f64)>> =
    std::sync::Mutex::new(None);
