//! 帧拼接：行签名对齐、底部固定带检测、追加式拼接、预览 emit、capture_loop。
//!
//! 长图布局始终是 `[header+body][footer]`：首帧整帧写入；之后只在
//! `body_end = total - B` 处追加当前帧 footer 上方的 k 行新内容，再把
//! footer 重画到新的底部。header 只在首帧出现一次，不需要检测；只有底部
//! 固定带 B 需要识别，用于避免把 footer 当成新内容反复追加。

use crate::runtime::lock_or_recover;
use std::sync::atomic::Ordering;
use tauri::Emitter;

use super::encode::{capture_below_overlay, encode_jpeg};
use super::state::{ScrollSession, IS_RUNNING, LAST_EMIT_NS, SESSION};

/// 单帧位移小于该值不参与 footer 检测。
const MIN_CHECK_DELTA: i64 = 4;
/// 底部固定带最小高度（物理像素）；小于该值视为没有固定 footer。
const MIN_BOTTOM: usize = 8;
/// footer 检测中允许的静态行 gap（闪烁光标/小动画）。
const MAX_RUN_GAP: usize = 1;
/// footer 检测窗口上限；超过后仍无结论则回退 B=0（不裁任何底部内容）。
const MAX_BAND_CHECKS: u32 = 6;
/// 同位置行差异超过该值视为正文行（用于位移 mask）。
const CONTENT_MAD: f32 = 2.0;
/// 同位置行差异低于该值视为固定行（用于 footer 检测）。
const STATIC_ROW_MAD: f32 = 1.0;
/// 单行变化像素比例低于该值视为固定行（兼容闪烁光标/小动画）。
const STATIC_CHANGED_FRACTION: f32 = 0.05;
/// 帧匹配置信度下限（与旧实现一致）。
const CONFIDENCE_THRESHOLD: f64 = 0.25;
/// 位移 mask 至少需要的正文行数。
const MIN_MASK_ROWS: usize = 4;

fn sample_step(width: usize) -> usize {
    (width / 384).max(1)
}

fn row_signatures(frame: &[u8], width: usize, height: usize) -> Vec<u64> {
    let row_bytes = width * 4;
    let mut sigs = Vec::with_capacity(height);
    for r in 0..height {
        let s = r * row_bytes;
        sigs.push(row_signature(&frame[s..s + row_bytes], width));
    }
    sigs
}

/// 多项式滚动哈希（base 31）：位置敏感，碰撞率远低于 RGB 求和。
fn row_signature(row: &[u8], width: usize) -> u64 {
    let mut h: u64 = 0;
    let mut i = 0;
    let end = width * 4;
    while i < end {
        h = h.wrapping_mul(31).wrapping_add(row[i] as u64);
        h = h.wrapping_mul(31).wrapping_add(row[i + 1] as u64);
        h = h.wrapping_mul(31).wrapping_add(row[i + 2] as u64);
        i += 4;
    }
    h
}

/// 两行 RGB 平均绝对差（0..255）。采样列，足够做帧间静态性判断。
fn row_diff_at(prev: &[u8], cur: &[u8], width: usize, prev_y: usize, cur_y: usize) -> f32 {
    let step = sample_step(width);
    let rb = width * 4;
    let ps = prev_y * rb;
    let cs = cur_y * rb;
    let mut sum: u64 = 0;
    let mut channels: u64 = 0;
    for x in (0..width).step_by(step) {
        let i = x * 4;
        sum += (prev[ps + i] as i32 - cur[cs + i] as i32).unsigned_abs() as u64;
        sum += (prev[ps + i + 1] as i32 - cur[cs + i + 1] as i32).unsigned_abs() as u64;
        sum += (prev[ps + i + 2] as i32 - cur[cs + i + 2] as i32).unsigned_abs() as u64;
        channels += 3;
    }
    if channels == 0 {
        0.0
    } else {
        sum as f32 / channels as f32
    }
}

fn row_mad(prev: &[u8], cur: &[u8], width: usize, height: usize) -> Vec<f32> {
    (0..height)
        .map(|y| row_diff_at(prev, cur, width, y, y))
        .collect()
}

/// 「同位置行差异 > CONTENT_MAD」的正文行 mask：固定 header/footer（同位置跨帧
/// 不变）不参与位移匹配，避免大 footer 单独让 k=0 拿到高匹配率。变化行不足
/// MIN_MASK_ROWS 时返回 None，回退全行匹配（近静止帧保持旧行为）。
fn content_mask(prev: &[u8], cur: &[u8], width: usize, height: usize) -> Option<Vec<bool>> {
    let mad = row_mad(prev, cur, width, height);
    let mut mask = vec![false; height];
    let mut changed = 0usize;
    for (i, v) in mad.iter().enumerate() {
        if *v > CONTENT_MAD {
            mask[i] = true;
            changed += 1;
        }
    }
    if changed >= MIN_MASK_ROWS {
        Some(mask)
    } else {
        None
    }
}

