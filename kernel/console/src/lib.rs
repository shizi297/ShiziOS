#![no_std]

mod kmsg;
mod panic;
mod serial;

use core::fmt;
use core::fmt::Write as _;

use lf_sync::SpinLockIrq;

pub use panic::set_smp_ready;
pub use serial::SerialBackend;

/// 日志级别
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

/// 控制台后端，只负责输出单个字符
pub trait ConsoleBackend: Send + Sync {
    fn write_char(&self, ch: char);
}

static BACKEND: SpinLockIrq<Option<&'static dyn ConsoleBackend>, arch::IrqSaveImpl> =
    SpinLockIrq::new(None);

struct Writer<'a> {
    backend: &'a dyn ConsoleBackend,
}

impl fmt::Write for Writer<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for ch in text.chars() {
            self.backend.write_char(ch);
        }
        Ok(())
    }
}

/// 设置当前控制台后端，早期和后期使用同一个入口
pub fn set_backend(backend: &'static dyn ConsoleBackend) {
    *BACKEND.lock() = Some(backend);
}

#[cfg(flavor)]
struct WarningBody<'a> {
    prefix: &'static str,
    default_message: &'static str,
    message: Option<fmt::Arguments<'a>>,
    reason: fmt::Arguments<'a>,
    kaomoji: Option<&'static str>,
}

#[cfg(flavor)]
impl fmt::Display for WarningBody<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.prefix)?;

        match self.message {
            Some(message) => fmt::write(f, message)?,
            None => f.write_str(self.default_message)?,
        }

        if let Some(kaomoji) = self.kaomoji {
            f.write_str(" ")?;
            f.write_str(kaomoji)?;
        }
        f.write_str("\nreason: ")?;
        fmt::write(f, self.reason)
    }
}

fn emit_raw(level: Level, args: fmt::Arguments<'_>) {
    kmsg::push(level, None, args, None);

    let backend = BACKEND.lock();

    if let Some(backend) = *backend {
        let mut writer = Writer { backend };
        let _ = fmt::write(&mut writer, args);
        let _ = writer.write_str("\r\n");
    }
}

fn emit(level: Level, args: fmt::Arguments<'_>, kaomoji: Option<&'static str>) {
    let prefix = match level {
        Level::Debug => Some("[ShiziOS] debug: "),
        Level::Trace => Some("[ShiziOS] trace: "),
        _ => None,
    };

    #[cfg(not(kaomoji))]
    let kaomoji: Option<&'static str> = {
        let _ = kaomoji;
        None
    };

    kmsg::push(level, prefix, args, kaomoji);

    let backend = BACKEND.lock();

    if let Some(backend) = *backend {
        let mut writer = Writer { backend };

        if let Some(prefix) = prefix {
            let _ = writer.write_str(prefix);
        }
        let _ = fmt::write(&mut writer, args);

        if let Some(kaomoji) = kaomoji {
            let _ = writer.write_str(" ");
            let _ = writer.write_str(kaomoji);
        }
        let _ = writer.write_str("\r\n");
    }
}

fn emit_styled(
    level: Level,
    default_message: &'static str,
    message: Option<fmt::Arguments<'_>>,
    reason: fmt::Arguments<'_>,
) {
    #[cfg(flavor)]
    {
        let prefix = match level {
            Level::Warn => "[ShiziOS] warning: ",
            Level::Error => "[ShiziOS] error: ",
            _ => panic!("emit_styled only supports warn/error"),
        };
        #[cfg(kaomoji)]
        let kaomoji = match level {
            Level::Warn => Some("(｡•́︿•̀｡)"),
            Level::Error => Some("՞⩌⌯⩌՞"),
            _ => None,
        };
        #[cfg(not(kaomoji))]
        let kaomoji: Option<&'static str> = None;

        let body = WarningBody {
            prefix,
            default_message,
            message,
            reason,
            kaomoji,
        };
        emit_raw(level, format_args!("{}", body));
    }
    #[cfg(not(flavor))]
    {
        let prefix = match level {
            Level::Warn => "[ShiziOS] warning reason: ",
            Level::Error => "[ShiziOS] error reason: ",
            _ => panic!("emit_styled only supports warn/error"),
        };
        let _ = (default_message, message);
        #[cfg(kaomoji)]
        {
            let kaomoji = match level {
                Level::Warn => "(｡•́︿•̀｡)",
                Level::Error => "՞⩌⌯⩌՞",
                _ => unreachable!(),
            };
            emit_raw(level, format_args!("{prefix}{reason} {kaomoji}"));
        }
        #[cfg(not(kaomoji))]
        emit_raw(level, format_args!("{prefix}{reason}"));
    }
}

