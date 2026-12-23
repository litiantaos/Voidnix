//! FFmpeg 和 FFprobe 共用一个截止时间覆盖管道读取与进程退出。关闭管道不等于退出。
use std::{
    collections::VecDeque,
    io,
    process::{ExitStatus, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader},
    process::{ChildStderr, ChildStdout, Command},
};
use tokio_util::sync::CancellationToken;

pub(super) const JOB_TIMEOUT: Duration = Duration::from_secs(6 * 3600);
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const PIPE_WINDOW: usize = 8 * 1024;
const MAX_METADATA: u64 = 8 * 1024 * 1024;

pub(super) async fn run<T, U>(
    command: &mut Command,
    cancel: &CancellationToken,
    timeout: Duration,
    stdout: impl AsyncFnOnce(ChildStdout) -> io::Result<T>,
    stderr: impl AsyncFnOnce(ChildStderr) -> io::Result<U>,
) -> Result<(ExitStatus, T, U), String> {
    if cancel.is_cancelled() {
        return Err("已取消".into());
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("启动媒体进程失败：{e}"))?;
    let out = child.stdout.take().expect("已设置 stdout 管道");
    let err = child.stderr.take().expect("已设置 stderr 管道");
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err("已取消".into()),
        _ = tokio::time::sleep(timeout) => Err("媒体处理超时".into()),
        result = async { tokio::try_join!(child.wait(), stdout(out), stderr(err)) } =>
            result.map_err(|e| format!("媒体进程出错：{e}")),
    };
    if result.is_err() {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
    result
}

/// 错误流可能一直没有换行。持续排空，只留末尾的诊断。
async fn tail(mut input: ChildStderr) -> io::Result<String> {
    let mut bytes = VecDeque::with_capacity(PIPE_WINDOW);
    let mut buf = [0; PIPE_WINDOW];
    loop {
        let n = input.read(&mut buf).await?;
        if n == 0 {
            return Ok(String::from_utf8_lossy(bytes.make_contiguous()).into_owned());
        }
        bytes.drain(..(bytes.len() + n).saturating_sub(PIPE_WINDOW));
        bytes.extend(&buf[..n]);
    }
}

/// 进度和静音检测都是短行。超长行整行跳过，不能把后一块误认成新记录。
pub(super) async fn lines(
    input: impl AsyncRead + Unpin,
    mut consume: impl FnMut(&str),
) -> io::Result<()> {
    let mut reader = BufReader::new(input);
    let mut bytes = Vec::new();
    let mut skipping = false;
    loop {
        bytes.clear();
        let n = (&mut reader)
            .take(PIPE_WINDOW as u64)
            .read_until(b'\n', &mut bytes)
            .await?;
        if n == 0 {
            return Ok(());
        }
        let partial = n == PIPE_WINDOW && !bytes.ends_with(b"\n");
        if !skipping && !partial {
            consume(String::from_utf8_lossy(&bytes).trim_end());
        }
        skipping = partial;
    }
}

pub(super) async fn encode(
    cmd: &mut Command,
    cancel: &CancellationToken,
    progress: impl FnMut(&str),
) -> Result<(ExitStatus, String), String> {
    let (status, (), diagnostic) = run(
        cmd,
        cancel,
        JOB_TIMEOUT,
        async |out| lines(out, progress).await,
        tail,
    )
    .await?;
    Ok((status, diagnostic))
}

/// 只用于版本号和选定字段的 JSON。异常工具不能无限输出到内存。
pub(super) async fn query(
    cmd: &mut Command,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, String> {
    let (status, bytes, diagnostic) = run(
        cmd,
        cancel,
        PROBE_TIMEOUT,
        async |out| {
            let mut bytes = Vec::new();
            let count = out.take(MAX_METADATA + 1).read_to_end(&mut bytes).await?;
            if count as u64 > MAX_METADATA {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "元数据过大"));
            }
            Ok(bytes)
        },
        tail,
    )
    .await?;
    if !status.success() {
        return Err(format!("媒体探测失败：{}", diagnostic.trim()));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::process::command;

    fn shell(script: &str) -> Command {
        let mut cmd = command("/bin/sh");
        cmd.args(["-c", script]);
        cmd.into()
    }

    #[tokio::test]
    async fn cancellation_after_stdout_closes_reaps_the_child() {
        let token = CancellationToken::new();
        let mut pid = String::new();
        let result = run(
            &mut shell("echo $$; exec 1>&-; exec /bin/sleep 30"),
            &token,
            Duration::from_secs(3),
            async |mut out| {
                out.read_to_string(&mut pid).await?;
                token.cancel();
                Ok(())
            },
            tail,
        )
        .await;
        assert_eq!(result.unwrap_err(), "已取消");
        let pid = pid.trim().parse().unwrap();
        // 只查询本次模拟进程。退出状态应已被等待者取走。
        assert_eq!(
            unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) },
            -1
        );
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    }

    #[tokio::test]
    async fn closed_pipes_still_time_out_and_cancellation_has_priority() {
        let token = CancellationToken::new();
        let job = async |timeout| {
            run(
                &mut shell("exec 1>&- 2>&-; exec /bin/sleep 30"),
                &token,
                timeout,
                async |out| lines(out, |_| {}).await,
                tail,
            )
            .await
            .unwrap_err()
        };
        assert_eq!(job(Duration::from_millis(100)).await, "媒体处理超时");
        token.cancel();
        assert_eq!(job(Duration::ZERO).await, "已取消");
    }

    #[tokio::test]
    async fn oversized_progress_and_unterminated_diagnostic_do_not_block() {
        let mut progress = Vec::new();
        let mut cmd = shell(
            r#"
            printf '%65536sout_time_us=1\nout_time_us=42\nprogress=end' x
            printf '%262144sfinal error' x >&2
            exit 7
        "#,
        );
        let (status, diagnostic) = encode(&mut cmd, &CancellationToken::new(), |line| {
            progress.push(line.to_owned())
        })
        .await
        .unwrap();
        assert_eq!(progress, ["out_time_us=42", "progress=end"]);
        assert_eq!(status.code(), Some(7));
        assert_eq!(diagnostic.len(), PIPE_WINDOW);
        assert!(diagnostic.ends_with("final error"));
    }
}