fn pixel_diff(a: &[u8], b: &[u8], width: usize, y: usize, x: usize) -> u32 {
    let i = (y * width + x) * 4;
    let dr = (a[i] as i32 - b[i] as i32).unsigned_abs();
    let dg = (a[i + 1] as i32 - b[i + 1] as i32).unsigned_abs();
    let db = (a[i + 2] as i32 - b[i + 2] as i32).unsigned_abs();
    dr + dg + db
}

/// 单行发生明显变化的采样像素比例。小面积动画（光标/小图标）不会让整行判成动态。
fn row_changed_fraction(prev: &[u8], cur: &[u8], width: usize, y: usize) -> f32 {
    let step = sample_step(width);
    let mut changed = 0usize;
    let mut total = 0usize;
    for x in (0..width).step_by(step) {
        total += 1;
        if pixel_diff(prev, cur, width, y, x) > 36 {
            changed += 1;
        }
    }
    if total == 0 {
        0.0
    } else {
        changed as f32 / total as f32
    }
}

fn gray(r: u8, g: u8, b: u8) -> i32 {
    (r as i32 * 77 + g as i32 * 150 + b as i32 * 29) >> 8
}

/// 一帧内 y 行与 y+1 行之间的全宽过渡（footer 顶部背景/边框）。
/// 返回 (变化列覆盖率, 平均灰度差)。
fn row_vertical_transition(frame: &[u8], width: usize, y: usize) -> (f32, f32) {
    let step = sample_step(width);
    let rb = width * 4;
    let a = y * rb;
    let b = (y + 1) * rb;
    let mut changed = 0usize;
    let mut total = 0usize;
    let mut sum = 0i32;
    for x in (0..width).step_by(step) {
        let i = x * 4;
        let d = (gray(frame[a + i], frame[a + i + 1], frame[a + i + 2])
            - gray(frame[b + i], frame[b + i + 1], frame[b + i + 2]))
        .abs();
        total += 1;
        sum += d;
        if d > 10 {
            changed += 1;
        }
    }
    if total == 0 {
        (0.0, 0.0)
    } else {
        (changed as f32 / total as f32, sum as f32 / total as f32)
    }
}

/// 静态后缀把半透明 footer 顶部漏掉时，用「跨帧仍在同一行、覆盖整宽的水平过渡」
/// 把 footer 顶部补回来。内容里的整宽表格线会随滚动移动，不会同时出现在两帧同一行。
fn refine_footer_top(
    prev: &[u8],
    cur: &[u8],
    width: usize,
    height: usize,
    static_b: usize,
) -> Option<usize> {
    const MARGIN: usize = 64;
    let static_top = height.saturating_sub(static_b);
    let min_y = static_top.saturating_sub(MARGIN);
    if static_top <= min_y + MIN_BOTTOM {
        return None;
    }
    let mut candidates = Vec::new();
    for y in min_y..=static_top {
        let (c0, m0) = row_vertical_transition(prev, width, y);
        let (c1, m1) = row_vertical_transition(cur, width, y);
        if c0 >= 0.75 && c1 >= 0.75 && m0 >= 6.0 && m1 >= 6.0 {
            candidates.push(y);
        }
    }
    // 周期纹理/表格网格会在窗口内留下大量整宽过渡，不能用来定位 footer；
    // 半透明 footer 只会在顶部边界（以及少量内部边框）留下少量候选。
    if candidates.is_empty() || candidates.len() > 4 {
        return None;
    }
    let y = *candidates.iter().max()?;
    let b = height - y;
    // 只补「至少 2px」的半透明带；1px 抗锯齿边界不值得动 B。
    if b >= static_b + 2 {
        Some(b)
    } else {
        None
    }
}
/// 检测底部固定带 B：从帧底向上找连续的「同位置跨帧不变」行。
/// footer 是屏幕固定的；正文会随滚动变化。静态的正文空白行也可能被算进去，
/// 只会让少量空白被当成 footer，不会造成正文丢失/重复。
fn detect_bottom_band(prev: &[u8], cur: &[u8], width: usize, height: usize) -> Option<usize> {
    if width == 0 || height < MIN_BOTTOM * 2 {
        return None;
    }
    let limit = height / 2;
    let mad = row_mad(prev, cur, width, height);
    let mut start = height;
    let mut gaps = 0usize;
    for y in (height - limit..height).rev() {
        let stationary = mad[y] <= STATIC_ROW_MAD
            || row_changed_fraction(prev, cur, width, y) <= STATIC_CHANGED_FRACTION;
        if stationary {
            start = y;
            gaps = 0;
        } else if gaps < MAX_RUN_GAP {
            gaps += 1;
        } else {
            break;
        }
    }
    let b = height.saturating_sub(start);
    if !(MIN_BOTTOM..=limit).contains(&b) {
        return None;
    }
    // 半透明 footer 的顶部几行可能像素变了但结构没变；用全宽过渡补回。
    Some(refine_footer_top(prev, cur, width, height, b).unwrap_or(b))
}

