//! 筛选、排序和布局与现有入口共用同一份实现。跨线程只传窗口 ID、屏幕几何和缩小后的图像。
mod geometry;
mod layout;
mod windows;

use crate::platform::{ax, focus, skylight};
use crate::runtime::{blocking, lock_or_recover, ServiceResult};
use core_graphics::access::ScreenCaptureAccess;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::RawWindow;

#[derive(uniffi::Record)]
pub struct WindowList {
    pub rows: Vec<RawWindow>,
    pub initial_index: u32,
}

#[derive(Default)]
struct History {
    stamps: HashMap<u32, Instant>,
    seen: HashSet<u32>,
}
impl History {
    fn stamp(&mut self, wid: u32, at: Instant) {
        self.stamps
            .entry(wid)
            .and_modify(|v| *v = (*v).max(at))
            .or_insert(at);
    }
    fn ordered(
        &mut self,
        rows: Vec<RawWindow>,
        front: Option<i32>,
        launcher: bool,
        at: Instant,
    ) -> WindowList {
        let ids: HashSet<_> = rows.iter().map(|w| w.wid).collect();
        self.stamps.retain(|k, _| ids.contains(k));
        if let Some(row) = rows.iter().find(|w| w.focused) {
            self.stamp(row.wid, at);
        }
        let listed = front.is_some_and(|pid| rows.iter().any(|w| w.pid == pid));
        WindowList {
            initial_index: windows::initial_flat_index(rows.len(), launcher, listed) as u32,
            rows: windows::order_windows(rows, &self.stamps, front),
        }
    }
}

#[derive(Default, uniffi::Object)]
pub struct WindowLedger {
    state: Arc<Mutex<History>>,
}

#[uniffi::export]
impl WindowLedger {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    pub async fn list(&self, front: Option<i32>, launcher: bool) -> ServiceResult<WindowList> {
        let state = self.state.clone();
        let at = Instant::now();
        blocking(move || {
            let rows = objc2::rc::autoreleasepool(|_| windows::enumerate(front));
            Ok(lock_or_recover(&state).ordered(rows, front, launcher, at))
        })
        .await
    }

    /// 激活事件可能比面板枚举晚返回，用事件时刻保证顺序。
    pub async fn activated(&self, pid: i32) -> ServiceResult<()> {
        if pid <= 0 || pid == std::process::id() as i32 {
            return Ok(());
        }
        let state = self.state.clone();
        let at = Instant::now();
        blocking(move || {
            if let Some(wid) = ax::focused_window_id(pid) {
                lock_or_recover(&state).stamp(wid, at);
            }
            Ok(())
        })
        .await
    }

    pub async fn focus(&self, pid: i32, wid: u32) -> ServiceResult<()> {
        if pid <= 0 || wid == 0 {
            return Err(String::from("无效窗口").into());
        }
        lock_or_recover(&self.state).stamp(wid, Instant::now());
        blocking(move || {
            objc2::rc::autoreleasepool(|_| focus::focus_window(pid, wid));
            Ok(())
        })
        .await
    }

    pub async fn close(&self, pid: i32, wid: u32) -> ServiceResult<()> {
        if pid <= 0 || wid == 0 {
            return Err(String::from("无效窗口").into());
        }
        blocking(move || ax::close_window(pid, wid)).await?;
        lock_or_recover(&self.state).stamps.remove(&wid);
        Ok(())
    }

    /// 当前面板可见时仅刷新仍在屏幕上的窗口。后台一次只处理新出现和前台应用的窗口。
    pub async fn targets(
        &self,
        front: Option<i32>,
        cached: Vec<u32>,
        background: bool,
    ) -> ServiceResult<Vec<u32>> {
        let state = self.state.clone();
        blocking(move || {
            if !skylight::can_capture() || !ScreenCaptureAccess.preflight() {
                return Ok(Vec::new());
            }
            let on_screen: Vec<_> = objc2::rc::autoreleasepool(|_| {
                let mut admission = HashMap::new();
                windows::cg_windows()
                    .into_iter()
                    .filter(|w| {
                        w.on_screen
                            && (!background
                                || *admission
                                    .entry(w.pid)
                                    .or_insert_with(|| windows::app_admission(w.pid).0))
                    })
                    .collect()
            });
            let ids = on_screen.iter().map(|w| w.wid);
            if !background {
                return Ok(ids.collect());
            }
            let cached = cached.into_iter().collect();
            let mut history = lock_or_recover(&state);
            let pending = windows::background_targets(&on_screen, front, &cached, &history.seen);
            history.seen = ids.collect();
            Ok(pending)
        })
        .await
    }

    pub async fn thumbnail(&self, wid: u32) -> ServiceResult<Option<Vec<u8>>> {
        blocking(move || {
            if wid == 0 || !ScreenCaptureAccess.preflight() {
                return Ok(None);
            }
            Ok(windows::thumbnail(wid))
        })
        .await
    }
}

/// 主线程只抓取屏幕几何。不要在主线程等待第三方窗口回应 AX 请求。
#[derive(uniffi::Object)]
pub struct WindowLayout {
    screens: Vec<geometry::ScreenInfo>,
}
#[uniffi::export]
impl WindowLayout {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            screens: layout::do_get_screens(),
        })
    }

    pub async fn apply(
        &self,
        pid: i32,
        zone: String,
        width: u32,
        height: u32,
    ) -> ServiceResult<()> {
        if pid <= 0 || pid == std::process::id() as i32 {
            return Err(String::from("没有可调整的前台窗口").into());
        }
        let screens = self.screens.clone();
        blocking(move || {
            layout::apply_layout(&zone, width as f64, height as f64, Some(pid), &screens)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(wid: u32, pid: i32, focused: bool) -> RawWindow {
        RawWindow {
            wid,
            pid,
            focused,
            title: String::new(),
        }
    }
    #[test]
    fn mru_survives_out_of_order_notifications_but_not_closed_ids() {
        let mut h = History::default();
        let t = Instant::now();
        let later = t + std::time::Duration::from_secs(1);
        h.stamp(2, later);
        h.stamp(2, t);
        h.stamp(99, t);
        h.stamp(4, t);
        let list = h.ordered(
            vec![row(4, 44, false), row(2, 22, false), row(3, 33, true)],
            Some(33),
            false,
            t,
        );
        assert_eq!(list.initial_index, 1);
        assert_eq!(
            list.rows.iter().map(|r| r.wid).collect::<Vec<_>>(),
            [3, 2, 4]
        );
        assert_eq!(h.stamps.get(&2), Some(&later));
        assert!(!h.stamps.contains_key(&99));
        assert_eq!(h.ordered(list.rows, Some(33), true, t).initial_index, 0);
    }
}
