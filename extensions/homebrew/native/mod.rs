//! Homebrew 管理扩展：包列表 + 服务管理 + 包详情 + 一键更新 + 卸载。
//!
//! 命令：
//! - `brew_status`：Homebrew 版本 + 全部已安装包（版本 / 最新版 / 描述 / 是否可升级）
//! - `brew_services`：列出 brew services 状态
//! - `brew_info`：单个包详情（依赖 / 反向依赖 / 版本 / 描述）
//! - `brew_run_state`：查询当前 brew_run 运行态（operation + step），前端组件销毁后仍可查询
//! - `brew_run`：流式执行 brew 子命令（update→upgrade→cleanup→autoremove / uninstall→autoremove / services start|stop|restart）
//!
//! brew 可执行路径硬探测（/opt/homebrew/bin/brew Apple Silicon / /usr/local/bin/brew Intel），
//! 不依赖 GUI 进程 PATH（可能不含 brew bin 目录）。
//!
//! **性能**：所有 brew 命令经 `brew_command` 统一注入 `HOMEBREW_NO_AUTO_UPDATE=1`（禁止隐式
//! 自动更新，消除联网拉取元数据的等待——实测首次加载从 ~40s 降至 ~1s）。
//! `brew_status` 用 `brew info --json=v2 --installed` 一次取全部已安装包（名称/描述/已安装版本），
//! 并发 `brew outdated --json=v2` 做过期检测，共 3 次 brew 进程（原先 6 次）。
//!
//! **后台元数据刷新**：`HOMEBREW_NO_AUTO_UPDATE=1` 的代价是 `brew outdated` 只对比本地 api 缓存，
//! 元数据陈旧时进入视图永远查不到新版本。`brew_status` 检测 api 元数据 mtime 超 24h（brew 自身
//! auto-update 同款节律与判定源）时后台 spawn `brew update`（复用 RunGuard 占用 BREW_RUNNING，
//! 完成时 Drop 发 `brew-run-done` 驱动前端重拉），快路径立即返回缓存态 + `refreshing` 标志；
//! 失败重试受 10min 冷却约束（完成事件驱动的重拉若 mtime 未变会无限再 spawn）。
//!
//! **运行态持久化**：`BREW_RUNNING`（LazyLock<Mutex<Option<BrewRunState>>>）跨组件生命周期持久化，
//! `brew_run` 经 RAII guard（`RunGuard`）占位 + 逐步更新 step，Drop 时自动清空 + emit `brew-run-done`
//! 事件。前端组件被 KeepAlive 卸载（LRU 驱逐 / navigate 重载）后，重开时经
//! `brew_run_state` 查询残留态，防止重复触发 + 恢复进度显示。guard 拒绝并发 `brew_run` 调用。
//!
//! **下载进度百分比**：brew 的 `DownloadQueue` 只在 TTY 上渲染进度块（spinner + `#` 条 + 字节数，
//! 20fps 原地重绘；管道捕获只有 `✔︎` 完成行），且 pty winsize 为 0×0 时 brew 会抑制进度行。
//! 故 `brew_run` 的流式步骤优先经 `Pty`（openpty 120×40 + `TERM=xterm-256color`，对齐 Homebrew
//! 官方 GUI brewui 的 PseudoTerminal）执行，`TerminalAssembler` 按 brew 的输出契约重组行
//! （单行块 `\r` 重绘、多行块 `ESC[<n>F` 回卷、完成行覆写或换行落定，SGR/OSC 剥离），
//! `parse_progress_row` 提取结构化进度经 progress 事件下发（整数百分比/阶段/尺寸变化才发，
//! 20fps 帧流不逐帧透传）。pty 分配失败回退管道捕获（仅完成行、无百分比，语义同旧实现）。

use crate::runtime::registry::Extension;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

pub struct HomebrewExtension;

#[async_trait::async_trait]
impl Extension for HomebrewExtension {
    fn id(&self) -> &'static str {
        "homebrew"
    }
}

// ============================================================================
// 类型
// ============================================================================

#[derive(serde::Serialize)]
pub struct BrewEvent {
    /// "line" | "step" | "done" | "error" | "progress"
    kind: &'static str,
    text: String,
    /// progress 事件的结构化载荷（下载行解析），其余 kind 省略
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<DownloadProgress>,
}

#[derive(serde::Serialize)]
pub struct InstalledPackage {
    pub name: String,
    /// "formula" | "cask"
    pub kind: String,
    pub desc: String,
    /// 当前已安装版本
    pub version: String,
    /// 最新可用版本（空 = 已是最新）
    pub new_version: String,
}

/// `brew info --json=v2 --installed` 解析中间结构。
struct RawPackage {
    name: String,
    kind: String,
    desc: String,
    version: String,
}

#[derive(serde::Serialize)]
pub struct BrewStatus {
    pub version: String,
    pub packages: Vec<InstalledPackage>,
    pub has_update: bool,
    /// 元数据陈旧，后台 `brew update` 已发起或进行中（完成经 `brew-run-done` 驱动前端重拉）
    pub refreshing: bool,
}

#[derive(serde::Serialize)]
pub struct BrewService {
    pub name: String,
    pub status: String,
}

#[derive(serde::Serialize, Clone)]
pub struct PackageSummary {
    pub name: String,
    pub version: String,
    pub desc: String,
}

#[derive(serde::Serialize)]
pub struct BrewInfo {
    pub desc: String,
    pub deps: Vec<PackageSummary>,
    pub uses: Vec<PackageSummary>,
}

/// 当前 brew_run 运行态（跨组件生命周期持久化，窗口隐藏/重开后仍可查询）。
#[derive(serde::Serialize, Clone)]
pub struct BrewRunState {
    /// "update_upgrade" / "uninstall" / "services_start" 等
    pub operation: String,
    /// 当前正在执行的步骤名（如 "update"、"upgrade"、"uninstall"）
    pub step: String,
}

/// 全局运行态：Some = 有操作进行中，None = 空闲。
/// 前端组件销毁后仍可经 brew_run_state 命令查询。
static BREW_RUNNING: LazyLock<Mutex<Option<BrewRunState>>> = LazyLock::new(|| Mutex::new(None));

/// 尝试占用运行态。已有操作进行中则返回 false（防并发）。
fn try_set_running(operation: &str) -> bool {
    let mut guard = BREW_RUNNING.lock().unwrap();
    if guard.is_some() {
        return false;
    }
    *guard = Some(BrewRunState {
        operation: operation.to_string(),
        step: String::new(),
    });
    true
}

/// 清空运行态，返回之前的值（guard Drop 时调用）。
fn take_running() -> Option<BrewRunState> {
    BREW_RUNNING.lock().unwrap().take()
}

/// RAII guard：创建时占位 + 设 operation，Drop 时清空 + emit brew-run-done。
/// 确保任何退出路径（正常返回 / ?传播错误 / panic unwind）都清理状态并通知前端。
struct RunGuard {
    app: AppHandle,
}

impl RunGuard {
    /// 尝试占用运行态。已有操作进行中则返回 None（调用方应拒绝）。
    fn try_acquire(app: AppHandle, operation: &str) -> Option<Self> {
        if try_set_running(operation) {
            Some(RunGuard { app })
        } else {
            None
        }
    }

    /// 更新当前步骤名（run_brew_step 前调用）。
    fn set_step(&self, step: &str) {
        if let Some(state) = BREW_RUNNING.lock().unwrap().as_mut() {
            state.step = step.to_string();
        }
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        let prev = take_running();
        let _ = self.app.emit("brew-run-done", prev);
    }
}

// ============================================================================
// 辅助
// ============================================================================

/// 探测 brew 可执行路径（Apple Silicon → Intel 顺序）。
fn brew_path() -> Option<&'static str> {
    ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
}

/// 确保 PATH 含系统 + Homebrew bin 目录（GUI 进程 PATH 可能不全）。
fn ensure_brew_path() -> String {
    let mut path = std::env::var("PATH").unwrap_or_default();
    for dir in [
        "/opt/homebrew/bin",
        "/opt/homebrew/sbin",
        "/usr/local/bin",
        "/usr/local/sbin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ] {
        if !path.contains(dir) {
            path = format!("{dir}:{path}");
        }
    }
    path
}

/// 构建 brew 命令：统一注入 PATH + `HOMEBREW_NO_AUTO_UPDATE=1`（禁止隐式自动更新，
/// 消除联网拉取元数据的等待）。
fn brew_command(brew: &str, path: &str) -> Command {
    let mut cmd = Command::new(brew);
    cmd.env("PATH", path).env("HOMEBREW_NO_AUTO_UPDATE", "1");
    cmd
}

// ============================================================================
// PTY（伪终端执行）
// ============================================================================

/// pty 主/从描述符对：子进程的 stdout/stderr 接到从端（真实终端设备，`isatty` 成立），
/// brew 据此渲染原生下载进度块。
///
/// 主端留在本进程读取；从端在父进程侧保持打开直到排空完成（Darwin 在最后一个从端
/// 关闭时丢弃队列中未读字节），故 reader 的结束条件是「子进程已退出 + 静默期」或读错误，
/// 而非 EOF（父进程持有从端时 master 永远不会 EOF）。
struct Pty {
    master: std::os::fd::OwnedFd,
    slave: std::os::fd::OwnedFd,
}

