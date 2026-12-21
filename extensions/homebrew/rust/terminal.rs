//! 只解释 Homebrew 会用到的终端控制序列。固定回卷窗口，不保留完整日志。
use std::collections::{HashMap, HashSet};

/// brew TTY 下载块的行级终端语义重组器（brewui `TerminalLineAssembler` 的语义子集，
/// 不做 SGR/OSC 渲染——只需纯文本行）。brew 的输出契约（`DownloadQueue#fetch` 重绘循环）：
/// - 单行进度块：`\r{行}ESC[K` 帧尾 `ESC[0G`，逐帧原地重绘、永不换行
/// - 多行块：行间 `\n`、末行无换行，帧尾 `ESC[<n>F` 回卷到块首逐帧重绘
/// - 完成行（✔︎/✘）单行块经 `\n` 提交落定；多行块里**覆写块内既有行、永不提交**
/// - 其余终端序列（SGR、同步更新 `ESC[?2026h/l`、光标显隐等）一律剥离
///
/// 产出两组事件：换行落定的行（前端既有完成行解析的输入）与本 chunk 触碰过的行文本
/// （进度提取输入；含首次绘制——进度条第一帧即有事件，无需等重绘）。
pub(super) struct TerminalAssembler {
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
const MAX_COLUMNS: usize = 4096;

impl TerminalAssembler {
    pub(super) fn new() -> Self {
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
    pub(super) fn consume(&mut self, bytes: &[u8]) -> (Vec<String>, Vec<String>) {
        self.undecoded.extend_from_slice(bytes);
        while !self.undecoded.is_empty() {
            let count = self.undecoded.len();
            for ch in take_decodable(&mut self.undecoded).chars() {
                self.consume_char(ch);
            }
            if self.undecoded.len() == count {
                break;
            }
        }
        let committed = std::mem::take(&mut self.committed);
        let revised = self.take_revised();
        (committed, revised)
    }

    /// 流结束时收尾：无换行的尾行经此落定（brewui `flush` 同款——「流结束本身就是
    /// 行的终止」）。空 current 返回 None；窗口内已提交行无需处理（终态已在位）。
    pub(super) fn flush(&mut self) -> Option<String> {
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
            EscParse::Csi(mut params) => {
                if ('\u{40}'..='\u{7e}').contains(&ch) {
                    self.apply_csi(&params, ch);
                } else if params.len() < 64 {
                    params.push(ch);
                    self.esc = EscParse::Csi(params);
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
                let target = self.row_cursor.saturating_add(n);
                if target <= self.rows.len() {
                    self.row_cursor = target;
                    if final_byte == 'F' {
                        self.column = 0;
                    }
                }
            }
            'B' => self.row_cursor = self.row_cursor.saturating_sub(n),
            'G' => self.column = (n - 1).min(MAX_COLUMNS),
            'C' => self.column = self.column.saturating_add(n).min(MAX_COLUMNS),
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
        if self.column >= MAX_COLUMNS {
            return;
        }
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
#[derive(Clone, PartialEq)]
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
pub(super) fn is_completion_row(text: &str) -> bool {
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
pub(super) struct ProgressTracker {
    last: HashMap<String, DownloadProgress>,
}

impl ProgressTracker {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// 行文本 → 变化才产出（未变化 / 非下载行返回 None）
    pub(super) fn observe(&mut self, text: &str) -> Option<DownloadProgress> {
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
            if self.last.len() >= 1024 {
                self.last.clear()
            }
            self.last.insert(p.name.clone(), p.clone());
            Some(p)
        } else {
            None
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_bytes_do_not_hide_a_later_row_or_grow_the_cursor() {
        let mut asm = TerminalAssembler::new();
        let (lines, _) = asm.consume(
            b"good\xffnext\n\x1b[18446744073709551615G\x1b[18446744073709551615C!\rbrew\n",
        );
        assert_eq!(lines, ["goodnext", "brew"]);
        asm.consume("x".repeat(MAX_COLUMNS + 1).as_bytes());
        assert_eq!(asm.flush().unwrap().len(), MAX_COLUMNS);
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
