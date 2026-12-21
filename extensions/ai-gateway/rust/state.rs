//! 网关排障日志不记录 Key 和请求正文。
use super::server::Gateway;
use super::usage::now_ms;

impl Gateway {
    /// 排障日志:数据目录 gateway.log,行式追加(epoch 毫秒 + 类别 + 详情,`date -r 秒`
    /// 可转)。只记异常路径(路由失败/上游错误/网络错误/Key 耗尽),成功请求零记录;
    /// 不含 Key 明文与请求体;超 512KB 整文件重置(自旋转);新建即 0600(数据目录密级
    /// 统一)。Gateway 方法而非自由函数:调用方(proxy/guard)手握实例,测试装配的
    /// bare 实例同样可写日志,不绕道全局静态
    pub(super) fn log_gateway(&self, kind: &str, detail: &str) {
        let Some(dir) = self.log_dir.read().unwrap().clone() else {
            return;
        };
        let _guard = self.log_lock.lock().unwrap();
        let path = dir.join("gateway.log");
        let line = format!("[{}] {kind} {detail}\n", now_ms());
        let created = !path.exists();
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            if f.metadata().map(|m| m.len()).unwrap_or(0) > 512 * 1024 {
                let _ = std::fs::write(&path, &line);
            } else {
                let _ = f.write_all(line.as_bytes());
            }
        }
        if created {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
}