impl Pty {
    /// openpty 120×40。**winsize 必须非零**：openpty 默认 0×0，brew 的 `Tty.height` 判 0
    /// 会让下载队列 `max_lines=0`、完全不渲染待下载行（brewui 同款注释与取值）。
    fn new() -> std::io::Result<Self> {
        use std::os::fd::FromRawFd;
        let mut master: libc::c_int = -1;
        let mut slave: libc::c_int = -1;
        let mut size = libc::winsize {
            ws_row: 40,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: 出参与 winsize 均为栈上局部变量的有效指针
        let rc = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let pty = Pty {
            master: unsafe { std::os::fd::OwnedFd::from_raw_fd(master) },
            slave: unsafe { std::os::fd::OwnedFd::from_raw_fd(slave) },
        };
        pty.configure_replica();
        Ok(pty)
    }

    /// 清 OPOST（禁 ONLCR 把 `\n` 改写 `\r\n` 混入捕获行——子进程自己写的 `\r` 不受影响）
    /// 与 ECHO 家族（无输入交互，防意外回显）。
    fn configure_replica(&self) {
        use std::os::fd::AsRawFd;
        // SAFETY: tcgetattr / tcsetattr 传栈上 termios，fd 为本结构持有的有效从端
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(self.slave.as_raw_fd(), &mut t) == 0 {
                t.c_oflag &= !libc::OPOST;
                t.c_lflag &= !(libc::ECHO | libc::ECHOE | libc::ECHOK | libc::ECHONL);
                libc::tcsetattr(self.slave.as_raw_fd(), libc::TCSANOW, &t);
            }
        }
    }
}

/// 阻塞读 master：poll 200ms 轮询 + `exited` 标志（子进程已退 + 静默期 = 排空完成）。
/// `exited` 由持有子进程的一方在 `wait` 落定（含错误路径）后置位；读错误 / EOF
/// （EIO：全部写端关闭）立即结束。运行在 `spawn_blocking`（poll 会挂起，不能占协作线程池）。
fn pty_read_loop(
    master: std::os::fd::OwnedFd,
    exited: Arc<AtomicBool>,
    tx: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
) {
    use std::os::fd::AsRawFd;
    let fd = master.as_raw_fd();
    let mut buf = [0u8; 8192];
    loop {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN as libc::c_short,
            revents: 0,
        };
        // SAFETY: pfd 为栈上有效单元素数组
        let ready = unsafe { libc::poll(&mut pfd, 1, 200) };
        if ready == 0 {
            if exited.load(Ordering::Acquire) {
                break; // 子进程已退 + 200ms 静默：剩余输出已排空
            }
            continue;
        }
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        // SAFETY: buf 为栈上有效缓冲，长度按容量传
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n == 0 {
            break; // EOF：写端全关
        }
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue; // 信号打断重读，不截断剩余输出
            }
            break; // EIO 等：Darwin 写端全关的正常结束信号，或读端失效
        }
        if tx.send(buf[..n as usize].to_vec()).is_err() {
            break; // 消费方已结束
        }
    }
}

// ============================================================================
// 终端行重组（brew TTY 输出 → 纯文本行 + 重绘行）
// ============================================================================

/// brew TTY 下载块的行级终端语义重组器（brewui `TerminalLineAssembler` 的语义子集，
/// 不做 SGR/OSC 渲染——只需纯文本行）。brew 的输出契约（`DownloadQueue#fetch` 重绘循环）：
/// - 单行进度块：`\r{行}ESC[K` 帧尾 `ESC[0G`，逐帧原地重绘、永不换行
/// - 多行块：行间 `\n`、末行无换行，帧尾 `ESC[<n>F` 回卷到块首逐帧重绘
/// - 完成行（✔︎/✘）单行块经 `\n` 提交落定；多行块里**覆写块内既有行、永不提交**
/// - 其余终端序列（SGR、同步更新 `ESC[?2026h/l`、光标显隐等）一律剥离
///
/// 产出两组事件：换行落定的行（前端既有完成行解析的输入）与本 chunk 触碰过的行文本
/// （进度提取输入；含首次绘制——进度条第一帧即有事件，无需等重绘）。
struct TerminalAssembler {
    /// 已提交行窗口（回卷可覆写），上限 `WINDOW`，超限逐出最旧（丢弃其 dirty 记账）
    rows: Vec<RowState>,
    /// 正在绘制的行（最后一个 `\n` 之后，或块中 `\n` 步降后的当前行）
    current: RowState,
    next_serial: u64,
    /// 列光标（0 起）
    column: usize,
    /// 行光标：0 = current，n = rows[len-n]（`ESC[<n>F` 回卷置位）
    row_cursor: usize,
    /// 跨 chunk 的 UTF-8 未解码尾巴
    undecoded: Vec<u8>,
    /// 跨 chunk 的转义序列半成品
    esc: EscParse,
    /// 本 chunk 换行落定的行（consume 出参缓冲）
    committed: Vec<String>,
    /// 本 chunk 触碰过的行序列号（含 current）
    dirty: HashSet<u64>,
}

struct RowState {
    cells: Vec<char>,
    serial: u64,
}

impl RowState {
    fn new(serial: u64) -> Self {
        Self {
            cells: vec![],
            serial,
        }
    }

    fn text(&self) -> String {
        self.cells.iter().collect()
    }
}

enum EscParse {
    None,
    /// ESC 已见，待下一字符定类型
    Esc,
    /// CSI：参数字节积累中
    Csi(String),
    /// OSC：吞噬至 BEL / ST
    Osc,
}

/// 已提交行窗口深度：brew 下载块 ≤ 并发下载数（默认 8），40 为 brewui 同款保守值再放宽
const WINDOW: usize = 64;

impl TerminalAssembler {
    fn new() -> Self {
        Self {
            rows: vec![],
            current: RowState::new(0),
            next_serial: 1,
            column: 0,
            row_cursor: 0,
            undecoded: Vec::new(),
            esc: EscParse::None,
            committed: vec![],
            dirty: HashSet::new(),
        }
    }

    /// 消费原始字节 →（本 chunk 换行落定的行，本 chunk 触碰过的行文本）。
    /// UTF-8 序列可能跨 chunk 切断：只解码完整前缀，尾巴留在 `undecoded` 等下个 chunk。
    fn consume(&mut self, bytes: &[u8]) -> (Vec<String>, Vec<String>) {
        self.undecoded.extend_from_slice(bytes);
        let text = take_decodable(&mut self.undecoded);
        for ch in text.chars() {
            self.consume_char(ch);
        }
        let committed = std::mem::take(&mut self.committed);
        let revised = self.take_revised();
        (committed, revised)
    }

    /// 流结束时收尾：无换行的尾行经此落定（brewui `flush` 同款——「流结束本身就是
    /// 行的终止」）。空 current 返回 None；窗口内已提交行无需处理（终态已在位）。
    fn flush(&mut self) -> Option<String> {
        if self.current.cells.is_empty() {
            return None;
        }
        let line = self.current.text();
        self.current = RowState::new(self.next_serial);
        self.next_serial += 1;
        self.column = 0;
        Some(line)
    }

    fn consume_char(&mut self, ch: char) {
        if !matches!(self.esc, EscParse::None) {
            self.consume_esc(ch);
            return;
        }
        match ch {
            '\n' => self.newline(),
            '\r' => self.column = 0,
            '\u{8}' => self.column = self.column.saturating_sub(1),
            '\u{1b}' => self.esc = EscParse::Esc,
            // 其余 C0 控制（BEL/TAB 等）无可见内容
            c if (c as u32) < 0x20 => {}
            c => self.write(c),
        }
    }

    fn consume_esc(&mut self, ch: char) {
        match std::mem::replace(&mut self.esc, EscParse::None) {
            EscParse::None => unreachable!("consume_esc 仅在转义进行中调用"),
            EscParse::Esc => match ch {
                '[' => self.esc = EscParse::Csi(String::new()),
                ']' => self.esc = EscParse::Osc,
                // 两字符转义（ESC 7/8/=/>、OSC 终止符 ESC\ 的后半）无行语义
                _ => {}
            },
            EscParse::Csi(params) => {
                if ('\u{40}'..='\u{7e}').contains(&ch) {
                    self.apply_csi(&params, ch);
                } else {
                    // 参数/中间字节（数字、`;`、`?`、空格等）继续积累
                    self.esc = EscParse::Csi(params + &ch.to_string());
                }
            }
            EscParse::Osc => match ch {
                '\u{7}' => {}                         // BEL 终止
                '\u{1b}' => self.esc = EscParse::Esc, // ST（ESC\）的前半
                _ => self.esc = EscParse::Osc,
            },
        }
    }

    fn apply_csi(&mut self, params: &str, final_byte: char) {
        // 私有序列（`?` 前缀：光标显隐 ESC[?25l、行回绕 ESC[?7l、同步更新 ESC[?2026h/l）
        // 无行语义，整体剥离
        if params.starts_with('?') {
            return;
        }
        let first = params
            .split(';')
            .next()
            .and_then(|s| s.parse::<usize>().ok());
        let n = first.filter(|v| *v > 0).unwrap_or(1);
        match final_byte {
            // CPL/CUU：上移 n 行。F 兼置列 0。超窗回卷忽略（降级为继续写 current，
            // 与 brewui 同款防御——brew 下载块远小于窗口，正常不会触达）
            'F' | 'A' => {
                let target = self.row_cursor + n;
                if target <= self.rows.len() {
                    self.row_cursor = target;
                    if final_byte == 'F' {
                        self.column = 0;
                    }
                }
            }
            'B' => self.row_cursor = self.row_cursor.saturating_sub(n),
            'G' => self.column = n - 1,
            'C' => self.column += n,
            'D' => self.column = self.column.saturating_sub(n),
            'K' => self.erase_in_line(first.unwrap_or(0)),
            // SGR（m）与其余序列：无行语义
            _ => {}
        }
    }

    fn newline(&mut self) {
        if self.row_cursor > 0 {
            // 多行下载块中：步降到下一行而非提交（块内行由帧尾回卷重绘）
            self.row_cursor -= 1;
            self.column = 0;
            return;
        }
        let line = self.current.text();
        self.committed.push(line);
        // 提交行进窗口（保留 serial：dirty 记账跨提交连续，回卷仍可覆写它）
        let committed_row = std::mem::replace(&mut self.current, RowState::new(self.next_serial));
        self.next_serial += 1;
        self.rows.push(committed_row);
        self.column = 0;
        if self.rows.len() > WINDOW {
            let drop_n = self.rows.len() - WINDOW;
            for r in self.rows.drain(..drop_n) {
                self.dirty.remove(&r.serial);
            }
        }
    }

