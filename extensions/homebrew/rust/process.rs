//! PTY 和管道使用同一套增量解析。读取与进程退出在同一个任务里等待，没有轮询线程和无界队列。
use super::{
    terminal::{is_completion_row, ProgressTracker, TerminalAssembler},
    BrewEvent, Sink,
};
use std::{
    fs::File,
    io::{self, Read},
    os::fd::AsRawFd,
    process::Stdio,
};
use tokio::{
    io::{unix::AsyncFd, AsyncReadExt},
    process::Command,
};
/// pty 主/从描述符对：子进程的 stdout/stderr 接到从端（真实终端设备，`isatty` 成立），
/// brew 据此渲染原生下载进度块。
///
/// 主端留在本进程读取；从端在父进程侧保持打开直到排空完成（Darwin 在最后一个从端
/// 关闭时丢弃队列中未读字节），因此子进程退出后必须读到 WouldBlock，
/// 而非 EOF（父进程持有从端时 master 永远不会 EOF）。
struct Pty {
    master: AsyncFd<File>,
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
        // 两端在任意失败路径上都由 RAII 回收。避免子进程经继承继续持有 master。
        let master = unsafe { File::from_raw_fd(master) };
        let slave = unsafe { std::os::fd::OwnedFd::from_raw_fd(slave) };
        for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
            if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let fd = master.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let pty = Pty {
            // SAFETY: File 独占 master，注册期间不替换或关闭其描述符。
            master: unsafe {
                AsyncFd::register_with_interest(master, tokio::io::Interest::READABLE)
            }?,
            slave,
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
struct Output<'a> {
    terminal: TerminalAssembler,
    tracker: ProgressTracker,
    emit: &'a Sink,
}
impl<'a> Output<'a> {
    fn new(emit: &'a Sink) -> Self {
        Self {
            terminal: TerminalAssembler::new(),
            tracker: ProgressTracker::new(),
            emit,
        }
    }
    fn line(&self, text: String) {
        (self.emit)(BrewEvent {
            kind: "line",
            text,
            progress: None,
        })
    }
    fn consume(&mut self, bytes: &[u8]) {
        let (committed, revised) = self.terminal.consume(bytes);
        // 完成行先报最终百分比再撤下载条。回卷行不会再换行，须在这里单发。
        for text in revised {
            if let Some(progress) = self.tracker.observe(&text) {
                (self.emit)(BrewEvent {
                    kind: "progress",
                    text: text.clone(),
                    progress: Some(progress),
                })
            }
            if is_completion_row(&text) && !committed.contains(&text) {
                self.line(text)
            }
        }
        for text in committed {
            self.line(text)
        }
    }
    fn finish(&mut self) {
        if let Some(text) = self.terminal.flush() {
            self.line(text)
        }
    }
}

pub(super) async fn run(mut cmd: Command, emit: &Sink) -> Result<bool, String> {
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    match Pty::new() {
        Ok(pty) => pty.run(cmd, emit).await,
        Err(_) => piped(cmd, emit).await,
    }
    .map_err(|e| format!("执行 brew 失败: {e}"))
}

impl Pty {
    async fn run(self, mut cmd: Command, emit: &Sink) -> io::Result<bool> {
        let Self { master, slave } = self;
        let mut child = cmd
            .env("TERM", "xterm-256color")
            .stdin(Stdio::null())
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave.try_clone()?))
            .kill_on_drop(true)
            .spawn()?;
        let mut output = Output::new(emit);
        let mut buf = vec![0; 8192];
        // 父进程保留从端直至排空，避免 Darwin 在最后一个从端关闭时丢弃剩余字节。
        let status = loop {
            tokio::select! {
                result=child.wait()=>break result?,
                ready=master.readable()=>{
                    let mut guard=ready?;
                    match guard.try_io(|io|io.get_ref().read(&mut buf)){
                        Err(_)=>continue,
                        Ok(Ok(0))=>break child.wait().await?,
                        Ok(Ok(n))=>output.consume(&buf[..n]),
                        Ok(Err(e)) if e.kind()==io::ErrorKind::Interrupted=>continue,
                        Ok(Err(e))=>return Err(e)
                    }
                }
            }
        };
        loop {
            match master.get_ref().read(&mut buf) {
                Ok(0) => break,
                Ok(n) => output.consume(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.raw_os_error() == Some(libc::EIO) =>
                {
                    break
                }
                Err(e) => return Err(e),
            }
        }
        output.finish();
        Ok(status.success())
    }
}

async fn piped(mut cmd: Command, emit: &Sink) -> io::Result<bool> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let (mut out, mut err) = (Output::new(emit), Output::new(emit));
    let (mut a, mut b) = (vec![0; 8192], vec![0; 8192]);
    let (mut reading, mut errors) = (true, true);
    while reading || errors {
        tokio::select! {
            n=stdout.read(&mut a), if reading=>match n? {0=>reading=false,n=>out.consume(&a[..n])},
            n=stderr.read(&mut b), if errors=>match n? {0=>errors=false,n=>err.consume(&b[..n])}
        }
    }
    out.finish();
    err.finish();
    Ok(child.wait().await?.success())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    #[tokio::test]
    async fn pty_allocation_succeeds_with_nonzero_winsize() {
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
    fn capture() -> (Sink, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let events = lines.clone();
        (
            Box::new(move |e| {
                if e.kind == "line" {
                    events.lock().unwrap().push(e.text)
                }
            }),
            lines,
        )
    }
    #[tokio::test]
    async fn pty_end_to_end_with_real_child() {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg("test -t 1 && test -t 2 || exit 1; printf 'one\\ntwo\\n'; printf '\\rspin ## 40%%\\033[K'; sleep 0.02; printf '\\rdone\\033[K\\n'");
        let (emit, lines) = capture();
        assert!(Pty::new().unwrap().run(cmd, &emit).await.unwrap());
        assert_eq!(*lines.lock().unwrap(), ["one", "two", "done"]);
    }
    #[tokio::test]
    async fn pipe_drains_both_streams_and_trailing_bytes() {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg("printf 'one\\ntwo'; printf 'error\\n' >&2; exit 2")
            .kill_on_drop(true);
        let (emit, lines) = capture();
        assert!(!piped(cmd, &emit).await.unwrap());
        let mut lines = lines.lock().unwrap().clone();
        lines.sort();
        assert_eq!(lines, ["error", "one", "two"]);
    }
}