/// 在 mask 行上求帧间位移。mask 为空/行数过少时回退全行。
pub fn find_offset_from_sigs_masked(
    prev_sigs: &[u64],
    new_sigs: &[u64],
    height: usize,
    mask: Option<&[bool]>,
) -> (usize, ScrollDir, f64) {
    let mask =
        mask.filter(|m| m.len() == height && m.iter().filter(|&&v| v).count() >= MIN_MASK_ROWS);

    let mut fwd_best_k: usize = 0;
    let mut fwd_best_ratio: f64 = 0.0;
    for k in 0..height {
        let n = height - k;
        if n < height / 4 {
            break;
        }
        let mut matches: usize = 0;
        let mut denom: usize = 0;
        for i in 0..n {
            if let Some(m) = mask {
                if !m[i] {
                    continue;
                }
            }
            denom += 1;
            if prev_sigs[k + i] == new_sigs[i] {
                matches += 1;
            }
        }
        if denom == 0 {
            continue;
        }
        let ratio = matches as f64 / denom as f64;
        if ratio > fwd_best_ratio {
            fwd_best_ratio = ratio;
            fwd_best_k = k;
        }
    }

    let mut bwd_best_k: usize = 0;
    let mut bwd_best_ratio: f64 = 0.0;
    for k in 1..height {
        let n = height - k;
        if n < height / 4 {
            break;
        }
        let mut matches: usize = 0;
        let mut denom: usize = 0;
        for i in 0..n {
            if let Some(m) = mask {
                if !m[k + i] {
                    continue;
                }
            }
            denom += 1;
            if prev_sigs[i] == new_sigs[k + i] {
                matches += 1;
            }
        }
        if denom == 0 {
            continue;
        }
        let ratio = matches as f64 / denom as f64;
        if ratio > bwd_best_ratio {
            bwd_best_ratio = ratio;
            bwd_best_k = k;
        }
    }

    if bwd_best_ratio > fwd_best_ratio && bwd_best_k > 0 {
        (bwd_best_k, ScrollDir::Backward, bwd_best_ratio)
    } else {
        (fwd_best_k, ScrollDir::Forward, fwd_best_ratio)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDir {
    Forward,
    Backward,
}

/// 锁定时把累计 S 校准为「首帧 ↔ 当前帧」直接匹配的净位移。解锁窗口内的丢弃帧
/// 会更新 prev 但不累计位移（其位移无从判定），累计 S 因此低估，catch_up 接缝
/// 会出现缺口；首帧就在 buf 头部，直接匹配不受丢帧影响。匹配置信度不足时保留
/// 累计 S（两种估计来自同一匹配器，直接匹配只是少了逐帧累积误差）。
fn refine_pending_delta(session: &mut ScrollSession, current: &[u8]) {
    let h = session.ph_per_frame;
    let rb = session.row_bytes();
    let pw = session.pw;
    if h == 0 || session.buf.len() < h * rb || current.len() < h * rb {
        return;
    }
    let (mask, first_sigs) = {
        let first = &session.buf[..h * rb];
        (
            content_mask(first, current, pw, h),
            row_signatures(first, pw, h),
        )
    };
    let cur_sigs = row_signatures(current, pw, h);
    let (k, dir, ratio) = find_offset_from_sigs_masked(&first_sigs, &cur_sigs, h, mask.as_deref());
    if ratio >= CONFIDENCE_THRESHOLD {
        session.pending_delta = if dir == ScrollDir::Forward {
            k as i64
        } else {
            -(k as i64)
        };
    }
}

/// footer 锁定前：把首帧以来累计 S 行新内容一次追加到 footer 之前。
fn catch_up(session: &mut ScrollSession, frame: &[u8]) -> usize {
    let h = session.ph_per_frame;
    let rb = session.row_bytes();
    if h == 0 || frame.len() < h * rb || session.buf.len() < h * rb {
        return 0;
    }
    let b = session.bottom_fixed.min(h);
    let viewport = h.saturating_sub(b);
    let s = session.pending_delta.max(0) as usize;
    if s > viewport {
        // 新旧视口已无重叠：从当前帧重新开始，避免写入错位内容。
        session.buf.clear();
        session.buf.extend_from_slice(frame);
        session.total_rows = h;
        return h;
    }
    let total = h + s;
    session.buf.resize(total * rb, 0);
    if b > 0 {
        session
            .buf
            .copy_within((h - b) * rb..h * rb, (total - b) * rb);
    }
    if s > 0 {
        let src = (h - b - s) * rb;
        let dst = (h - b) * rb;
        session.buf[dst..dst + s * rb].copy_from_slice(&frame[src..src + s * rb]);
    }
    if b > 0 {
        session.buf[(total - b) * rb..total * rb].copy_from_slice(&frame[(h - b) * rb..h * rb]);
    }
    session.total_rows = total;
    s
}

/// 追加式拼接：在 `old_total - B` 处插入 k 行新正文，再把 footer 挪到新的底部。
/// header 永远在首帧位置，不会被再次写入。
fn apply_viewport_frame(
    session: &mut ScrollSession,
    frame: &[u8],
    k: usize,
    dir: ScrollDir,
) -> (usize, bool) {
    let h = session.ph_per_frame;
    let rb = session.row_bytes();
    if h == 0 || frame.len() < h * rb {
        return (0, false);
    }
    let b = session.bottom_fixed.min(h);
    let viewport = h.saturating_sub(b);
    if dir == ScrollDir::Forward && k > viewport {
        return (0, false);
    }

    let old_total = session.total_rows;
    let new_total = match dir {
        ScrollDir::Forward => old_total + k,
        ScrollDir::Backward => old_total.saturating_sub(k).max(h),
    };
    if new_total == old_total {
        // 没有高度变化时只刷新 footer（动画/迟到内容），正文保持原像素。
        if b > 0 {
            session.buf[(new_total - b) * rb..new_total * rb]
                .copy_from_slice(&frame[(h - b) * rb..h * rb]);
        }
        return (0, true);
    }

    if new_total > old_total {
        session.buf.resize(new_total * rb, 0);
    }

    // 1) 把旧 footer 挪到新的底部。
    if b > 0 {
        session
            .buf
            .copy_within((old_total - b) * rb..old_total * rb, (new_total - b) * rb);
    }
    // 2) 正向滚动：当前帧 footer 上方的 k 行就是新正文，插到旧正文尾部。
    if dir == ScrollDir::Forward && k > 0 {
        let src = (h - b - k) * rb;
        let dst = (old_total - b) * rb;
        session.buf[dst..dst + k * rb].copy_from_slice(&frame[src..src + k * rb]);
    }
    // 3) 反向滚动：footer 已上移，截掉尾部正文。
    if new_total < old_total {
        session.buf.truncate(new_total * rb);
    }
    // 4) 用当前帧刷新 footer。
    if b > 0 {
        session.buf[(new_total - b) * rb..new_total * rb]
            .copy_from_slice(&frame[(h - b) * rb..h * rb]);
    }
    session.total_rows = new_total;
    (old_total.abs_diff(new_total), true)
}

fn try_lock_bottom(session: &mut ScrollSession, current: &[u8]) -> bool {
    let h = session.ph_per_frame;
    let rb = session.row_bytes();
    if h == 0 || session.prev_frame.len() < h * rb {
        return false;
    }
    let candidate = detect_bottom_band(&session.prev_frame, current, session.pw, h);
    session.band_checks += 1;

    if let Some(c) = candidate {
        if let Some(prev) = session.band_candidate {
            if prev.abs_diff(c) <= 2 {
                let c = prev.max(c);
                session.bottom_fixed = c;
                session.bottom_locked = true;
                eprintln!(
                    "[shot-scroll] bottom band locked: {}px (checks={}, S={})",
                    c, session.band_checks, session.pending_delta
                );
                return true;
            }
        }
        session.band_candidate = Some(c);
    }

    let force = session.band_checks >= MAX_BAND_CHECKS
        || session.pending_delta.unsigned_abs() as usize >= h / 2;
    if force {
        let c = session.band_candidate.unwrap_or(0);
        session.bottom_fixed = if c >= MIN_BOTTOM { c } else { 0 };
        session.bottom_locked = true;
        eprintln!(
            "[shot-scroll] bottom band force-locked: {}px (checks={}, S={})",
            session.bottom_fixed, session.band_checks, session.pending_delta
        );
        return true;
    }
    false
}

pub fn append_frame(session: &mut ScrollSession, new_frame: Vec<u8>) -> (usize, bool) {
    let h = session.ph_per_frame;
    let rb = session.row_bytes();
    if h == 0 || new_frame.len() < h * rb {
        return (0, false);
    }

    if session.prev_frame.is_empty() {
        session.buf.clear();
        session.buf.extend_from_slice(&new_frame);
        session.total_rows = h;
        session.prev_frame = new_frame;
        return (h, true);
    }

    // 只把「同位置有变化的正文行」放进 mask：固定 header/footer 不参与位移匹配。
    let mask_owned = content_mask(&session.prev_frame, &new_frame, session.pw, h);

    let prev_sigs = row_signatures(&session.prev_frame, session.pw, h);
    let new_sigs = row_signatures(&new_frame, session.pw, h);
    let (k, dir, match_ratio) =
        find_offset_from_sigs_masked(&prev_sigs, &new_sigs, h, mask_owned.as_deref());

    if match_ratio < CONFIDENCE_THRESHOLD {
        // 丢弃帧同样计入静止计数（streak 语义 = 连续无可判定位移的帧）：无滚动 +
        // ≥4 行原地动画的页面 mask 全失配、帧被永久丢弃，不计入则「已到底部」
        // 提示永不出现；活跃滚动中丢弃与接受交错，streak 到不了阈值、无误触发。
        session.static_streak = session.static_streak.saturating_add(1);
        session.prev_frame = new_frame;
        return (0, false);
    }

    if k == 0 {
        session.static_streak = session.static_streak.saturating_add(1);
    } else {
        session.static_streak = 0;
    }

    if !session.bottom_locked {
        let signed = if dir == ScrollDir::Forward {
            k as i64
        } else {
            -(k as i64)
        };
        session.pending_delta += signed;
        let new_motion =
            (session.pending_delta - session.band_last_check_delta).abs() >= MIN_CHECK_DELTA;
        if new_motion {
            session.band_last_check_delta = session.pending_delta;
            if try_lock_bottom(session, &new_frame) {
                refine_pending_delta(session, &new_frame);
                let added = catch_up(session, &new_frame);
                session.prev_frame = new_frame;
                return (added, true);
            }
        }
        session.prev_frame = new_frame;
        return (0, false);
    }

    let (delta, applied) = apply_viewport_frame(session, &new_frame, k, dir);
    session.prev_frame = new_frame;
    (delta, applied)
}

/// 完成截屏前调用：footer 未锁定时补锁，并把延迟期间的位移一次补上。
pub fn finalize_session(session: &mut ScrollSession) {
    if session.bottom_locked {
        return;
    }
    let h = session.ph_per_frame;
    let rb = session.row_bytes();
    if h == 0 || session.buf.len() < h * rb {
        return;
    }
    let mut b = session.band_candidate.unwrap_or(0);
    if b < MIN_BOTTOM || b > h / 2 {
        b = 0;
    }
    session.bottom_fixed = b;
    session.bottom_locked = true;
    if session.prev_frame.len() >= h * rb {
        let frame = std::mem::take(&mut session.prev_frame);
        refine_pending_delta(session, &frame);
        catch_up(session, &frame);
        session.prev_frame = frame;
    }
}

pub fn should_emit() -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let last = LAST_EMIT_NS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 33_000_000 {
        return false;
    }
    LAST_EMIT_NS.store(now, Ordering::Relaxed);
    true
}

pub fn emit_preview(app: &tauri::AppHandle, session: &mut ScrollSession) {
    if !should_emit() {
        return;
    }
    if session.total_rows == 0 || session.pw == 0 {
        return;
    }
    if session.buf.len() < session.total_rows * session.row_bytes() {
        return;
    }
    let jpeg = match encode_jpeg(&session.buf, session.pw, session.total_rows, 0.65) {
        Ok(d) => d,
        Err(_) => return,
    };
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&jpeg);
    session.emit_seq += 1;
    let _ = app.emit(
        "screenshot-scroll-frame",
        serde_json::json!({
            "seq": session.emit_seq,
            "width": session.pw,
            "height": session.total_rows,
            "dataUrl": format!("data:image/jpeg;base64,{}", b64),
        }),
    );
}