    /// 拿到当前写入目标行（row_cursor 解析；超窗/越界返回 None）
    fn target_row(&mut self) -> Option<&mut RowState> {
        if self.row_cursor == 0 {
            return Some(&mut self.current);
        }
        let idx = self.rows.len().checked_sub(self.row_cursor)?;
        self.rows.get_mut(idx)
    }

    fn write(&mut self, ch: char) {
        let column = self.column;
        let serial = match self.target_row() {
            Some(row) => {
                if column > row.cells.len() {
                    row.cells.resize(column, ' ');
                }
                if column < row.cells.len() {
                    row.cells[column] = ch;
                } else {
                    row.cells.push(ch);
                }
                row.serial
            }
            // 回卷越界（不应发生，apply_csi 已拦截）：该字符丢弃
            None => return,
        };
        self.dirty.insert(serial);
        self.column += 1;
    }

    fn erase_in_line(&mut self, mode: usize) {
        let column = self.column;
        let serial = match self.target_row() {
            Some(row) => {
                match mode {
                    // 0（默认）：擦列到行尾
                    0 => row.cells.truncate(column),
                    // 1：擦行首到列（置空格，保持列位）
                    1 => {
                        let end = (column + 1).min(row.cells.len());
                        for cell in row.cells.iter_mut().take(end) {
                            *cell = ' ';
                        }
                    }
                    // 2：整行
                    _ => row.cells.clear(),
                }
                row.serial
            }
            None => return,
        };
        if !self.dirty.contains(&serial) {
            self.dirty.insert(serial);
        }
    }

    /// 本 chunk 触碰行文本（含 current；去重后按窗口序产出），随后清 dirty
    fn take_revised(&mut self) -> Vec<String> {
        let mut out = vec![];
        if self.dirty.contains(&self.current.serial) {
            out.push(self.current.text());
        }
        for row in &self.rows {
            if self.dirty.contains(&row.serial) {
                out.push(row.text());
            }
        }
        self.dirty.clear();
        out
    }
}

/// 取出缓冲中最长的完整 UTF-8 前缀：不完整的多字节尾巴留待下个 chunk 拼接；
/// 非法序列丢弃首字节（防永久卡死），brew 输出为干净 UTF-8，仅理论路径。
fn take_decodable(undecoded: &mut Vec<u8>) -> String {
    match std::str::from_utf8(undecoded) {
        Ok(s) => {
            let out = s.to_string();
            undecoded.clear();
            out
        }
        Err(e) => {
            let valid = e.valid_up_to();
            let out = String::from_utf8_lossy(&undecoded[..valid]).into_owned();
            if e.error_len().is_some() {
                undecoded.drain(..valid + 1);
            } else {
                undecoded.drain(..valid);
            }
            out
        }
    }
}

// ============================================================================
// 下载进度解析
// ============================================================================

/// progress 事件的结构化载荷（`BrewEvent` 扩展字段）。
#[derive(serde::Serialize, Clone, PartialEq)]
pub struct DownloadProgress {
    /// 下载对象名：`Bottle/Cask/Formula <name> (<ver>)` 提取的 name 段；其余对象
    /// （`JSON API …`、`Resource …` 等）为消息原文。前端按归一化短名匹配列表行
    /// （tap 全限定名同 `✔︎` 行口径）
    pub name: String,
    /// 0-100；None = 未知总量（Preparing/Verifying/总量 `-------`）→ 前端不定进度
    pub percent: Option<f64>,
    /// 已下载字节（None = 无尺寸段或未知）
    pub fetched: Option<u64>,
    /// 总字节（None = 未知）
    pub total: Option<u64>,
    /// 阶段名（Preparing/Downloading/Verifying/Verified/…；空 = 尚无进度段）
    pub phase: String,
}

/// spinner 帧（DownloadQueue::Spinner FRAMES）+ 完成 ✔ / 失败 ✘ 状态符
const STATUS_CHARS: &str = "⠋⠙⠚⠞⠖⠦⠴⠲⠳⠓";

/// 下载行是否以 ✔/✘ 状态符开头（完成行——多行块里永不提交，需补发 line 事件）
fn is_completion_row(text: &str) -> bool {
    matches!(text.chars().next(), Some('\u{2714}') | Some('\u{2718}'))
}

/// 下载行文本（ANSI 已剥离）→ 结构化进度。行形（`DownloadQueue#message_with_progress`）：
/// `{✔|✘|⠋…} {message}{pad}{#bar}{pad}{phase}{pad}{fetched}/{total}`
/// 尺寸格式 `%5.1f%2s`（单位 B/KB/MB/GB，1000 进制；总量未知 `-------`）。
/// 无进度段的在途行（`{状态符} {message}`）产出 phase 空 + percent None。
/// 非下载行（git 进度、普通输出）返回 None。
fn parse_progress_row(text: &str) -> Option<DownloadProgress> {
    let text = text.trim_end();
    // 状态符（✔︎ 可能带 VS15 变体选择符）+ 其后空白
    let first = text.chars().next()?;
    if !STATUS_CHARS.contains(first) && !is_completion_row(text) {
        return None;
    }
    let rest = &text[first.len_utf8()..];
    let rest = rest.strip_prefix('\u{fe0e}').unwrap_or(rest);
    let rest = rest.trim_start();

    // 尾部尺寸对：无（在途未报尺寸）→ 整段是 message
    let (message_bar, phase, fetched_s, total_s) = match split_tail_sizes(rest) {
        Some(v) => v,
        None => (
            rest.to_string(),
            String::new(),
            String::new(),
            String::new(),
        ),
    };
    if !fetched_s.is_empty() {
        // 尺寸形状校验：不合法（git 进度等混入）→ 非下载行
        if !is_size_token(&fetched_s) || !is_size_token(&total_s) {
            return None;
        }
    }
    // message：剥尾部 `#` 进度条与空白
    let message = message_bar
        .trim_end_matches(['#', ' '])
        .trim_start()
        .to_string();
    // `Bottle Manifest` 是 20-30KB 元数据快闪下载，进度对包行是噪声（其 ✔︎ 完成行
    // 照常走 line 路径点亮在途跑马）——跳过 progress 事件，避免与同名 Bottle 行互踩
    if message.starts_with("Bottle Manifest ") {
        return None;
    }
    let fetched = parse_size(&fetched_s);
    let total = parse_size(&total_s);
    let percent = match (fetched, total) {
        (Some(f), Some(t)) if t > 0 => Some(f as f64 / t as f64 * 100.0),
        _ => None,
    };
    let name = extract_name(&message).unwrap_or(message);
    Some(DownloadProgress {
        name,
        percent,
        fetched,
        total,
        phase,
    })
}

/// 从尾部拆 `{message+bar} {phase} {fetched}/{total}`：以最后一个 `/` 分尺寸对，
/// 向左逐词取 fetched 与 phase。无 `/` 返回 None。
fn split_tail_sizes(rest: &str) -> Option<(String, String, String, String)> {
    let slash = rest.rfind('/')?;
    let total = rest[slash + 1..].trim().to_string();
    let before = rest[..slash].trim_end();
    // fetched：`/` 左侧最后一个词
    let (head, fetched) = before.rsplit_once(' ')?;
    let fetched = fetched.trim().to_string();
    if fetched.is_empty() {
        return None;
    }
    // phase：fetched 左侧最后一个词；没有则整体是 phase（无 message）
    let head = head.trim_end();
    let (message_bar, phase) = match head.rsplit_once(' ') {
        Some((m, p)) => (m.to_string(), p.trim().to_string()),
        None => (String::new(), head.to_string()),
    };
    Some((message_bar, phase, fetched, total))
}

/// 尺寸 token 合法性：`29.0MB` / `457.3MB` / `30.9KB` / `-------`（未知总量）
fn is_size_token(s: &str) -> bool {
    s == "-------" || parse_size(s).is_some()
}

/// `457.3MB` → 457_300_000（1000 进制，brew Formatter 同款）；兼容二进制单位；其余 None
fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let value: f64 = s[..split].parse().ok()?;
    let mult = match s[split..].trim() {
        "B" => 1.0,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "KiB" => 1024.0,
        "MiB" => 1_048_576.0,
        "GiB" => 1_073_741_824.0,
        _ => return None,
    };
    Some((value * mult) as u64)
}

/// `Bottle llvm (…)` / `Cask firefox (…)` / `Formula node (…)` → 包名（name 段，
/// 可能 tap 全限定名，前端归一化）；其余对象（`JSON API …` / `Resource …`）返回 None。
fn extract_name(message: &str) -> Option<String> {
    let rest = message
        .strip_prefix("Bottle ")
        .or_else(|| message.strip_prefix("Cask "))
        .or_else(|| message.strip_prefix("Formula "))?;
    rest.split_whitespace().next().map(str::to_string)
}

/// progress 事件变化检测（节流）：brew 20fps 重绘，行文本每帧变（已下载字节数），
/// 但 UI 只需整数百分比 / 阶段 / 尺寸初知级别的变化。以 name 为键缓存上次载荷。
#[derive(Default)]
struct ProgressTracker {
    last: HashMap<String, DownloadProgress>,
}

impl ProgressTracker {
    fn new() -> Self {
        Self::default()
    }

    /// 行文本 → 变化才产出（未变化 / 非下载行返回 None）
    fn observe(&mut self, text: &str) -> Option<DownloadProgress> {
        let p = parse_progress_row(text)?;
        let floor_pct = |v: &Option<f64>| v.map(|x| x.floor() as i64);
        let changed = self
            .last
            .get(&p.name)
            .map(|prev| {
                prev.phase != p.phase
                    || floor_pct(&prev.percent) != floor_pct(&p.percent)
                    || prev.total != p.total
            })
            .unwrap_or(true);
        if changed {
            self.last.insert(p.name.clone(), p.clone());
            Some(p)
        } else {
            None
        }
    }
}

