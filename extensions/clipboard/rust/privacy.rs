/// M-cb1：已知密码管理器源 app 名（不区分大小写匹配）。
/// 这些 app 复制密码时未必设置 org.nspasteboard.ConcealedType marker，
/// 故按源 app 名兜底过滤，避免明文密码入库。
const PASSWORD_MANAGER_APPS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepassxc",
    "keepassx",
    "dashlane",
    "lastpass",
    "enpass",
    "keeper",
    "robiform",
    "nordpass",
];

/// 启发式判定：内容本身像 secret（赋值前缀 / PEM / 未知来源高熵 token）。
/// 保守策略——避免误伤正常代码/长串；长 base64 仅在 source 未知时收紧拦截。
fn looks_like_secret(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    // 明显赋值形式：password= / passwd= / pwd= / secret= / token= / api_key=
    let lower = trimmed.to_ascii_lowercase();
    for prefix in [
        "password:",
        "password=",
        "passwd:",
        "passwd=",
        "pwd:",
        "pwd=",
        "secret:",
        "secret=",
        "token:",
        "token=",
        "api_key:",
        "api_key=",
    ] {
        if lower.starts_with(prefix) && trimmed.len() > prefix.len() + 3 {
            return true;
        }
    }
    // 私钥 PEM 头
    trimmed.contains("-----BEGIN ") && trimmed.contains("PRIVATE KEY-----")
}

/// 未知来源下的高熵独立 token（无空白、40–200 长、base64/hex 字符集 + 大小写数字混合）。
/// 故意窄：有已知 source_app 时不启用，降低代码/长 ID 误杀。
fn looks_like_high_entropy_token(text: &str) -> bool {
    let t = text.trim();
    if t.len() < 40 || t.len() > 200 || t.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    if !t
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'))
    {
        return false;
    }
    let has_digit = t.chars().any(|c| c.is_ascii_digit());
    let has_lower = t.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = t.chars().any(|c| c.is_ascii_uppercase());
    has_digit && has_lower && has_upper
}

fn is_password_manager(app_name: &str) -> bool {
    let lower = app_name.to_ascii_lowercase();
    PASSWORD_MANAGER_APPS
        .iter()
        .any(|&name| lower == name || lower.contains(name))
}

fn should_drop_text(text: &str, source_app: &str) -> bool {
    if is_password_manager(source_app) || looks_like_secret(text) {
        return true;
    }
    // 仅 Unknown 来源启用高熵 token 拦截（有明确 app 名时信任 ConcealedType + app 列表）
    source_app == "Unknown" && looks_like_high_entropy_token(text)
}

/// 纯 emoji 判定（跳过入库，避免噪声）。
fn is_all_emoji(text: &str) -> bool {
    text.chars().all(|c| {
        let cp = c as u32;
        (0x1F300..=0x1FAFF).contains(&cp)
            || (0x2600..=0x27BF).contains(&cp)
            || (0x2300..=0x23FF).contains(&cp)
            || (0x25A0..=0x25FF).contains(&cp)
            || (0x2190..=0x21FF).contains(&cp)
            || (0x2B00..=0x2BFF).contains(&cp)
            || (0xFE00..=0xFE0F).contains(&cp)
    })
}
