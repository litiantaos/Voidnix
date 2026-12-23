//! 每次工具调用由当前会话管理审批和取消，AgentJob 读取增量事件。

pub mod cancellation;
pub mod loop_runner;
pub mod secret_scrub;
pub mod tool_registry;
pub mod trim;

/// 工具循环通过同一通道依次发送文本、工具进度和最终状态。
#[derive(Debug)]
pub enum AgentEvent {
    /// 逐段追加到本轮回复。
    TextDelta { text: String },
    /// 推理过程只供展示。
    ReasoningDelta { text: String },
    /// 先按调用标识建立记录，再接收参数和结果。
    ToolCallStart { id: String, name: String },
    /// 供展示和审批使用的脱敏参数。
    ToolCallArgs { id: String, args: serde_json::Value },
    /// 宿主通过 AgentJob.approve 回复当前调用。
    ApprovalRequest { id: String },
    /// 失败时也交付脱敏后的工具输出。
    ToolResult {
        id: String,
        ok: bool,
        output: String,
    },
    /// 已收到最终回答。
    Completed,
    /// 工具轮次已用完，仍需等待最后一轮文本回答。
    ToolTurnsExhausted { rounds: usize },
    /// 无法继续时结束本轮并返回原因。
    Error { message: String },
}