// ============================================================================
// 后台元数据刷新
// ============================================================================

/// api 元数据最大年龄（对齐 brew auto-update 默认 24h 节律）
const METADATA_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// 后台 `brew update` 超时上限（网络挂死防 BREW_RUNNING 永久占用）
const METADATA_REFRESH_TIMEOUT: Duration = Duration::from_secs(120);
/// 失败重试冷却：完成事件驱动前端重拉会立刻再调 `brew_status`，mtime 未变（上次 update 失败）时
/// 无冷却将形成 spawn → 失败 → brew-run-done → 重拉 → 再 spawn 的无限环。
/// 成功路径不受影响（mtime 已被触碰刷新，实测 `Already up-to-date` 也触碰）。
const REFRESH_RETRY_COOLDOWN: Duration = Duration::from_secs(10 * 60);
/// 上次刷新发起时刻（进程内）
static LAST_REFRESH_ATTEMPT: LazyLock<Mutex<Option<Instant>>> = LazyLock::new(|| Mutex::new(None));

/// 是否处于失败重试冷却窗口内
fn refresh_in_cooldown() -> bool {
    LAST_REFRESH_ATTEMPT
        .lock()
        .unwrap()
        .map(|t| t.elapsed() < REFRESH_RETRY_COOLDOWN)
        .unwrap_or(false)
}

/// 记账一次刷新发起（真正占位成功后调用）
fn note_refresh_attempt() {
    *LAST_REFRESH_ATTEMPT.lock().unwrap() = Some(Instant::now());
}

/// api 元数据 mtime → 是否陈旧（None = 从未 update，视为陈旧；时钟异常 elapsed Err 也强制刷新）。
fn metadata_stale_since(mtime: Option<SystemTime>) -> bool {
    mtime
        .map(|t| {
            t.elapsed()
                .map(|age| age > METADATA_MAX_AGE)
                .unwrap_or(true)
        })
        .unwrap_or(true)
}

/// 探测 api 元数据最新 mtime：brew 6 起 `internal/packages.<arch>.jws.json`（arch 随系统后缀变化），
/// brew 4/5 为根目录 `formula.jws.json`，取所有候选中的最新值。
fn api_metadata_mtime(api_dir: &Path) -> Option<SystemTime> {
    let mut newest = std::fs::metadata(api_dir.join("formula.jws.json"))
        .and_then(|m| m.modified())
        .ok();
    if let Ok(entries) = std::fs::read_dir(api_dir.join("internal")) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("packages.") && name.ends_with(".jws.json") {
                if let Ok(t) = entry.metadata().and_then(|m| m.modified()) {
                    newest = Some(newest.map_or(t, |n: SystemTime| n.max(t)));
                }
            }
        }
    }
    newest
}

/// 元数据陈旧则后台 spawn `brew update`。返回 true = 有刷新在途（本次发起或已在进行）。
/// 复用 RunGuard：占 BREW_RUNNING（brew_run_state 可查、brew_run 拒并发），
/// Drop 时 emit `brew-run-done` → 前端统一重拉拿到新元数据，无需新增事件。
fn spawn_metadata_refresh(app: &AppHandle, brew: &'static str, path: &str) -> bool {
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return false;
    }
    let api_dir = Path::new(&home).join("Library/Caches/Homebrew/api");
    if !metadata_stale_since(api_metadata_mtime(&api_dir)) {
        return false;
    }
    // 冷却判定（记账在成功占位之后：并发竞争失败不消耗冷却窗口）
    if refresh_in_cooldown() {
        return false;
    }
    let Some(guard) = RunGuard::try_acquire(app.clone(), "update") else {
        return true; // 已有 brew 操作（含刷新）进行中
    };
    note_refresh_attempt();
    let path = path.to_string();
    tokio::spawn(async move {
        guard.set_step("update");
        let _ = tokio::time::timeout(
            METADATA_REFRESH_TIMEOUT,
            brew_command(brew, &path)
                .arg("update")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await;
        // guard Drop → BREW_RUNNING 清空 + emit brew-run-done → 前端重拉
    });
    true
}

/// 解析 brew outdated --json=v2 输出 → name → (installed, current) 映射。
/// 第三方 tap formula 的 name 是全限定名（如 `user/tap/pkg`），归一化为短名（`pkg`），
/// 与 `brew info --installed` 的 name 字段一致。
fn parse_outdated(json: &str) -> HashMap<String, (String, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return HashMap::new();
    };
    let mut result = HashMap::new();
    for section in ["formulae", "casks"] {
        let Some(arr) = v.get(section).and_then(|v| v.as_array()) else {
            continue;
        };
        for item in arr {
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let installed = item
                .get("installed_versions")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let current = item
                .get("current_version")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            // 归一化：`user/tap/pkg` → `pkg`（核心 formula/cask 无 `/` 不受影响）
            let short = name.rsplit('/').next().unwrap_or(name);
            result.insert(short.to_string(), (installed, current));
        }
    }
    result
}

/// 解析 brew info --json=v2 → name → PackageSummary（版本 + 描述）。
/// formulae 段用 "name" + "versions.stable"，casks 段用 "token" + "version"。
fn parse_summaries(json: &str, is_cask: bool) -> HashMap<String, PackageSummary> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return HashMap::new();
    };
    let section = if is_cask { "casks" } else { "formulae" };
    let name_field = if is_cask { "token" } else { "name" };
    let mut result = HashMap::new();
    if let Some(arr) = v.get(section).and_then(|v| v.as_array()) {
        for item in arr {
            let name = item
                .get(name_field)
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let version = if is_cask {
                item.get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string()
            } else {
                item.get("versions")
                    .and_then(|v| v.get("stable"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string()
            };
            let desc = item
                .get("desc")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            result.insert(
                name.to_string(),
                PackageSummary {
                    name: name.to_string(),
                    version,
                    desc,
                },
            );
        }
    }
    result
}

/// 解析 `brew info --json=v2 --installed` → 已安装包列表（formula 在前、cask 在后，各自按名排序）。
/// formulae 段读 `installed[0].version`（已安装版本），casks 段读 `installed`（字符串）。
fn parse_installed(json: &str) -> Vec<RawPackage> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return vec![];
    };
    let mut formulae = vec![];
    let mut casks = vec![];

    if let Some(arr) = v.get("formulae").and_then(|v| v.as_array()) {
        for item in arr {
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let version = item
                .get("installed")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.get("version"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            formulae.push(RawPackage {
                name: name.to_string(),
                kind: "formula".into(),
                desc: item
                    .get("desc")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                version,
            });
        }
    }

    if let Some(arr) = v.get("casks").and_then(|v| v.as_array()) {
        for item in arr {
            let name = item
                .get("token")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            casks.push(RawPackage {
                name: name.to_string(),
                kind: "cask".into(),
                desc: item
                    .get("desc")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                version: item
                    .get("installed")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
            });
        }
    }

    formulae.sort_by(|a, b| a.name.cmp(&b.name));
    casks.sort_by(|a, b| a.name.cmp(&b.name));
    formulae.extend(casks);
    formulae
}

/// 批量拉取包摘要（brew info --json=v2 读本地缓存，不联网）。
async fn fetch_summaries(
    brew: &str,
    path: &str,
    names: &[String],
    is_cask: bool,
) -> HashMap<String, PackageSummary> {
    if names.is_empty() {
        return HashMap::new();
    }
    let mut args: Vec<String> = vec!["info".into(), "--json=v2".into()];
    if is_cask {
        args.push("--cask".into());
    }
    args.extend(names.iter().cloned());
    let owned: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    brew_command(brew, path)
        .args(&owned)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
        .map(|o| parse_summaries(&String::from_utf8_lossy(&o.stdout), is_cask))
        .unwrap_or_default()
}

/// 获取 Homebrew 版本号（如 "4.4.0"，已去 "Homebrew " 前缀）。
async fn brew_version(brew: &str, path: &str) -> String {
    brew_command(brew, path)
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .trim_start_matches("Homebrew ")
                .to_string()
        })
        .unwrap_or_default()
}

// ============================================================================
// 命令
// ============================================================================

