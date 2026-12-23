//! 工具轮数和命令资源上限。Swift 只保存用户覆盖值，执行前始终在此校验。

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AgentLimits {
    pub max_turns: u32,
    pub max_cpu_seconds: u64,
    pub max_memory_mb: u64,
    pub max_open_files: u64,
    pub execution_timeout: u64,
    pub max_output_bytes: u32,
}

#[uniffi::export]
pub fn agent_default_limits() -> AgentLimits {
    AgentLimits {
        max_turns: 50,
        max_cpu_seconds: 30,
        max_memory_mb: 512,
        max_open_files: 64,
        execution_timeout: 30,
        max_output_bytes: 1024 * 1024,
    }
}

impl AgentLimits {
    pub fn bounded(self) -> Self {
        Self {
            max_turns: self.max_turns.clamp(1, 100),
            max_cpu_seconds: self.max_cpu_seconds.clamp(1, 300),
            max_memory_mb: self.max_memory_mb.clamp(64, 4096),
            max_open_files: self.max_open_files.clamp(8, 1024),
            execution_timeout: self.execution_timeout.clamp(1, 300),
            max_output_bytes: self.max_output_bytes.clamp(1024, 10 * 1024 * 1024),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_clamps_values() {
        let limits = AgentLimits {
            max_turns: 0,
            max_cpu_seconds: 9999,
            max_memory_mb: 1,
            max_open_files: 1,
            execution_timeout: 9999,
            max_output_bytes: 1,
        }
        .bounded();
        assert_eq!(limits.max_turns, 1);
        assert_eq!(limits.max_cpu_seconds, 300);
        assert_eq!(limits.max_memory_mb, 64);
        assert_eq!(limits.max_open_files, 8);
        assert_eq!(limits.execution_timeout, 300);
        assert_eq!(limits.max_output_bytes, 1024);

        let opposite = AgentLimits {
            max_turns: u32::MAX,
            max_cpu_seconds: 0,
            max_memory_mb: u64::MAX,
            max_open_files: u64::MAX,
            execution_timeout: 0,
            max_output_bytes: u32::MAX,
        }
        .bounded();
        assert_eq!(opposite.max_turns, 100);
        assert_eq!(opposite.max_cpu_seconds, 1);
        assert_eq!(opposite.max_memory_mb, 4096);
        assert_eq!(opposite.max_open_files, 1024);
        assert_eq!(opposite.execution_timeout, 1);
        assert_eq!(opposite.max_output_bytes, 10_485_760);
    }

    #[test]
    fn resolve_keeps_in_range() {
        let defaults = agent_default_limits();
        assert_eq!(defaults.bounded(), defaults);
        assert_eq!(defaults.max_turns, 50);
        assert_eq!(defaults.max_output_bytes, 1_048_576);
        let p = AgentLimits {
            max_output_bytes: 1024,
            ..defaults
        }
        .bounded();
        assert_eq!(p.max_cpu_seconds, 30);
        assert_eq!(p.max_memory_mb, 512);
        assert_eq!(p.max_open_files, 64);
        assert_eq!(p.execution_timeout, 30);
        assert_eq!(p.max_output_bytes, 1024);
    }
}
