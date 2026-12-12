//! 语音朗读：macOS 自带 `say` CLI 驱动。
//!
//! tokio::process + oneshot 取消通道；朗读生命周期 = 进程生命周期。
//! speak_text 持锁贯穿「取消旧朗读 → spawn 新进程 → 注册取消信号」临界区，
//! 从根上消除并发覆盖导致的孤儿进程；select! 等进程退出或取消信号，无手摇轮询。
//!
//! 语音选择：`say -v '?'` 输出因 macOS 版本 / 已下载语音包而异（如 macOS 26 无
//! Ting-Ting/Amelie，中文为 Tingting，且本地化语音名带 ` (语言（地区）)` 括号后缀，
//! 如 `Tingting (中文（中国大陆）)`）。经典语音按剥后缀的规范名匹配，`say -v` 仍传
//! 完整展示名（裸 `Eddy` 无法消歧 Eddy 家族的多语言变体）。故运行时查询一次已安装
//! 语音，按「经典语音 → 主方言 → 任意同语种」优先级选取，跨机器自适应；全无则省略
//! -v 走系统默认。

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Mutex;

use tokio::process::Command;
use tokio::sync::{oneshot, OnceCell};

use crate::runtime::lock_or_recover;

/// 当前朗读的取消信号（None = 无朗读）。speak_text 临界区内 take + send 取消旧朗读。
static CANCEL_TX: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);

/// 取消当前朗读：取出发送端并发送信号（send 同步非阻塞，不持锁跨 await）。
fn cancel_current() {
    if let Some(tx) = lock_or_recover(&CANCEL_TX).take() {
        let _ = tx.send(());
    }
}

/// 已安装语音索引：规范名 → 完整展示名 + (lang, 展示名) 有序列表。
struct VoiceIndex {
    /// 规范名（剥本地化括号后缀）→ 完整展示名（say -v 参数用展示名：括号后缀
    /// 消歧 Eddy / Flo 等多语言同名语音的语言变体）。
    by_name: HashMap<String, String>,
    /// (lang, 展示名)，保持 `say -v ?` 列表顺序——任意同语种兜底遍历确定性。
    dialects: Vec<(String, String)>,
}

static VOICES: OnceCell<VoiceIndex> = OnceCell::const_new();

/// 经典语音优先序（质量稳定，随系统预装或可下载）。macOS 26 上中文为 Tingting（无连字符）。
/// zh 链不含 Sinji：粤语（zh_HK）读简体文本是粤音，宁走主方言回退（zh_CN 神经语音）。
const PREFERRED: &[(&str, &[&str])] = &[
    ("zh", &["Tingting", "Meijia"]),
    ("en", &["Samantha", "Alex"]),
    ("ja", &["Kyoko"]),
    ("ko", &["Yuna"]),
    ("fr", &["Thomas", "Jacques"]),
    ("de", &["Anna", "Markus"]),
    ("es", &["Paulina", "Monica"]),
    ("ru", &["Milena", "Yuri"]),
    ("pt", &["Luciana", "Felipe"]),
    ("it", &["Alice", "Luca"]),
    ("th", &["Kanya"]),
    ("hi", &["Rishi"]),
    ("ar", &["Maged", "Tarik"]),
    ("vi", &["Minh"]),
];

/// 各语种主方言（简体中文 / 美式英文 等），经典语音缺失时回退取主方言首个。
const PRIMARY_DIALECT: &[(&str, &str)] = &[
    ("zh", "zh_CN"),
    ("en", "en_US"),
    ("ja", "ja_JP"),
    ("ko", "ko_KR"),
    ("fr", "fr_FR"),
    ("de", "de_DE"),
    ("es", "es_MX"),
    ("ru", "ru_RU"),
    ("pt", "pt_BR"),
    ("it", "it_IT"),
    ("th", "th_TH"),
    ("hi", "hi_IN"),
    ("ar", "ar_SA"),
    ("vi", "vi_VN"),
];