#[tauri::command]
pub async fn brew_status(app: AppHandle) -> Result<BrewStatus, String> {
    let brew = brew_path().ok_or_else(|| "未找到 Homebrew（请先安装 brew）".to_string())?;
    let path = ensure_brew_path();

    // 并发：版本号 + 全部已安装包（名称/描述/已安装版本，一次取 formulae+casks）+ 过期检测
    let (version, installed, outdated) = tokio::join!(
        brew_version(brew, &path),
        async {
            brew_command(brew, &path)
                .args(["info", "--json=v2", "--installed"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output()
                .await
                .map(|o| parse_installed(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or_default()
        },
        async {
            brew_command(brew, &path)
                .args(["outdated", "--json=v2"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output()
                .await
                .map(|o| parse_outdated(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or_default()
        },
    );

    // 组装包列表（parse_installed 已按 formula→cask、各自名称排序）
    let mut packages = Vec::with_capacity(installed.len());
    for pkg in installed {
        let new_version = outdated
            .get(&pkg.name)
            .map(|(_, cur)| cur.clone())
            .unwrap_or_default();
        packages.push(InstalledPackage {
            name: pkg.name,
            kind: pkg.kind,
            desc: pkg.desc,
            version: pkg.version,
            new_version,
        });
    }

    let has_update = !outdated.is_empty();
    // 元数据陈旧则后台刷新（不阻塞本次返回，完成经 brew-run-done 驱动前端重拉）
    let refreshing = spawn_metadata_refresh(&app, brew, &path);

    Ok(BrewStatus {
        version,
        packages,
        has_update,
        refreshing,
    })
}

#[tauri::command]
pub async fn brew_services() -> Result<Vec<BrewService>, String> {
    let brew = brew_path().ok_or_else(|| "未找到 Homebrew".to_string())?;
    let path = ensure_brew_path();

    let output = brew_command(brew, &path)
        .args(["services", "list"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
        .map_err(|e| e.to_string())?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut services = vec![];
    for line in stdout.lines().skip(1) {
        // 格式: name status user
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        services.push(BrewService {
            name: parts[0].to_string(),
            status: parts.get(1).unwrap_or(&"unknown").to_string(),
        });
    }
    Ok(services)
}

#[tauri::command]
pub async fn brew_info(name: String) -> Result<BrewInfo, String> {
    let brew = brew_path().ok_or_else(|| "未找到 Homebrew".to_string())?;
    let path = ensure_brew_path();

    // 并发：依赖名 + 反向依赖名 + 目标详情（JSON，含 desc）
    let (deps_out, uses_out, info_out) = tokio::join!(
        brew_command(brew, &path)
            .args(["deps", &name])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output(),
        brew_command(brew, &path)
            .args(["uses", "--installed", &name])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output(),
        brew_command(brew, &path)
            .args(["info", "--json=v2", &name])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output(),
    );

    // 依赖名列表
    let dep_names: Vec<String> = deps_out
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();

    // 反向依赖名列表
    let use_names: Vec<String> = uses_out
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();

    // desc：从 JSON 解析（formulae + casks 双段查找，自动检测包类型）
    let desc = info_out
        .map(|o| {
            let json = String::from_utf8_lossy(&o.stdout);
            parse_summaries(&json, false)
                .get(&name)
                .map(|s| s.desc.clone())
                .unwrap_or_else(|| {
                    parse_summaries(&json, true)
                        .get(&name)
                        .map(|s| s.desc.clone())
                        .unwrap_or_default()
                })
        })
        .unwrap_or_default();

    // 并发 enrich 依赖 + 被依赖的版本和描述
    let all_names: Vec<String> = dep_names.iter().chain(use_names.iter()).cloned().collect();
    let summaries = fetch_summaries(brew, &path, &all_names, false).await;

    let deps: Vec<PackageSummary> = dep_names
        .iter()
        .map(|n| {
            summaries.get(n).cloned().unwrap_or(PackageSummary {
                name: n.clone(),
                version: String::new(),
                desc: String::new(),
            })
        })
        .collect();
    let uses: Vec<PackageSummary> = use_names
        .iter()
        .map(|n| {
            summaries.get(n).cloned().unwrap_or(PackageSummary {
                name: n.clone(),
                version: String::new(),
                desc: String::new(),
            })
        })
        .collect();

    Ok(BrewInfo { desc, deps, uses })
}

#[tauri::command]
pub async fn brew_run_state() -> Result<Option<BrewRunState>, String> {
    Ok(BREW_RUNNING.lock().unwrap().clone())
}

#[tauri::command]
pub async fn brew_run(
    app: AppHandle,
    operation: String,
    target: Option<String>,
    on_event: Channel<BrewEvent>,
) -> Result<(), String> {
    let brew = brew_path().ok_or_else(|| "未找到 Homebrew".to_string())?;
    let path = ensure_brew_path();

    // 每步操作：(label, args) — args 用 owned String 以支持动态 target
    let steps: Vec<(&str, Vec<String>)> = match operation.as_str() {
        "update_upgrade" => vec![
            ("update", vec!["update".into()]),
            ("upgrade", vec!["upgrade".into()]),
            ("cleanup", vec!["cleanup".into()]),
            ("autoremove", vec!["autoremove".into()]),
        ],
        "uninstall" => {
            let name = target.ok_or("卸载需要包名")?;
            vec![
                ("uninstall", vec!["uninstall".into(), name]),
                ("autoremove", vec!["autoremove".into()]),
            ]
        }
        "autoremove" => vec![("autoremove", vec!["autoremove".into()])],
        "services_start" => {
            let name = target.ok_or("启动服务需要包名")?;
            vec![(
                "services start",
                vec!["services".into(), "start".into(), name],
            )]
        }
        "services_stop" => {
            let name = target.ok_or("停止服务需要包名")?;
            vec![(
                "services stop",
                vec!["services".into(), "stop".into(), name],
            )]
        }
        "services_restart" => {
            let name = target.ok_or("重启服务需要包名")?;
            vec![(
                "services restart",
                vec!["services".into(), "restart".into(), name],
            )]
        }
        _ => return Err(format!("未知操作: {operation}")),
    };

    // RAII guard：占用全局运行态，Drop 时自动清理 + emit brew-run-done。
    // 防并发：已有操作进行中则拒绝（窗口隐藏重开后前端不能再触发第二个）。
    let Some(guard) = RunGuard::try_acquire(app, &operation) else {
        return Err("已有 Homebrew 操作正在运行".to_string());
    };

    for (label, args) in &steps {
        guard.set_step(label);
        let _ = on_event.send(BrewEvent {
            kind: "step",
            text: label.to_string(),
            progress: None,
        });
        let owned_args: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let success = run_brew_step(brew, &path, &owned_args, &on_event).await?;
        if !success {
            let _ = on_event.send(BrewEvent {
                kind: "error",
                text: format!("brew {label} 失败"),
                progress: None,
            });
            return Err(format!("brew {label} 失败"));
        }
    }

    let _ = on_event.send(BrewEvent {
        kind: "done",
        text: "完成".to_string(),
        progress: None,
    });
    Ok(())
    // guard drops → BREW_RUNNING 清空 + emit brew-run-done
}

/// 流式执行单个 brew 子命令，stdout + stderr 逐行经 Channel 回传。
/// 优先 PTY（brew 输出原生下载进度块 → progress 事件带百分比）；pty 分配失败
/// 回退管道捕获（仅完成行、无百分比，语义同旧实现）。
async fn run_brew_step(
    brew: &str,
    path: &str,
    args: &[&str],
    on_event: &Channel<BrewEvent>,
) -> Result<bool, String> {
    match Pty::new() {
        Ok(pty) => run_brew_step_pty(brew, path, args, on_event, pty).await,
        Err(_) => run_brew_step_piped(brew, path, args, on_event).await,
    }
}

/// PTY 执行：brew 以为自己在终端里 → 下载队列渲染进度块（20fps 原地重绘），
/// `TerminalAssembler` 重组为 line 事件 + progress 事件。
async fn run_brew_step_pty(
    brew: &str,
    path: &str,
    args: &[&str],
    on_event: &Channel<BrewEvent>,
    pty: Pty,
) -> Result<bool, String> {
    let Pty { master, slave } = pty;
    // 父进程持有 slave 直到排空完成（Darwin 在最后一个从端关闭时丢弃未读字节）：
    // 按值持有到函数末尾，仅给子进程 dup 副本
    let slave_out = slave
        .try_clone()
        .map_err(|e| format!("pty 从端复制失败: {e}"))?;
    let slave_err = slave
        .try_clone()
        .map_err(|e| format!("pty 从端复制失败: {e}"))?;
    let mut child = brew_command(brew, path)
        .args(args)
        // GUI 进程无 TERM：brew 及其 shell 出去的工具（curl/git）据此判定终端能力
        .env("TERM", "xterm-256color")
        .stdin(Stdio::null())
        .stdout(Stdio::from(slave_out))
        .stderr(Stdio::from(slave_err))
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("启动 brew 失败: {e}"))?;

    // reader：阻塞轮询 master（poll 200ms + exited 静默判定），字节经无界 mpsc 转发
    let exited = Arc::new(AtomicBool::new(false));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let reader = {
        let exited = Arc::clone(&exited);
        tokio::task::spawn_blocking(move || pty_read_loop(master, exited, tx))
    };

    // 消费任务：字节 → assembler → 事件。进度先于行事件下发（同 chunk 内完成行
    // 终帧 progress 置百分比、随后 ✔︎ line 撤条目，先置后撤不残留）
    let consumer = {
        let channel = on_event.clone();
        let mut assembler = TerminalAssembler::new();
        let mut tracker = ProgressTracker::new();
        tokio::spawn(async move {
            while let Some(bytes) = rx.recv().await {
                let (committed, revised) = assembler.consume(&bytes);
                for text in revised {
                    if let Some(p) = tracker.observe(&text) {
                        let _ = channel.send(BrewEvent {
                            kind: "progress",
                            text: text.clone(),
                            progress: Some(p),
                        });
                    }
                    // 多行下载块里 ✔︎/✘ 完成行覆写块内既有行、永不换行落定——
                    // 补发 line 事件维持前端完成行解析（单行块路径已由换行提交天然
                    // 覆盖，去重防重复）
                    if is_completion_row(&text) && !committed.contains(&text) {
                        let _ = channel.send(BrewEvent {
                            kind: "line",
                            text,
                            progress: None,
                        });
                    }
                }
                for line in committed {
                    let _ = channel.send(BrewEvent {
                        kind: "line",
                        text: line,
                        progress: None,
                    });
                }
            }
            // 流结束：无换行的尾行落定为 line（如最后一行恰未带 \n）
            if let Some(line) = assembler.flush() {
                let _ = channel.send(BrewEvent {
                    kind: "line",
                    text: line,
                    progress: None,
                });
            }
        })
    };

    // wait 子进程 → 置 exited（错误路径由 guard 语义覆盖：本函数返回即 drop child
    // / slave / master，kill_on_drop 回收子进程、reader 静默或 EIO 退出）→ 等双方收尾
    let status = child.wait().await.map_err(|e| e.to_string())?;
    exited.store(true, Ordering::Release);
    let _ = reader.await;
    let _ = consumer.await;
    Ok(status.success())
}

/// 管道执行（pty 不可用时的回退）：stdout + stderr 逐行回传，无进度块。
async fn run_brew_step_piped(
    brew: &str,
    path: &str,
    args: &[&str],
    on_event: &Channel<BrewEvent>,
) -> Result<bool, String> {
    let mut child = brew_command(brew, path)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("启动 brew 失败: {e}"))?;

    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    // mpsc 合流 stdout + stderr（两 reader task 各持一份 tx clone）
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    let tx1 = tx.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = tx1.send(line);
        }
    });

    let tx2 = tx.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = tx2.send(line);
        }
    });

    drop(tx);

    // 逐行转发（reader task 结束 = 管道 EOF = 子进程已退出）
    while let Some(line) = rx.recv().await {
        let _ = on_event.send(BrewEvent {
            kind: "line",
            text: line,
            progress: None,
        });
    }

    let status = child.wait().await.map_err(|e| e.to_string())?;
    Ok(status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── parse_outdated ──

    #[test]
    fn parse_outdated_formula_and_cask() {
        let json = r#"{
            "formulae": [
                {"name": "git", "installed_versions": "2.40.0", "current_version": "2.43.0"},
                {"name": "curl", "installed_versions": "8.4.0", "current_version": "8.5.0"}
            ],
            "casks": [
                {"name": "firefox", "installed_versions": "120.0", "current_version": "121.0"}
            ]
        }"#;
        let map = parse_outdated(json);
        assert_eq!(map.get("git").unwrap(), &("2.40.0".into(), "2.43.0".into()));
        assert_eq!(map.get("curl").unwrap(), &("8.4.0".into(), "8.5.0".into()));
        assert_eq!(
            map.get("firefox").unwrap(),
            &("120.0".into(), "121.0".into())
        );
    }

    #[test]
    fn parse_outdated_empty_json() {
        let map = parse_outdated(r#"{"formulae":[],"casks":[]}"#);
        assert!(map.is_empty());
    }

    #[test]
    fn parse_outdated_invalid_json() {
        assert!(parse_outdated("not json").is_empty());
    }

    #[test]
    fn parse_outdated_skips_empty_name() {
        let json =
            r#"{"formulae":[{"name":"","installed_versions":"1.0","current_version":"2.0"}]}"#;
        assert!(parse_outdated(json).is_empty());
    }

    #[test]
    fn parse_outdated_normalizes_tap_full_name() {
        // 第三方 tap formula 的 name 是全限定名（user/tap/pkg），应归一化为短名
        let json = r#"{
            "formulae": [
                {"name": "anomalyco/tap/opencode", "installed_versions": "1.18.15", "current_version": "1.18.16"}
            ]
        }"#;
        let map = parse_outdated(json);
        assert_eq!(
            map.get("opencode").unwrap(),
            &("1.18.15".into(), "1.18.16".into())
        );
        // 全限定名不应残留在 map 中
        assert!(map.get("anomalyco/tap/opencode").is_none());
    }

    // ── parse_summaries ──

    #[test]
    fn parse_summaries_formula() {
        let json = r#"{
            "formulae": [
                {"name": "git", "desc": "Distributed version control", "versions": {"stable": "2.43.0"}},
                {"name": "curl", "desc": "Get a file from HTTP", "versions": {"stable": "8.5.0"}}
            ]
        }"#;
        let map = parse_summaries(json, false);
        let git = map.get("git").unwrap();
        assert_eq!(git.version, "2.43.0");
        assert_eq!(git.desc, "Distributed version control");
    }

    #[test]
    fn parse_summaries_cask_uses_token_and_version() {
        let json = r#"{
            "casks": [
                {"token": "firefox", "desc": "Web browser", "version": "121.0"}
            ]
        }"#;
        let map = parse_summaries(json, true);
        let ff = map.get("firefox").unwrap();
        assert_eq!(ff.version, "121.0");
        assert_eq!(ff.desc, "Web browser");
    }

    #[test]
    fn parse_summaries_missing_desc_defaults_empty() {
        let json = r#"{"formulae":[{"name":"foo","versions":{"stable":"1.0"}}]}"#;
        let map = parse_summaries(json, false);
        assert_eq!(map.get("foo").unwrap().desc, "");
    }

    #[test]
    fn parse_summaries_empty_name_skipped() {
        let json = r#"{"formulae":[{"name":"","desc":"x","versions":{"stable":"1.0"}}]}"#;
        let map = parse_summaries(json, false);
        assert!(map.is_empty());
    }

    // ── parse_installed ──

    #[test]
    fn parse_installed_formula_and_cask() {
        let json = r#"{
            "formulae": [
                {"name": "git", "desc": "Distributed VCS", "versions": {"stable": "2.43.0"}, "installed": [{"version": "2.40.0"}]},
                {"name": "curl", "desc": "Get a file from HTTP", "versions": {"stable": "8.5.0"}, "installed": [{"version": "8.5.0"}]}
            ],
            "casks": [
                {"token": "firefox", "desc": "Web browser", "version": "121.0", "installed": "120.0"}
            ]
        }"#;
        let pkgs = parse_installed(json);
        assert_eq!(pkgs.len(), 3);
        // formulae 在前、各自按名排序
        assert_eq!(pkgs[0].name, "curl");
        assert_eq!(pkgs[0].kind, "formula");
        assert_eq!(pkgs[0].version, "8.5.0");
        assert_eq!(pkgs[1].name, "git");
        assert_eq!(pkgs[1].version, "2.40.0");
        assert_eq!(pkgs[1].desc, "Distributed VCS");
        // casks 在后
        assert_eq!(pkgs[2].name, "firefox");
        assert_eq!(pkgs[2].kind, "cask");
        assert_eq!(pkgs[2].version, "120.0");
    }

    #[test]
    fn parse_installed_empty_json() {
        assert!(parse_installed(r#"{"formulae":[],"casks":[]}"#).is_empty());
    }

    #[test]
    fn parse_installed_invalid_json() {
        assert!(parse_installed("not json").is_empty());
    }

    #[test]
    fn parse_installed_missing_installed_defaults_empty() {
        let json = r#"{"formulae":[{"name":"foo","desc":"x"}]}"#;
        let pkgs = parse_installed(json);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].version, "");
    }

    #[test]
    fn parse_installed_cask_null_installed() {
        // 部分旧版 Homebrew cask 的 installed 字段可能为 null
        let json = r#"{"casks":[{"token":"firefox","desc":"Web browser","installed":null}]}"#;
        let pkgs = parse_installed(json);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].version, "");
    }

    // ── metadata_stale_since ──

    #[test]
    fn metadata_stale_since_none_is_stale() {
        // 从未 update（无 api 缓存）→ 需要刷新
        assert!(metadata_stale_since(None));
    }

    #[test]
    fn metadata_stale_since_recent_is_fresh() {
        let now = SystemTime::now();
        assert!(!metadata_stale_since(Some(now)));
        assert!(!metadata_stale_since(
            now.checked_sub(Duration::from_secs(3600))
        ));
    }

    #[test]
    fn metadata_stale_since_old_is_stale() {
        let now = SystemTime::now();
        assert!(metadata_stale_since(
            now.checked_sub(Duration::from_secs(24 * 3600 + 60))
        ));
    }

    #[test]
    fn metadata_stale_since_future_is_stale() {
        // 时钟异常（mtime 在未来，elapsed Err）→ 强制刷新防节流卡死
        let now = SystemTime::now();
        assert!(metadata_stale_since(
            now.checked_add(Duration::from_secs(3600))
        ));
    }

    // ── 刷新失败冷却（防 done→重拉→再 spawn 无限环）──

    #[test]
    fn refresh_cooldown_blocks_rapid_retry() {
        *LAST_REFRESH_ATTEMPT.lock().unwrap() = None;
        // 从未发起 → 放行
        assert!(!refresh_in_cooldown());
        note_refresh_attempt();
        // 刚发起 → 冷却内拦截
        assert!(refresh_in_cooldown());
        // 冷却过期 → 放行
        *LAST_REFRESH_ATTEMPT.lock().unwrap() =
            Some(Instant::now() - REFRESH_RETRY_COOLDOWN - Duration::from_secs(1));
        assert!(!refresh_in_cooldown());
        *LAST_REFRESH_ATTEMPT.lock().unwrap() = None; // 清零防影响其他测试
    }

    // ── BREW_RUNNING 并发防互斥 ──

    #[test]
    fn try_set_running_rejects_concurrent() {
        // 清零（其余测试均为纯 JSON 解析，不触碰 BREW_RUNNING，无竞态）
        *BREW_RUNNING.lock().unwrap() = None;

        assert!(try_set_running("update_upgrade"));
        // 第二次占用应被拒绝
        assert!(!try_set_running("uninstall"));

        let state = take_running().unwrap();
        assert_eq!(state.operation, "update_upgrade");
        assert_eq!(state.step, "");

        // take 后恢复空闲
        assert!(BREW_RUNNING.lock().unwrap().is_none());
        // 空闲后可再次占用
        assert!(try_set_running("services_start"));
        take_running();
    }

    // ── PTY 分配 ──

    #[test]
    fn pty_allocation_succeeds_with_nonzero_winsize() {
        use std::os::fd::AsRawFd;
        let pty = Pty::new().expect("openpty 应成功（macOS 桌面环境 pty 池充足）");
        // winsize 非零的回归防线：0×0 会让 brew 抑制进度行渲染（曾以 script 命令复现——
        // script 在无控制终端环境下建的 pty 尺寸 0×0，brew 完全不画待下载行）
        let Pty { master, .. } = pty;
        let mut ws = libc::winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: ws 为栈上有效出参
        let rc = unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCGWINSZ, &mut ws) };
        assert_eq!(rc, 0, "TIOCGWINSZ 应成功");
        assert_eq!((ws.ws_col, ws.ws_row), (120, 40), "winsize 必须显式非零");
    }

    /// 端到端：真实子进程接到 pty 从端 → reader 循环读取 → 子进程退出 + 静默后
    /// reader 收敛 → 重组产出预期行。验证 openpty / dup / spawn / reader 退出条件全链路。
    #[test]
    fn pty_end_to_end_with_real_child() {
        let pty = Pty::new().expect("openpty 应成功");
        let Pty { master, slave } = pty;
        let slave_out = slave.try_clone().unwrap();
        let slave_err = slave.try_clone().unwrap();
        // 模拟 brew 的输出形态：普通行 → \r 原地重绘进度行（无换行）→ 覆写为完成行 + 提交
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(
                "printf 'one\\ntwo\\n'; printf '\\rspin ## 40%%\\033[K'; \
                 sleep 0.2; printf '\\rdone\\033[K\\n'",
            )
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::from(slave_out))
            .stderr(std::process::Stdio::from(slave_err))
            .spawn()
            .unwrap();

        let exited = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let reader_exited = Arc::clone(&exited);
        let reader = std::thread::spawn(move || pty_read_loop(master, reader_exited, tx));

        let status = child.wait().unwrap();
        exited.store(true, Ordering::Release);
        // reader 应在退出 + 静默期后收敛返回（父进程持有从端，无 EOF 可依赖）
        reader.join().expect("reader 应正常收敛");

        let mut asm = TerminalAssembler::new();
        let mut committed = vec![];
        while let Some(bytes) = rx.blocking_recv() {
            let (c, _) = asm.consume(&bytes);
            committed.extend(c);
        }
        assert!(status.success());
        // "spin" 行被 "done" 原地覆写后经 \n 提交；中间重绘不落定
        assert_eq!(committed, vec!["one", "two", "done"]);
    }

    // ── take_decodable（跨 chunk UTF-8 边界）──

    #[test]
    fn take_decodable_complete_input() {
        let mut buf = b"abc\r\n".to_vec();
        assert_eq!(take_decodable(&mut buf), "abc\r\n");
        assert!(buf.is_empty());
    }

    #[test]
    fn take_decodable_holds_incomplete_multibyte_tail() {
        // "🍺" = F0 9F 8D BA；前 3 字节到达，尾巴留待下个 chunk
        let mut buf = b"a\xF0\x9F\x8D".to_vec();
        assert_eq!(take_decodable(&mut buf), "a");
        assert_eq!(buf, b"\xF0\x9F\x8D".to_vec());
        buf.extend_from_slice(b"\xBA");
        assert_eq!(take_decodable(&mut buf), "\u{1F37A}");
    }

    #[test]
    fn take_decodable_drops_invalid_byte_without_stalling() {
        let mut buf = b"ok\xFFnext".to_vec();
        assert_eq!(take_decodable(&mut buf), "ok");
        // 非法字节被丢弃，后续可继续解码
        assert_eq!(take_decodable(&mut buf), "next");
    }

    // ── TerminalAssembler ──

    #[test]
    fn assembler_plain_lines_commit() {
        let mut asm = TerminalAssembler::new();
        let (committed, revised) = asm.consume(b"line1\nline2\n");
        assert_eq!(committed, vec!["line1", "line2"]);
        // 触碰集含首次绘制（同一 chunk 内提交的行也在此——下载块首行经 \n 提交仍需
        // 产出进度事件）；非下载行解析失败即无事件
        assert_eq!(revised, vec!["line1", "line2"]);
    }

    #[test]
    fn assembler_strips_sgr_and_private_sequences() {
        let mut asm = TerminalAssembler::new();
        let (committed, _) = asm.consume(b"\x1b[34m==>\x1b[0m \x1b[1mUpgrading git\x1b[0m\n");
        assert_eq!(committed, vec!["==> Upgrading git"]);
    }

    #[test]
    fn assembler_single_row_block_never_commits() {
        // 单行进度块：\r 重绘 + ESC[K + ESC[0G，永不换行 → 只产 revised
        let mut asm = TerminalAssembler::new();
        let (c1, r1) = asm.consume(b"\r\x1b[34m\xe2\xa0\x8b\x1b[0m Bottle llvm (1.0)\x1b[K\x1b[0G");
        assert!(c1.is_empty());
        assert_eq!(r1, vec!["\u{280b} Bottle llvm (1.0)"]);
        let (c2, r2) =
            asm.consume(b"\r\x1b[34m\xe2\xa0\x99\x1b[0m Bottle llvm (1.0)  ##\x1b[K\x1b[0G");
        assert!(c2.is_empty());
        assert_eq!(r2, vec!["\u{2819} Bottle llvm (1.0)  ##"]);
    }

    #[test]
    fn assembler_multi_row_block_commits_first_row_and_rewinds() {
        // 多行块：行间 \n、末行无换行，帧尾 ESC[<n>F 回卷
        let mut asm = TerminalAssembler::new();
        let (committed, revised) = asm.consume(
            b"\r\xe2\xa0\x8b Manifest llvm (1.0)\x1b[K\n\r\xe2\xa0\x8b Bottle llvm (1.0)\x1b[K\x1b[1F",
        );
        // 块首行经 \n 提交（前端按前缀不匹配忽略）；末行进 current
        assert_eq!(committed, vec!["\u{280b} Manifest llvm (1.0)"]);
        assert_eq!(revised.len(), 2);
        // 下一帧：回卷状态下的 \n 步降（不提交），块内行被覆写
        let (committed2, revised2) =
            asm.consume(b"\r\xe2\x9c\x94 Manifest llvm (1.0) done\x1b[K\n");
        assert!(committed2.is_empty(), "块中 \\n 是步降不是提交");
        assert!(revised2.contains(&"\u{2714} Manifest llvm (1.0) done".to_string()));
    }

    #[test]
    fn assembler_completion_row_overwrites_window_row_without_commit() {
        // 真实捕获帧 2：✔︎ 完成行覆写块内既有行（row_cursor=1），\n 步降、永不提交
        let mut asm = TerminalAssembler::new();
        asm.consume(b"\r\xe2\xa0\x8b Manifest llvm (1.0)\x1b[K\n\r\xe2\xa0\x8b Bottle llvm (1.0)\x1b[K\x1b[1F");
        let (committed, revised) = asm.consume(
            b"\r\xe2\x9c\x94\xef\xb8\x8e Manifest llvm (1.0)   Verified  3.0KB/ 3.0KB\x1b[K\n\x1b[K\r\xe2\xa0\x8b Bottle llvm (1.0)\x1b[K\x1b[0G",
        );
        assert!(
            committed.is_empty(),
            "完成行在多行块内覆写既有行，不经 \\n 落定"
        );
        assert!(revised.contains(
            &"\u{2714}\u{fe0e} Manifest llvm (1.0)   Verified  3.0KB/ 3.0KB".to_string()
        ));
    }

    #[test]
    fn assembler_erase_line_truncates_at_column() {
        let mut asm = TerminalAssembler::new();
        // 写 4 字符，\r 回列 0，写 2 字符覆盖前 2，ESC[K 截断尾部残余
        let (_, revised) = asm.consume(b"abcd\rab\x1b[K");
        assert_eq!(revised, vec!["ab"]);
    }

    #[test]
    fn assembler_escape_sequence_split_across_chunks() {
        // SGR 序列被 chunk 边界切断：ESC 在上一 chunk 尾，续 chunk 完成序列后
        // 内容仍续写在同一行（终端语义：无 \r 不回列）
        let mut asm = TerminalAssembler::new();
        let (c1, r1) = asm.consume(b"ok\x1b");
        assert!(c1.is_empty());
        assert_eq!(r1, vec!["ok"]);
        let (c2, revised) = asm.consume(b"[34m red\x1b[0m\n");
        assert_eq!(c2, vec!["ok red"]);
        assert_eq!(revised, vec!["ok red"]);
    }

    #[test]
    fn assembler_flush_settles_trailing_row_without_newline() {
        let mut asm = TerminalAssembler::new();
        // 尾行无换行：流结束前滞留在 current
        let (committed, revised) = asm.consume(b"tail without newline");
        assert!(committed.is_empty());
        assert_eq!(revised, vec!["tail without newline"]);
        // 流结束：落定为行
        assert_eq!(asm.flush(), Some("tail without newline".to_string()));
        assert_eq!(asm.flush(), None);
        // 收尾后 current 已重置，后续不会串行
        let (c, _) = asm.consume(b"next\n");
        assert_eq!(c, vec!["next"]);
    }

    #[test]
    fn assembler_flush_empty_current_returns_none() {
        let mut asm = TerminalAssembler::new();
        asm.consume(b"done\n");
        assert_eq!(asm.flush(), None);
    }

    // ── parse_progress_row / parse_size ──

    #[test]
    fn parse_progress_row_downloading_with_bar() {
        // 真实捕获帧（ANSI 剥离后）
        let row = "\u{281a} Bottle llvm (23.1.7_1)          ####                                                      Downloading  29.0MB/457.3MB";
        let p = parse_progress_row(row).unwrap();
        assert_eq!(p.name, "llvm");
        assert_eq!(p.phase, "Downloading");
        assert_eq!(p.fetched, Some(29_000_000));
        assert_eq!(p.total, Some(457_300_000));
        let pct = p.percent.unwrap();
        assert!((6.0..7.0).contains(&pct), "percent 应约 6.3，实际 {pct}");
    }

    #[test]
    fn parse_progress_row_unknown_total_is_indeterminate() {
        let row = "\u{280b} Cask firefox (121.0)   Downloading  1.2MB/-------";
        let p = parse_progress_row(row).unwrap();
        assert_eq!(p.name, "firefox");
        assert_eq!(p.phase, "Downloading");
        assert_eq!(p.fetched, Some(1_200_000));
        assert_eq!(p.total, None);
        assert_eq!(p.percent, None);
    }

    #[test]
    fn parse_progress_row_skips_manifest_rows() {
        // Bottle Manifest 是元数据快闪下载：不产 progress 事件（完成行照常走 line 路径）
        let row = "\u{280b} Bottle Manifest llvm (23.1.7_1)                                                           Verifying    30.9KB/-------";
        assert!(parse_progress_row(row).is_none());
        let done = "\u{2714}\u{fe0e} Bottle Manifest llvm (23.1.7_1)   Verified  30.9KB/ 30.9KB";
        assert!(parse_progress_row(done).is_none());
    }

    #[test]
    fn parse_progress_row_spinner_only_row() {
        // 在途但尚未报尺寸（块尾行常见形态）
        let p = parse_progress_row("\u{280b} Bottle llvm (23.1.7_1)").unwrap();
        assert_eq!(p.name, "llvm");
        assert_eq!(p.phase, "");
        assert_eq!(p.percent, None);
    }

    #[test]
    fn parse_progress_row_completion_row_with_vs15() {
        let row = "\u{2714}\u{fe0e} Bottle llvm (23.1.7_1)                                                                    Downloaded  457.3MB/457.3MB";
        let p = parse_progress_row(row).unwrap();
        assert_eq!(p.name, "llvm");
        assert_eq!(p.phase, "Downloaded");
        assert_eq!(p.percent, Some(100.0));
    }

    #[test]
    fn parse_progress_row_cask_and_tap_qualified_formula() {
        let cask =
            parse_progress_row("\u{280b} Cask firefox (121.0)   ##   Downloading  1.2MB/ 50.0MB")
                .unwrap();
        assert_eq!(cask.name, "firefox");
        assert_eq!(cask.percent, Some(2.4));
        let formula = parse_progress_row(
            "\u{280b} Formula user/tap/node (22.11.0)   ##   Downloading  5.0MB/ 10.0MB",
        )
        .unwrap();
        assert_eq!(formula.name, "user/tap/node");
        assert_eq!(formula.percent, Some(50.0));
    }

    #[test]
    fn parse_progress_row_non_download_lines_rejected() {
        assert!(parse_progress_row("==> Fetching llvm from homebrew/core").is_none());
        assert!(parse_progress_row("🍺  /opt/homebrew/Cellar/llvm/23.1: 1 file").is_none());
        // git 进度行（Tty 回车重绘，非 brew 下载块）
        assert!(parse_progress_row("Receiving objects:  45% (123/273), 1.2 MiB").is_none());
        assert!(parse_progress_row("Resolving deltas:  12% (5/41)").is_none());
    }

    #[test]
    fn parse_progress_row_non_package_object_falls_back_to_message() {
        // JSON API 元数据下载（brew update）：非包对象，name 取消息原文（前端按名不匹配列表行）
        let p = parse_progress_row(
            "\u{280b} JSON API packages.arm64.jws.json  ##  Downloading  1.0MB/ 4.0MB",
        )
        .unwrap();
        assert_eq!(p.name, "JSON API packages.arm64.jws.json");
        assert_eq!(p.percent, Some(25.0));
    }

    #[test]
    fn parse_size_units() {
        assert_eq!(parse_size("457.3MB"), Some(457_300_000));
        assert_eq!(parse_size("30.9KB"), Some(30_900));
        assert_eq!(parse_size("  1.2B "), Some(1));
        assert_eq!(parse_size("2.0GiB"), Some(2_147_483_648));
        assert_eq!(parse_size("-------"), None);
        assert_eq!(parse_size("45%"), None);
    }

    #[test]
    fn is_completion_row_detects_checkmark_prefix() {
        assert!(is_completion_row("\u{2714}\u{fe0e} Bottle git (1.0)"));
        assert!(is_completion_row("\u{2718} Bottle git (1.0)"));
        assert!(!is_completion_row("\u{280b} Bottle git (1.0)"));
        assert!(!is_completion_row("==> Upgrading git"));
    }

    // ── ProgressTracker（事件节流）──

    #[test]
    fn tracker_emits_only_on_meaningful_change() {
        let mut tracker = ProgressTracker::new();
        // 首见 → 发
        let row = "\u{281a} Bottle llvm (1.0)   ##   Downloading  29.0MB/457.3MB";
        assert!(tracker.observe(row).is_some());
        // 同文本重绘（spinner 字符变化亦然）→ 不发
        let same = "\u{281e} Bottle llvm (1.0)   ##   Downloading  29.0MB/457.3MB";
        assert!(tracker.observe(same).is_none());
        // 整数百分比推进（29.0 → 33.6MB ≈ 7%）→ 发
        let next = "\u{281a} Bottle llvm (1.0)   ##   Downloading  33.6MB/457.3MB";
        assert!(tracker.observe(next).is_some());
        // 同百分比内的小数推进（33.6 → 34.0MB，floor 仍 7）→ 不发
        let sub_percent = "\u{281a} Bottle llvm (1.0)   ##   Downloading  34.0MB/457.3MB";
        assert!(tracker.observe(sub_percent).is_none());
        // 阶段变化 → 发
        let phase = "\u{281a} Bottle llvm (1.0)   Verifying  457.3MB/457.3MB";
        assert!(tracker.observe(phase).is_some());
        // 非下载行 → None
        assert!(tracker.observe("==> Upgrading llvm").is_none());
    }

    // ── 真实捕获字节流 → 行 + 进度事件（端到端协议测试）──

    /// 真实 `brew fetch llvm` TTY 捕获的帧序列（120×40 pty，去 OPOST）：
    /// 标题行 → 两行下载块（manifest + bottle）→ manifest ✔︎ 覆写 → 单行重绘 →
    /// 进度条帧 → 尾帧 ✔︎ 提交 + 终端恢复序列。
    fn real_frame_sequence() -> Vec<Vec<u8>> {
        vec![
            b"\x1b[34m==>\x1b[0m \x1b[1mFetching llvm from homebrew/core\x1b[0m\n\x1b[?25l\x1b[?7s\x1b[?7l".to_vec(),
            b"\x1b[?2026h\x1b[?2026l".to_vec(),
            b"\x1b[?2026h\r\x1b[34m\xe2\xa0\x8b\x1b[0m Bottle Manifest llvm (23.1.7_1)                                                           Verifying    30.9KB/-------\x1b[K\n\r\x1b[34m\xe2\xa0\x8b\x1b[0m Bottle llvm (23.1.7_1)\x1b[K\x1b[1F\x1b[?2026l".to_vec(),
            b"\x1b[?2026h\r\x1b[32m\xe2\x9c\x94\xef\xb8\x8e\x1b[0m Bottle Manifest llvm (23.1.7_1)                                                           Verified     30.9KB/ 30.9KB\x1b[K\n\x1b[K\r\x1b[34m\xe2\xa0\x8b\x1b[0m Bottle llvm (23.1.7_1)\x1b[K\x1b[0G\x1b[?2026l".to_vec(),
            b"\x1b[?2026h\r\x1b[34m\xe2\xa0\x8b\x1b[0m Bottle llvm (23.1.7_1)\x1b[K\x1b[0G\x1b[?2026l".to_vec(),
            b"\x1b[?2026h\r\x1b[34m\xe2\xa0\x9a\x1b[0m Bottle llvm (23.1.7_1)          ####                                                      Downloading  29.0MB/457.3MB\x1b[K\x1b[0G\x1b[?2026l".to_vec(),
            b"\x1b[?2026h\r\x1b[34m\xe2\xa0\x9a\x1b[0m Bottle llvm (23.1.7_1)          ##########                                                Downloading  82.0MB/457.3MB\x1b[K\x1b[0G\x1b[?2026l".to_vec(),
            b"\x1b[?2026h\r\x1b[32m\xe2\x9c\x94\xef\xb8\x8e\x1b[0m Bottle llvm (23.1.7_1)                                                                    Downloaded  457.3MB/457.3MB\x1b[K\n\x1b[K\x1b[?7h\x1b[?7r\x1b[?25h".to_vec(),
        ]
    }

    /// 模拟 run_brew_step_pty 消费任务的完整事件流（progress + line）
    #[test]
    fn real_capture_stream_yields_lines_and_progress_events() {
        let mut asm = TerminalAssembler::new();
        let mut tracker = ProgressTracker::new();
        let mut events: Vec<(&'static str, String)> = vec![];
        for chunk in real_frame_sequence() {
            let (committed, revised) = asm.consume(&chunk);
            for text in revised {
                if let Some(p) = tracker.observe(&text) {
                    events.push(("progress", p.name.clone()));
                }
                if is_completion_row(&text) && !committed.contains(&text) {
                    events.push(("line", text.clone()));
                }
            }
            for line in committed {
                events.push(("line", line));
            }
        }

        // 行事件：标题、块首行（manifest spinner，前端按前缀忽略）、尾帧 ✔︎ 提交
        let lines: Vec<&str> = events
            .iter()
            .filter(|(k, _)| *k == "line")
            .map(|(_, t)| t.as_str())
            .collect();
        assert!(lines.contains(&"==> Fetching llvm from homebrew/core"));
        assert!(lines
            .iter()
            .any(|l| l.starts_with('\u{280b}') && l.contains("Bottle Manifest llvm")));
        // 尾帧 ✔︎ 完成行经 \n 提交为 line（单行块路径）+ 帧 2 的 ✔︎ manifest 覆写补发 line
        assert!(lines
            .iter()
            .any(|l| l.starts_with('\u{2714}') && l.contains("Bottle Manifest llvm")));
        assert!(lines
            .iter()
            .any(|l| l.starts_with('\u{2714}') && l.contains("Downloaded  457.3MB/457.3MB")));

        // 进度事件：llvm 的（无尺寸首见 → 6% → 18% → 100%），节流后无同值重复
        // （manifest 行按设计跳过，否则与 Bottle 行同名互踩逐帧透传）
        let progress: Vec<&str> = events
            .iter()
            .filter(|(k, _)| *k == "progress")
            .map(|(_, t)| t.as_str())
            .collect();
        assert!(progress.iter().all(|n| *n == "llvm"));
        assert_eq!(
            progress.len(),
            4,
            "应为首见+两次推进+完成各一次，实际 {progress:?}"
        );
    }
}