#[doc(hidden)]
pub fn __log(level: Level, args: fmt::Arguments<'_>) {
    emit(level, args, None);
}

#[doc(hidden)]
pub fn __log_kaomoji(level: Level, args: fmt::Arguments<'_>, kaomoji: &'static str) {
    emit(level, args, Some(kaomoji));
}
#[doc(hidden)]
pub fn __log_warn(reason: fmt::Arguments<'_>, message: Option<fmt::Arguments<'_>>) {
    emit_styled(
        Level::Warn,
        "Oh dear... that's not great...",
        message,
        reason,
    );
}

#[doc(hidden)]
pub fn __log_error(reason: fmt::Arguments<'_>, message: Option<fmt::Arguments<'_>>) {
    emit_styled(
        Level::Error,
        "Nu-uh... that's a little mean, you know...",
        message,
        reason,
    );
}

#[cfg(not(log_error))]
#[macro_export]
macro_rules! error {
    ($($tt:tt)*) => {};
}

#[cfg(log_error)]
#[macro_export]
macro_rules! error {
    ($reason:expr $(, $arg:expr)* ; $message:expr $(, $marg:expr)*) => {
        $crate::__log_error(format_args!($reason $(, $arg)*), Some(format_args!($message $(, $marg)*)))
    };
    ($reason:expr $(, $arg:expr)*) => {
        $crate::__log_error(format_args!($reason $(, $arg)*), None)
    };
}

#[cfg(not(log_warn))]
#[macro_export]
macro_rules! warn {
    ($($tt:tt)*) => {};
}

#[cfg(log_warn)]
#[macro_export]
macro_rules! warn {
    ($reason:expr $(, $arg:expr)* ; $message:expr $(, $marg:expr)*) => {
        $crate::__log_warn(format_args!($reason $(, $arg)*), Some(format_args!($message $(, $marg)*)))
    };
    ($reason:expr $(, $arg:expr)*) => {
        $crate::__log_warn(format_args!($reason $(, $arg)*), None)
    };
}

#[cfg(not(log_info))]
#[macro_export]
macro_rules! info {
    ($($tt:tt)*) => {};
}

#[cfg(log_info)]
#[macro_export]
macro_rules! info {
    ($fmt:expr $(, $arg:expr)* ; $kaomoji:expr) => {
        $crate::__log_kaomoji($crate::Level::Info, format_args!($fmt $(, $arg)*), $kaomoji)
    };
    ($($arg:tt)*) => {
        $crate::__log($crate::Level::Info, format_args!($($arg)*))
    };
}

#[cfg(flavor)]
#[macro_export]
macro_rules! flavor {
    ($($tt:tt)*) => {
        $crate::info!($($tt)*)
    };
}

#[cfg(not(flavor))]
#[macro_export]
macro_rules! flavor {
    ($($tt:tt)*) => {};
}

#[cfg(not(log_debug))]
#[macro_export]
macro_rules! debug {
    ($($tt:tt)*) => {};
}

#[cfg(log_debug)]
#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => {
        $crate::__log($crate::Level::Debug, format_args!($($arg)*))
    };
}

#[cfg(not(log_trace))]
#[macro_export]
macro_rules! trace {
    ($($tt:tt)*) => {};
}

#[cfg(log_trace)]
#[macro_export]
macro_rules! trace {
    ($($arg:tt)*) => {
        $crate::__log($crate::Level::Trace, format_args!($($arg)*))
    };
}

/// panic 路径不拿锁，直接读同一个后端
pub(crate) fn panic_write_str(text: &str) {
    // SAFETY: panic 路径由 SMP 状态变量明确选中，允许直接绕过控制台锁
    let backend = unsafe { BACKEND.get_unchecked() };

    if let Some(backend) = *backend {
        let mut writer = Writer { backend };
        let _ = writer.write_str(text);
    }
}

pub(crate) fn panic_print(args: fmt::Arguments<'_>) {
    // SAFETY: panic 路径由 SMP 状态变量明确选中，允许直接绕过控制台锁
    let backend = unsafe { BACKEND.get_unchecked() };

    if let Some(backend) = *backend {
        let mut writer = Writer { backend };
        let _ = fmt::write(&mut writer, args);
    }
}

/// 返回 kmsg 环的槽位数量和单条最大字节数
pub fn kmsg_config() -> (usize, usize) {
    (kmsg::KMSG_SLOTS, kmsg::KMSG_PAYLOAD)
}