/// 解析 `say -v '?'` 输出为 (voice_name, lang_code) 列表。
/// 行格式：`VoiceName<spaces>langCode  # 示例`；langCode 锚点形如 en_US / zh_CN。
fn parse_voices(stdout: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let Some(idx) = find_lang_code(line) else {
            continue;
        };
        let name = line[..idx].trim().to_string();
        let lang = line[idx..]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string();
        if !name.is_empty() && !lang.is_empty() {
            out.push((name, lang));
        }
    }
    out
}

/// 定位行内 lang code 起始下标（小写 2-3 + _ + 大写 2-3，前置空白）。
fn find_lang_code(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = 1;
    while i < b.len() {
        if !b[i - 1].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // 小写段
        let mut j = i;
        while j < b.len() && b[j].is_ascii_lowercase() {
            j += 1;
        }
        if j <= i || j >= b.len() || b[j] != b'_' {
            i += 1;
            continue;
        }
        // 大写段
        let mut k = j + 1;
        while k < b.len() && b[k].is_ascii_uppercase() {
            k += 1;
        }
        if k > j + 1 && (k == b.len() || b[k].is_ascii_whitespace()) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn load_voices() -> VoiceIndex {
    // std::process::Command（同步）：仅经 spawn_blocking 在阻塞线程池调用，不占 async worker
    let parsed = std::process::Command::new("say")
        .arg("-v")
        .arg("?")
        .output()
        .ok()
        .map(|out| parse_voices(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default();
    index_voices(parsed)
}

/// 首次调用经 spawn_blocking 查询 say -v ?（避免 async 路径同步阻塞）；后续纯内存。
async fn voices() -> &'static VoiceIndex {
    VOICES
        .get_or_init(|| async {
            tokio::task::spawn_blocking(load_voices)
                .await
                .unwrap_or_else(|_| load_voices())
        })
        .await
}

/// 剥离展示名尾部的本地化括号后缀（"Tingting (中文（中国大陆）)" → "Tingting"），
/// 供经典语音按规范名匹配；非尾部括号组 / 空前缀不剥离。
fn canonical_name(display: &str) -> &str {
    let Some(open) = display.rfind('(') else {
        return display;
    };
    let Some(close) = display[open..].find(')') else {
        return display;
    };
    let close = open + close;
    if close + 1 == display.len() && !display[..open].trim().is_empty() {
        display[..open].trim()
    } else {
        display
    }
}

/// 由 (展示名, lang) 列表构建索引。纯函数，可测。
fn index_voices(parsed: Vec<(String, String)>) -> VoiceIndex {
    let mut by_name: HashMap<String, String> = HashMap::new();
    let mut dialects = Vec::new();
    for (display, lang) in parsed {
        by_name
            .entry(canonical_name(&display).to_string())
            .or_insert(display.clone());
        dialects.push((lang, display));
    }
    VoiceIndex { by_name, dialects }
}

/// 选音查找（纯函数，可测）：经典 → 主方言 → 任意同语种（列表序）；全无则 None。
fn pick_voice_from(idx: &VoiceIndex, lang: &str) -> Option<String> {
    if let Some((_, prefs)) = PREFERRED.iter().find(|(l, _)| *l == lang).copied() {
        for name in prefs {
            if let Some(display) = idx.by_name.get(*name) {
                return Some(display.clone());
            }
        }
    }
    if let Some(dialect) = PRIMARY_DIALECT
        .iter()
        .find(|(l, _)| *l == lang)
        .map(|(_, d)| *d)
    {
        if let Some((_, display)) = idx.dialects.iter().find(|(l, _)| l == dialect) {
            return Some(display.clone());
        }
    }
    // 任意同语种前缀（zh_* / en_* …），按列表序首个——确定性
    idx.dialects
        .iter()
        .find(|(l, _)| l.starts_with(lang))
        .map(|(_, display)| display.clone())
}

/// 按 lang（zh/en/ja/...）选 say -v 语音名：经典 → 主方言 → 任意同语种；全无则 None。
async fn pick_voice(lang: &str) -> Option<String> {
    pick_voice_from(voices().await, lang)
}

/// 朗读文本。异步：读完 / 被新朗读取代 / stop_speech 时 resolve。
/// text 经 arg 直传（无 shell 注入）；lang 为语种码，映射 say -v 语音。
///
/// 临界区（持锁）= 取消旧朗读 + spawn 新进程 + 注册取消信号，三步原子，
/// 从根上消除并发 speak 互相覆盖导致孤儿进程的竞态。
#[tauri::command]
pub async fn speak_text(text: String, lang: String) -> Result<(), String> {
    // 锁外选语音（首次经 spawn_blocking 查 say -v ?，不阻塞锁竞争者）
    let voice = pick_voice(&lang).await;

    // 临界区：cancel + spawn + 注册取消信号（fork+exec 微秒级，短暂持锁可接受）
    let (mut child, cancel_rx) = {
        let mut g = lock_or_recover(&CANCEL_TX);
        // 取消旧朗读（take 旧 sender + send 信号，send 同步非阻塞）
        if let Some(tx) = g.take() {
            let _ = tx.send(());
        }
        let mut cmd = Command::new("say");
        if let Some(v) = voice {
            cmd.arg("-v").arg(v);
        }
        // `--` 分隔选项与正文：译文以 '-' 起始（负数 / 连字符词）时防被 say 当作选项
        cmd.arg("--")
            .arg(&text)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let child = cmd.spawn().map_err(|e| format!("say 启动失败: {e}"))?;
        let (tx, rx) = oneshot::channel::<()>();
        *g = Some(tx);
        (child, rx)
    };

    // 等进程自然结束或被取消（无轮询）
    tokio::select! {
        _ = child.wait() => Ok(()),
        _ = cancel_rx => {
            let _ = child.kill().await;
            Ok(())
        }
    }
}

/// 停止当前朗读：发送取消信号使进行中的 speak_text select 立即退出并 kill 子进程。
#[tauri::command]
pub fn stop_speech() {
    cancel_current();
}

#[cfg(test)]
mod tests {
    use super::{canonical_name, index_voices, parse_voices, pick_voice_from};

    #[test]
    fn parse_classic_and_localized_names() {
        let s = "Tingting               zh_CN    # 你好！我叫婷婷。\n\
                 Eddy (中文（中国大陆）)     zh_CN    # 你好！我叫Eddy。\n\
                 Samantha              en_US    # Hello! My name is Samantha.\n";
        let v = parse_voices(s);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0], ("Tingting".into(), "zh_CN".into()));
        assert_eq!(v[1], ("Eddy (中文（中国大陆）)".into(), "zh_CN".into()));
        assert_eq!(v[2], ("Samantha".into(), "en_US".into()));
    }

    #[test]
    fn parse_skips_lines_without_lang_code() {
        let s = "no lang here\nSamantha en_US # hi\n";
        let v = parse_voices(s);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].0, "Samantha");
    }

    #[test]
    fn parse_macos26_localized_names() {
        // macOS 26：本地化语音名带 (语言（地区）) 括号后缀，解析须保留完整展示名
        let s = "Tingting (中文（中国大陆）) zh_CN    # 你好！我叫婷婷。\n\
                 Kyoko (日语（日本）)      ja_JP    # こんにちは! 私の名前はKyokoです。\n\
                 Samantha (英语（美国）)   en_US    # Hello! My name is Samantha.\n";
        let v = parse_voices(s);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0], ("Tingting (中文（中国大陆）)".into(), "zh_CN".into()));
        assert_eq!(v[1], ("Kyoko (日语（日本）)".into(), "ja_JP".into()));
        assert_eq!(v[2], ("Samantha (英语（美国）)".into(), "en_US".into()));
    }

    #[test]
    fn canonical_name_strips_trailing_locale_parenthetical() {
        assert_eq!(canonical_name("Tingting (中文（中国大陆）)"), "Tingting");
        assert_eq!(canonical_name("Eddy (中文（台湾）)"), "Eddy");
        assert_eq!(canonical_name("Samantha (英语（美国）)"), "Samantha");
        assert_eq!(canonical_name("Meijia"), "Meijia");
        assert_eq!(canonical_name("Bad News"), "Bad News");
        // 非尾部括号组 / 空前缀不剥离
        assert_eq!(canonical_name("Foo (bar) Baz"), "Foo (bar) Baz");
        assert_eq!(canonical_name("()"), "()");
    }

    #[test]
    fn pick_resolves_classic_voices_on_macos26_localized_listing() {
        // 回归：macOS 26 列表本地化名带括号后缀，经典名精确匹配曾全部落空，
        // 落入主方言回退选中字典序最前者——en 是机械音 Albert、zh/ja/ko 是 Eddy 家族
        let idx = index_voices(vec![
            ("Albert".into(), "en_US".into()),
            ("Eddy (中文（中国大陆）)".into(), "zh_CN".into()),
            ("Eddy (日语（日本）)".into(), "ja_JP".into()),
            ("Eddy (韩语（韩国）)".into(), "ko_KR".into()),
            ("Kyoko (日语（日本）)".into(), "ja_JP".into()),
            ("Meijia (中文（台湾）)".into(), "zh_TW".into()),
            ("Samantha (英语（美国）)".into(), "en_US".into()),
            ("Tingting (中文（中国大陆）)".into(), "zh_CN".into()),
            ("Yuna (韩语（韩国）)".into(), "ko_KR".into()),
        ]);
        assert_eq!(
            pick_voice_from(&idx, "zh").as_deref(),
            Some("Tingting (中文（中国大陆）)")
        );
        assert_eq!(
            pick_voice_from(&idx, "en").as_deref(),
            Some("Samantha (英语（美国）)")
        );
        assert_eq!(
            pick_voice_from(&idx, "ja").as_deref(),
            Some("Kyoko (日语（日本）)")
        );
        assert_eq!(
            pick_voice_from(&idx, "ko").as_deref(),
            Some("Yuna (韩语（韩国）)")
        );
    }

    #[test]
    fn pick_mandarin_fallback_prefers_zh_cn_over_cantonese() {
        // 无经典中文语音时走主方言 zh_CN；Sinji（粤语 zh_HK）曾列 zh 经典链是粤音误读
        let idx = index_voices(vec![
            ("Eddy (中文（中国大陆）)".into(), "zh_CN".into()),
            ("Sinji (中文（香港）)".into(), "zh_HK".into()),
        ]);
        assert_eq!(
            pick_voice_from(&idx, "zh").as_deref(),
            Some("Eddy (中文（中国大陆）)")
        );
    }

    #[test]
    fn pick_any_prefix_fallback_follows_listing_order() {
        // 无经典、无主方言（en_US 缺席）：列表序首个 en_*（曾按 HashMap 迭代序随机取）
        let idx = index_voices(vec![
            ("Anna".into(), "de_DE".into()),
            ("Eddy (英语（英国）)".into(), "en_GB".into()),
            ("Eddy (英语（澳大利亚）)".into(), "en_AU".into()),
        ]);
        assert_eq!(
            pick_voice_from(&idx, "en").as_deref(),
            Some("Eddy (英语（英国）)")
        );
    }

    #[test]
    fn pick_bare_classic_names_still_match() {
        // 老版 macOS 裸名列表（无括号后缀）照常命中经典链
        let idx = index_voices(vec![
            ("Albert".into(), "en_US".into()),
            ("Samantha".into(), "en_US".into()),
            ("Tingting".into(), "zh_CN".into()),
        ]);
        assert_eq!(pick_voice_from(&idx, "zh").as_deref(), Some("Tingting"));
        assert_eq!(pick_voice_from(&idx, "en").as_deref(), Some("Samantha"));
    }
}