pub fn capture_loop(app: tauri::AppHandle) {
    const FRAME_INTERVAL_MS: u64 = 12;
    let mut last_ignoring = false;

    while IS_RUNNING.load(Ordering::SeqCst) {
        let (sel_x, sel_y, sel_w, sel_h, overlay_id, cur_ignoring) = {
            let guard = lock_or_recover(&SESSION);
            match guard.as_ref() {
                Some(s) => (
                    s.sel_x,
                    s.sel_y,
                    s.sel_w,
                    s.sel_h,
                    s.overlay_window_id,
                    s.ignoring_mouse,
                ),
                None => return,
            }
        };
        if cur_ignoring != last_ignoring {
            let _ = app.emit("screenshot-scroll-passthrough", cur_ignoring);
            last_ignoring = cur_ignoring;
        }

        let frame = capture_below_overlay(sel_x, sel_y, sel_w, sel_h, overlay_id);
        if let Some((fw, fh, fbuf)) = frame {
            let mut guard = lock_or_recover(&SESSION);
            if let Some(session) = guard.as_mut() {
                if session.pw == 0 {
                    session.pw = fw;
                    session.ph_per_frame = fh;
                    eprintln!(
                        "[shot-scroll] first frame: {}x{}, buf_len={}, overlay_win_id={}",
                        fw,
                        fh,
                        fbuf.len(),
                        overlay_id
                    );
                }
                if fw == session.pw && fh == session.ph_per_frame {
                    let (added, _changed) = append_frame(session, fbuf);
                    if session.emit_seq == 0 {
                        eprintln!(
                            "[shot-scroll] first append: added={} total_rows={} bottom_fixed={} locked={}",
                            added, session.total_rows, session.bottom_fixed, session.bottom_locked
                        );
                    }
                    emit_preview(&app, session);
                    // 自动停止：连续 ~240ms 无位移，通知前端
                    const AUTO_STOP_FRAMES: u32 = 20;
                    if session.static_streak == AUTO_STOP_FRAMES {
                        let _ = app.emit("screenshot-scroll-stopped", ());
                    }
                }
            }
        } else if last_ignoring == cur_ignoring {
            static LOGGED_NONE: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !LOGGED_NONE.swap(true, Ordering::Relaxed) {
                eprintln!(
                    "[shot-scroll] capture_below_overlay returned None (sel={},{},{},{} win={})",
                    sel_x, sel_y, sel_w, sel_h, overlay_id
                );
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(FRAME_INTERVAL_MS));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 24;
    const H: usize = 100;
    const TOP: usize = 12;
    const BOTTOM: usize = 20;

    fn make_test_session(w: usize, h: usize) -> ScrollSession {
        ScrollSession {
            sel_x: 0.0,
            sel_y: 0.0,
            sel_w: 0.0,
            sel_h: 0.0,
            pw: w,
            ph_per_frame: h,
            buf: Vec::new(),
            total_rows: 0,
            prev_frame: Vec::new(),
            overlay_window_id: 0,
            ns_window_addr: 0,
            ignoring_mouse: false,
            emit_seq: 0,
            bottom_fixed: 0,
            bottom_locked: false,
            band_candidate: None,
            band_checks: 0,
            band_last_check_delta: 0,
            pending_delta: 0,
            toolbar_rect: None,
            static_streak: 0,
        }
    }

    /// 每行按 x 做三色交替，保证行签名唯一、水平方向有可测边缘。
    fn fill_row(buf: &mut [u8], w: usize, y: usize, v: u8) {
        let rb = w * 4;
        for x in 0..w {
            let vv = if x % 3 == 0 {
                v
            } else if x % 3 == 1 {
                v / 2
            } else {
                255u8.wrapping_sub(v)
            };
            let i = y * rb + x * 4;
            buf[i] = vv;
            buf[i + 1] = vv;
            buf[i + 2] = vv;
            buf[i + 3] = 255;
        }
    }

    fn content_value(doc: usize) -> u8 {
        ((doc * 7) % 200 + 1) as u8
    }

    fn make_frame(
        w: usize,
        h: usize,
        offset: usize,
        fixed_top: usize,
        fixed_bottom: usize,
    ) -> Vec<u8> {
        let mut buf = vec![0u8; w * h * 4];
        for y in 0..h {
            let v = if y < fixed_top {
                250
            } else if y >= h - fixed_bottom {
                240
            } else {
                content_value(offset + y - fixed_top)
            };
            fill_row(&mut buf, w, y, v);
        }
        buf
    }

    fn row_value(buf: &[u8], w: usize, y: usize) -> u8 {
        buf[y * w * 4]
    }

    /// 「模糊」帧：header/footer 正常、正文行是无法与任何真实内容匹配的垃圾值
    /// （201..239 与内容 1..200 / header 250 / footer 240 全不碰撞），与前后帧
    /// 都无法配准 → 走丢弃路径。
    fn make_blur_frame(w: usize, h: usize, fixed_top: usize, fixed_bottom: usize) -> Vec<u8> {
        let mut buf = vec![0u8; w * h * 4];
        for y in 0..h {
            let v = if y < fixed_top {
                250
            } else if y >= h - fixed_bottom {
                240
            } else {
                201 + ((y - fixed_top) % 39) as u8
            };
            fill_row(&mut buf, w, y, v);
        }
        buf
    }

    /// 原地动画行：帧间在两组互不重叠的垃圾值域间整体翻转，行间取值互异。
    fn animate_rows(buf: &mut [u8], w: usize, y0: usize, count: usize, tick: usize) {
        let base = if tick % 2 == 0 { 201 } else { 220 };
        for (i, y) in (y0..y0 + count).enumerate() {
            fill_row(buf, w, y, base + i as u8);
        }
    }

    fn run_sequence(frames: &[Vec<u8>], w: usize, h: usize) -> ScrollSession {
        let mut session = make_test_session(w, h);
        for f in frames {
            append_frame(&mut session, f.clone());
        }
        session
    }

    fn assert_header(session: &ScrollSession, w: usize, t: usize) {
        for y in 0..t {
            assert_eq!(row_value(&session.buf, w, y), 250, "header row {y}");
        }
    }

    fn assert_footer(session: &ScrollSession, w: usize, b: usize) {
        for i in 0..b {
            let y = session.total_rows - b + i;
            assert_eq!(row_value(&session.buf, w, y), 240, "footer row {y}");
        }
    }

    #[test]
    fn test_detect_bottom_band_footer() {
        let f0 = make_frame(W, H, 0, TOP, BOTTOM);
        let f1 = make_frame(W, H, 10, TOP, BOTTOM);
        assert_eq!(detect_bottom_band(&f0, &f1, W, H), Some(BOTTOM));
    }

    #[test]
    fn test_detect_bottom_band_no_footer() {
        let f0 = make_frame(W, H, 0, TOP, 0);
        let f1 = make_frame(W, H, 10, TOP, 0);
        assert_eq!(detect_bottom_band(&f0, &f1, W, H), None);
    }

    #[test]
    fn test_detect_bottom_band_large() {
        const H2: usize = 300;
        const B2: usize = 80;
        let f0 = make_frame(W, H2, 0, 60, B2);
        let f1 = make_frame(W, H2, 10, 60, B2);
        assert_eq!(detect_bottom_band(&f0, &f1, W, H2), Some(B2));
    }

    #[test]
    fn test_header_and_footer_stitched_once() {
        let offsets: Vec<usize> = (0..=10).map(|i| i * 10).collect();
        let frames: Vec<Vec<u8>> = offsets
            .iter()
            .map(|&o| make_frame(W, H, o, TOP, BOTTOM))
            .collect();
        let session = run_sequence(&frames, W, H);
        let last = *offsets.last().unwrap();
        let body_rows = last + (H - TOP - BOTTOM);
        assert_eq!(session.bottom_fixed, BOTTOM);
        assert_eq!(session.total_rows, H + last);
        assert_header(&session, W, TOP);
        for i in 0..body_rows {
            assert_eq!(
                row_value(&session.buf, W, TOP + i),
                content_value(i),
                "body row {i}"
            );
        }
        assert_footer(&session, W, BOTTOM);
    }

    #[test]
    fn test_no_fixed_stitched() {
        let offsets: Vec<usize> = (0..=10).map(|i| i * 10).collect();
        let frames: Vec<Vec<u8>> = offsets.iter().map(|&o| make_frame(W, H, o, 0, 0)).collect();
        let session = run_sequence(&frames, W, H);
        let last = *offsets.last().unwrap();
        assert_eq!(session.bottom_fixed, 0);
        assert_eq!(session.total_rows, H + last);
        for i in 0..H + last {
            assert_eq!(row_value(&session.buf, W, i), content_value(i), "row {i}");
        }
    }

    #[test]
    fn test_header_only_stitched() {
        let offsets: Vec<usize> = (0..=10).map(|i| i * 10).collect();
        let frames: Vec<Vec<u8>> = offsets
            .iter()
            .map(|&o| make_frame(W, H, o, TOP, 0))
            .collect();
        let session = run_sequence(&frames, W, H);
        let last = *offsets.last().unwrap();
        let body_rows = last + (H - TOP);
        assert_eq!(session.bottom_fixed, 0);
        assert_eq!(session.total_rows, H + last);
        assert_header(&session, W, TOP);
        for i in 0..body_rows {
            assert_eq!(row_value(&session.buf, W, TOP + i), content_value(i));
        }
    }

    #[test]
    fn test_footer_only_stitched() {
        let offsets: Vec<usize> = (0..=10).map(|i| i * 10).collect();
        let frames: Vec<Vec<u8>> = offsets
            .iter()
            .map(|&o| make_frame(W, H, o, 0, BOTTOM))
            .collect();
        let session = run_sequence(&frames, W, H);
        let last = *offsets.last().unwrap();
        let body_rows = last + H - BOTTOM;
        assert_eq!(session.bottom_fixed, BOTTOM);
        assert_eq!(session.total_rows, H + last);
        for i in 0..body_rows {
            assert_eq!(row_value(&session.buf, W, i), content_value(i));
        }
        assert_footer(&session, W, BOTTOM);
    }

    #[test]
    fn test_large_fixed_bands_stitched_once() {
        const H2: usize = 300;
        const T2: usize = 60;
        const B2: usize = 80;
        let offsets: Vec<usize> = (0..=5).map(|i| i * 10).collect();
        let frames: Vec<Vec<u8>> = offsets
            .iter()
            .map(|&o| make_frame(W, H2, o, T2, B2))
            .collect();
        let session = run_sequence(&frames, W, H2);
        let last = *offsets.last().unwrap();
        let body_rows = last + (H2 - T2 - B2);
        assert_eq!(session.bottom_fixed, B2);
        assert_eq!(session.total_rows, H2 + last);
        for y in 0..T2 {
            assert_eq!(row_value(&session.buf, W, y), 250);
        }
        for i in 0..body_rows {
            assert_eq!(row_value(&session.buf, W, T2 + i), content_value(i));
        }
        for i in 0..B2 {
            assert_eq!(row_value(&session.buf, W, session.total_rows - B2 + i), 240);
        }
    }

    #[test]
    fn test_backward_trims_but_keeps_header_footer_once() {
        let offsets = [0, 30, 20, 10];
        let frames: Vec<Vec<u8>> = offsets
            .iter()
            .map(|&o| make_frame(W, H, o, TOP, BOTTOM))
            .collect();
        let session = run_sequence(&frames, W, H);
        assert_eq!(session.bottom_fixed, BOTTOM);
        assert_eq!(session.total_rows, H + 10);
        assert_header(&session, W, TOP);
        assert_footer(&session, W, BOTTOM);
        let body_rows = session.total_rows - TOP - BOTTOM;
        for i in 0..body_rows {
            assert_eq!(row_value(&session.buf, W, TOP + i), content_value(i));
        }
    }

    #[test]
    fn test_finish_before_lock_catches_up() {
        let f0 = make_frame(W, H, 0, TOP, BOTTOM);
        let f1 = make_frame(W, H, 10, TOP, BOTTOM);
        let mut session = make_test_session(W, H);
        append_frame(&mut session, f0);
        append_frame(&mut session, f1);
        assert!(!session.bottom_locked);
        finalize_session(&mut session);
        assert!(session.bottom_locked);
        assert_eq!(session.bottom_fixed, BOTTOM);
        assert_eq!(session.total_rows, H + 10);
        assert_header(&session, W, TOP);
        assert_footer(&session, W, BOTTOM);
        for i in 0..(10 + H - TOP - BOTTOM) {
            assert_eq!(row_value(&session.buf, W, TOP + i), content_value(i));
        }
    }

    #[test]
    fn test_no_scroll_returns_first_frame() {
        let f0 = make_frame(W, H, 0, TOP, BOTTOM);
        let mut session = make_test_session(W, H);
        append_frame(&mut session, f0.clone());
        finalize_session(&mut session);
        assert_eq!(session.total_rows, H);
        assert_eq!(session.buf, f0);
    }

    #[test]
    fn test_animated_static_page_keeps_autostop_streak() {
        // 无滚动 + ≥4 行原地动画：帧因 mask 全失配被永久丢弃，streak 仍须累计，
        // 否则「已到底部」自动停止提示永不触发。
        let mut session = make_test_session(W, H);
        append_frame(&mut session, make_frame(W, H, 0, TOP, BOTTOM));
        for tick in 0..24 {
            let mut f = make_frame(W, H, 0, TOP, BOTTOM);
            animate_rows(&mut f, W, 40, 12, tick);
            append_frame(&mut session, f);
        }
        assert!(
            session.static_streak >= 20,
            "streak={}",
            session.static_streak
        );
        assert_eq!(session.total_rows, H);
    }

    #[test]
    fn test_catch_up_survives_dropped_frames() {
        // 解锁窗口内丢帧（模糊帧 + 后续帧与模糊帧同样失配）：位移无从累计，S 低估；
        // 锁定时「首帧 ↔ 当前帧」直配校准净位移，catch_up 接缝仍逐行正确。
        let mut session = make_test_session(W, H);
        append_frame(&mut session, make_frame(W, H, 0, TOP, BOTTOM));
        append_frame(&mut session, make_blur_frame(W, H, TOP, BOTTOM));
        for o in [10, 12, 14, 16, 18] {
            append_frame(&mut session, make_frame(W, H, o, TOP, BOTTOM));
        }
        let last = 18;
        assert_eq!(session.bottom_fixed, BOTTOM);
        assert_eq!(session.total_rows, H + last);
        assert_header(&session, W, TOP);
        for i in 0..(last + H - TOP - BOTTOM) {
            assert_eq!(
                row_value(&session.buf, W, TOP + i),
                content_value(i),
                "body row {i}"
            );
        }
        assert_footer(&session, W, BOTTOM);
    }
}
