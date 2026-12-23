//! 排障日志只接受固定事件和数值，绝不接收请求、响应或配置中的文本。
use super::server::Gateway;
use super::usage::now_ms;
use crate::runtime::{lock_or_recover, storage::append_private};
use std::fmt;

pub(super) const LOG_NAME: &str = "gateway.log";
const LOG_LIMIT: u64 = 512 * 1024;

pub(super) enum Event {
    MissingModel,
    UnknownModel,
    MissingEndpoint,
    ModelConflict,
    Network,
    Upstream {
        status: u16,
        quota: bool,
    },
    Retry {
        status: u16,
        round: u32,
        wait_secs: u64,
    },
    Forward(u16),
    TooLong,
    Replay(u16),
    Exhausted,
    IncompleteStream,
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingModel => f.write_str("route missing_model"),
            Self::UnknownModel => f.write_str("route unknown_model"),
            Self::MissingEndpoint => f.write_str("route missing_endpoint"),
            Self::ModelConflict => f.write_str("route model_conflict"),
            Self::Network => f.write_str("net"),
            Self::Upstream { status, quota } => write!(f, "upstream {status} quota={quota}"),
            Self::Retry {
                status,
                round,
                wait_secs,
            } => {
                write!(f, "retry {status} round={round} wait={wait_secs}s")
            }
            Self::Forward(status) => write!(f, "errpass {status}"),
            Self::TooLong => f.write_str("toolong"),
            Self::Replay(status) => write!(f, "replay {status}"),
            Self::Exhausted => f.write_str("exhaust"),
            Self::IncompleteStream => f.write_str("tail incomplete"),
        }
    }
}

impl Gateway {
    /// 同一网关串行追加。日志不可用时仍正常转发请求。
    pub(super) fn log_gateway(&self, event: Event) {
        if let Some(dir) = lock_or_recover(&self.log_dir).as_ref() {
            let line = format!("[{}] {event}\n", now_ms());
            let _ = append_private(&dir.join(LOG_NAME), line.as_bytes(), LOG_LIMIT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn concurrent_entries_rotate_only_above_limit_on_the_same_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let gateway = Gateway::bare();
        *lock_or_recover(&gateway.log_dir) = Some(dir.path().to_owned());
        let path = dir.path().join(LOG_NAME);
        gateway.log_gateway(Event::MissingModel);
        let file = fs::File::options().write(true).open(&path).unwrap();
        let meta = file.metadata().unwrap();
        assert_eq!(meta.mode() & 0o777, 0o600);
        file.set_len(LOG_LIMIT).unwrap();
        gateway.log_gateway(Event::Network);
        assert!(file.metadata().unwrap().len() > LOG_LIMIT);

        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..16 {
                        gateway.log_gateway(Event::Replay(429));
                    }
                });
            }
        });
        assert_eq!(path.metadata().unwrap().ino(), meta.ino());
        let log = fs::read_to_string(path).unwrap();
        assert_eq!(log.lines().count(), 64);
        assert!(log
            .lines()
            .all(|s| s.starts_with('[') && s.ends_with("] replay 429")));
    }
}
