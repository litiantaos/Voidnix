/// 一次 mdfind 拉文件扫描目录下被打开过的文件元数据（path → (use_count, last_used)）。
/// 返回 None = 子进程失败/超时，调用方保留旧快照。
fn query_file_usage(tcc_allowed: bool) -> Option<HashMap<String, (u32, Option<String>)>> {
    let mut command = std::process::Command::new("mdfind");
    command.arg("kMDItemUseCount > 0");
    command.arg("-attr").arg("kMDItemUseCount");
    command.arg("-attr").arg("kMDItemLastUsedDate");

    let mut dirs = Vec::new();
    if let Some(home) = dirs::home_dir() {
        for dir in scan_dir_names(tcc_allowed) {
            let path = home.join(dir);
            if path.exists() {
                dirs.push(path);
            }
        }
    }
    // 没有任何可扫描目录时不带 -onlyin 会退化成全盘 mdfind（文件索引本身为空），
    // 直接返回空 usage。
    if dirs.is_empty() {
        return Some(HashMap::new());
    }
    for dir in dirs {
        command.arg("-onlyin").arg(dir);
    }

    let output = super::mdfind::run(command, std::time::Duration::from_secs(10))?;
    Some(parse_file_usage_output(&output))
}

/// 解析 mdfind -attr 输出为 path → (use_count, last_used) 映射。
/// 格式同 app_discovery：路径行 + 缩进属性行，空行分隔条目。
fn parse_file_usage_output(output: &str) -> HashMap<String, (u32, Option<String>)> {
    let mut map = HashMap::new();
    let mut current_path = String::new();
    let mut current_use_count: u32 = 0;
    let mut current_last_used: Option<String> = None;

    macro_rules! flush {
        () => {
            if !current_path.is_empty() {
                if current_use_count > 0 || current_last_used.is_some() {
                    map.insert(
                        std::mem::take(&mut current_path),
                        (current_use_count, current_last_used.take()),
                    );
                } else {
                    current_path.clear();
                }
            }
        };
    }

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush!();
            continue;
        }
        if trimmed.starts_with('/') {
            flush!();
            let parts: Vec<&str> = trimmed.split("   ").collect();
            current_path = parts
                .first()
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            for part in &parts[1..] {
                parse_usage_attr(part.trim(), &mut current_use_count, &mut current_last_used);
            }
        } else {
            parse_usage_attr(trimmed, &mut current_use_count, &mut current_last_used);
        }
    }
    flush!();
    map
}

fn parse_usage_attr(part: &str, use_count: &mut u32, last_used: &mut Option<String>) {
    if let Some(val) = part.strip_prefix("kMDItemUseCount = ") {
        *use_count = val.trim().parse().unwrap_or(0);
    } else if let Some(val) = part.strip_prefix("kMDItemLastUsedDate = ") {
        let cleaned = val.trim().trim_matches('"');
        if !cleaned.is_empty() && cleaned != "(null)" {
            *last_used = Some(cleaned.to_string());
        }
    }
}

/// 解析 Spotlight 日期字符串为 epoch hours（Howard Hinnant days-from-civil 算法）。
/// 输入格式 "2024-01-15 12:30:00 +0000"；精度到小时，用于 recency 分桶足够。
fn parse_spotlight_hours(s: &str) -> Option<i64> {
    let s = s.trim_matches('"');
    let mut parts = s.split_whitespace();
    let date = parts.next()?;
    let time = parts.next()?;

    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let m: i64 = dp.next()?.parse().ok()?;
    let d: i64 = dp.next()?.parse().ok()?;

    let h: i64 = time.split(':').next()?.parse().ok().unwrap_or(0);

    // days-from-civil（1970-01-01 = day 0）
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let m_adj = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * m_adj + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;

    Some(days * 24 + h)
}
