//! 私有接口按需解析。框架和每个符号分别缓存，缺一项不影响同库的其他能力。

use std::ffi::{c_void, CStr};
use std::sync::OnceLock;

pub(super) struct Framework {
    path: &'static CStr,
    handle: OnceLock<usize>,
}

impl Framework {
    pub(super) const fn new(path: &'static CStr) -> Self {
        Self {
            path,
            handle: OnceLock::new(),
        }
    }

    pub(super) fn address(&self, name: &CStr) -> Option<*mut c_void> {
        // SAFETY: 只用固定系统路径。句柄保留到进程结束，保证已缓存的函数指针始终有效。
        let handle = *self.handle.get_or_init(|| unsafe {
            libc::dlopen(self.path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) as usize
        }) as *mut c_void;
        if handle.is_null() {
            return None;
        }
        // SAFETY: 句柄来自成功的 dlopen，名称是以 NUL 结尾的 C 字符串。
        let address = unsafe { libc::dlsym(handle, name.as_ptr()) };
        (!address.is_null()).then_some(address)
    }
}

macro_rules! function {
    ($framework:ident, $name:literal, ($($arg:ty),* $(,)?) -> $result:ty) => {{
        type Function = unsafe extern "C" fn($($arg),*) -> $result;
        static SYMBOL: std::sync::LazyLock<Option<Function>> = std::sync::LazyLock::new(|| {
            let address = $framework.address($name)?;
            // SAFETY: 声明处提供对应的 C ABI。只转换已解析的地址，调用仍需 unsafe。
            Some(unsafe { std::mem::transmute::<*mut std::ffi::c_void, Function>(address) })
        });
        *SYMBOL
    }};
}
pub(super) use function;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_framework_and_symbol_are_local_failures() {
        static ABSENT: Framework =
            Framework::new(c"/System/Library/VoidnixAbsent.framework/VoidnixAbsent");
        static SYSTEM: Framework = Framework::new(c"/usr/lib/libSystem.B.dylib");
        assert!(function!(ABSENT, c"getpid", () -> i32).is_none());
        assert!(function!(SYSTEM, c"VoidnixAbsentSymbol", () -> i32).is_none());
        let pid = function!(SYSTEM, c"getpid", () -> i32).unwrap();
        // SAFETY: getpid 不接收参数。
        assert_eq!(unsafe { pid() } as u32, std::process::id());
    }
}
