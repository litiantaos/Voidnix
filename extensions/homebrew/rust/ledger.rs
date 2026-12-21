//! 终端可每秒重绘数十次。进度按包合并，视图只取最新一帧，切走页面无需排队或重放。
use super::manager::BrewEvent;
use std::collections::HashMap;

#[derive(Clone, Default, uniffi::Record)]
pub struct BrewItemState {
    pub done: bool,
    pub percent: Option<f64>,
}
#[derive(Clone, Default, uniffi::Record)]
pub struct BrewProgress {
    pub step: String,
    pub items: HashMap<String, BrewItemState>,
    pub percent: Option<u32>,
    pub completed: bool,
    pub error: Option<String>,
}
#[derive(Default)]
pub struct Ledger {
    pub frame: BrewProgress,
    downloads: HashMap<String, (u64, u64)>,
    fetched: u128,
    total: u128,
}

fn short(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or_default()
}
fn completed(line: &str) -> Option<&str> {
    let tail = line.strip_prefix('\u{1f37a}')?.trim_start();
    if let Some((_, p)) = tail.split_once("/Cellar/") {
        return p.split('/').next();
    }
    tail.split_whitespace().next().map(short)
}
fn upgrading(line: &str, mut visit: impl FnMut(&str)) {
    if let Some(tail) = line.strip_prefix("==> Fetching downloads for: ") {
        for part in tail.split(',').flat_map(|v| v.split(" and ")) {
            let n = part.trim().trim_start_matches("and ");
            if !n.is_empty() {
                visit(short(n))
            }
        }
        return;
    }
    let name = if let Some(tail) = line.strip_prefix('\u{2714}') {
        let mut tokens = tail.trim_start_matches('\u{fe0e}').split_whitespace();
        if !matches!(tokens.next(), Some("Bottle" | "Cask" | "Formula")) {
            return;
        }
        let mut name = tokens.next();
        if name == Some("Manifest") {
            name = tokens.next()
        }
        if !tokens.next().is_some_and(|v| v.starts_with('(')) {
            return;
        }
        name
    } else if let Some(tail) = line.strip_prefix("==> Pouring ") {
        tail.split_once("--").map(|(n, _)| n)
    } else if let Some(tail) = line.strip_prefix("==> Downloading ") {
        tail.split_once("/blobs/").map(|(n, _)| n)
    } else if let Some(tail) = line.strip_prefix("==> Upgrading ") {
        tail.trim_start_matches("Cask ")
            .split_whitespace()
            .next()
            .filter(|s| !s.as_bytes()[0].is_ascii_digit())
    } else {
        line.strip_prefix("==> Installing Cask ")
            .and_then(|tail| tail.split_whitespace().next())
    };
    if let Some(name) = name {
        visit(short(name))
    }
}

impl Ledger {
    fn finish_download(&mut self, name: &str) {
        if let Some((n, t)) = self.downloads.remove(name) {
            self.fetched += n as u128;
            self.total += t as u128;
        }
        if let Some(row) = self.frame.items.get_mut(name) {
            row.percent = None
        }
    }
    fn aggregate(&self) -> Option<u32> {
        if self.downloads.is_empty() {
            return None;
        }
        let (mut f, mut t) = (self.fetched, self.total);
        for (n, total) in self.downloads.values() {
            f += *n as u128;
            t += *total as u128
        }
        (t > 0).then(|| ((100 * f / t).min(100)) as u32)
    }
    pub fn accept(&mut self, event: BrewEvent) -> bool {
        match event.kind {
            "step" => {
                self.frame.step = event.text;
                self.downloads.clear();
                self.fetched = 0;
                self.total = 0;
                self.frame.items.retain(|_, s| s.done);
            }
            "progress" => {
                let Some(p) = event.progress else {
                    return false;
                };
                let name = short(&p.name);
                if self.frame.items.get(name).is_some_and(|r| r.done) {
                    return false;
                }
                if self.frame.step == "upgrade" {
                    self.frame.items.entry(name.to_owned()).or_default().percent =
                        p.percent.map(|x| x.clamp(0., 100.));
                }
                if let (Some(n), Some(t)) = (p.fetched, p.total) {
                    if t > 0 {
                        self.downloads.insert(name.to_owned(), (n.min(t), t));
                    }
                }
            }
            "line" if self.frame.step == "upgrade" => {
                if let Some(name) = completed(&event.text) {
                    self.finish_download(name);
                    self.frame.items.entry(name.into()).or_default().done = true;
                } else {
                    let mut changed = false;
                    upgrading(&event.text, |name| {
                        changed = true;
                        self.finish_download(name);
                        self.frame.items.entry(name.to_owned()).or_default();
                    });
                    if !changed {
                        return false;
                    }
                }
            }
            _ => return false,
        }
        self.frame.percent = self.aggregate();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cellar_or_qualified_name() {
        assert_eq!(
            completed("\u{1f37a}  /opt/homebrew/Cellar/llvm/20.0: ..."),
            Some("llvm")
        );
        assert_eq!(completed("\u{1f37a}  user/tap/pkg 1 -> 2"), Some("pkg"));
        assert_eq!(
            completed("\u{1f37a}  firefox was successfully upgraded!"),
            Some("firefox")
        );
        assert_eq!(completed("==> Updating"), None);
    }
    #[test]
    fn multi_download_and_pre_queue_formats() {
        let mut found = Vec::new();
        for s in [
            "==> Fetching downloads for: a, tap/b and c",
            "✔︎ Bottle Manifest llvm (3)",
            "✔ Cask chromium (1)",
            "==> Pouring llvm--18.0",
            "==> Downloading https://localhost/v2/a/blobs/hash",
            "==> Upgrading Cask firefox",
            "==> Upgrading 3 outdated packages:",
            "==> Installing Cask chromium",
        ] {
            upgrading(s, |n| found.push(n.to_owned()));
        }
        assert_eq!(
            found,
            ["a", "b", "c", "llvm", "chromium", "llvm", "a", "firefox", "chromium"]
        );
    }
    #[test]
    fn completed_bytes_stay_in_denominator_until_stage_changes() {
        let mut ledger = Ledger::default();
        ledger.downloads.insert("large".into(), (90, 90));
        ledger.downloads.insert("small".into(), (5, 10));
        assert_eq!(ledger.aggregate(), Some(95));
        ledger.finish_download("large");
        assert_eq!(ledger.aggregate(), Some(95));
        ledger.finish_download("small");
        assert_eq!(ledger.aggregate(), None);
        ledger.accept(BrewEvent {
            kind: "step",
            text: "cleanup".into(),
            progress: None,
        });
        assert_eq!((ledger.fetched, ledger.total), (0, 0));
    }
}
