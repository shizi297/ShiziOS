#![cfg_attr(not(test), no_std)]

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ptr;

/// per-CPU 变量和区域基址的最大对齐
pub const RECOMMENDED_ALIGN: usize = 4096;

/// 可以复制到 per-CPU 段的类型
///
/// # Safety
///
/// 模板会被逐字节复制到每个 CPU
/// 实现者必须保证以下条件
///
/// - 没有析构逻辑
/// - 不包含指向模板自身或段内地址的指针
/// - 不存在跨副本共享的所有权
/// - 不依赖只初始化一次的惰性状态
pub unsafe trait PerCpuSafe: Sized {}

macro_rules! impl_percpu_safe {
    ($($ty:ty),* $(,)?) => {
        $(unsafe impl PerCpuSafe for $ty {})*
    };
}

impl_percpu_safe!(
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    f32,
    f64,
    bool,
    char,
    core::num::NonZeroU8,
    core::num::NonZeroU16,
    core::num::NonZeroU32,
    core::num::NonZeroU64,
    core::num::NonZeroUsize,
    core::sync::atomic::AtomicBool,
    core::sync::atomic::AtomicU8,
    core::sync::atomic::AtomicU16,
    core::sync::atomic::AtomicU32,
    core::sync::atomic::AtomicU64,
    core::sync::atomic::AtomicUsize,
    core::sync::atomic::AtomicIsize,
);

// SAFETY: PerCpuSafe 数组按位复制不会引入所有权或析构
unsafe impl<T: PerCpuSafe, const N: usize> PerCpuSafe for [T; N] {}

// SAFETY: PerCpuSafe 的 Option 按位复制不会引入额外资源
unsafe impl<T: PerCpuSafe> PerCpuSafe for Option<T> {}

/// per-CPU 变量的模板
///
/// 通过 [`def_percpu!`] 定义
/// 模板本身不承载运行期状态
#[repr(transparent)]
pub struct PerCpu<T> {
    value: UnsafeCell<T>,
}

impl<T: PerCpuSafe> PerCpu<T> {
    /// 带 `Drop` 的类型不能放入 per-CPU 段
    /// 对齐超过 [`RECOMMENDED_ALIGN`] 的类型不能放入 per-CPU 段
    #[doc(hidden)]
    pub const fn new(value: T) -> Self {
        const {
            assert!(
                !core::mem::needs_drop::<T>(),
                "per-CPU variable type must not implement Drop"
            )
        };

        const {
            assert!(
                core::mem::align_of::<T>() <= RECOMMENDED_ALIGN,
                "per-CPU variable alignment exceeds RECOMMENDED_ALIGN"
            )
        };

        Self {
            value: UnsafeCell::new(value),
        }
    }
}

// SAFETY: T 为 Send 时每个 CPU 各自持有一份互不共享的值
unsafe impl<T: PerCpuSafe + Send> Sync for PerCpu<T> {}

// 链接器为 `percpu_vars` 段生成的符号
unsafe extern "C" {
    static __start_percpu_vars: u8;
    static __stop_percpu_vars: u8;
}

/// 没有用户变量时仍保留 per-CPU 段
/// 段存在时链接器才会生成首尾符号
#[used]
#[unsafe(link_section = "percpu_vars")]
static SECTION_ANCHOR: PerCpu<u8> = PerCpu::new(0);

fn start() -> *const u8 {
    &raw const __start_percpu_vars
}

fn stop() -> *const u8 {
    &raw const __stop_percpu_vars
}

/// 返回每个 CPU 副本的字节数
pub fn size() -> usize {
    stop() as usize - start() as usize
}

/// 返回每个 CPU 副本基址需要满足的对齐
pub fn required_align() -> usize {
    let addr = start() as usize;

    if addr == 0 {
        return RECOMMENDED_ALIGN;
    }
    // 链接器按段对齐
    // 地址末尾零是对齐下界
    // 结果与页对齐取小
    let max_shift = RECOMMENDED_ALIGN.trailing_zeros();
    1usize << addr.trailing_zeros().min(max_shift)
}

/// 初始化 per-CPU 区域时的错误
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitError {
    /// 段为空
    Empty,
    /// 缓冲区长度不足
    TooSmall { required: usize, actual: usize },
    /// 基址未按 `required_align()` 对齐
    Misaligned { required: usize },
}

/// 某个 CPU 已初始化的 per-CPU 区域
///
/// 只属于一个 CPU
/// 不跨线程共享
pub struct PerCpuRegion<'a> {
    bytes: &'a mut [u8],
    _not_send_sync: PhantomData<*mut ()>,
}

impl<'a> PerCpuRegion<'a> {
    /// 用模板初始化区域
    ///
    /// 只覆盖缓冲区的前 [`size()`] 字节
    /// 每个 CPU 各用一个区域
    pub fn new(bytes: &'a mut [u8]) -> Result<Self, InitError> {
        let len = size();

        if len == 0 {
            return Err(InitError::Empty);
        }

        if bytes.len() < len {
            return Err(InitError::TooSmall {
                required: len,
                actual: bytes.len(),
            });
        }

        let align = required_align();

        if (bytes.as_ptr() as usize) % align != 0 {
            return Err(InitError::Misaligned { required: align });
        }

        // SAFETY: bytes 的长度和对齐已经检查
        // 模板段长度与 len 一致
        unsafe { ptr::copy_nonoverlapping(start(), bytes.as_mut_ptr(), len) };

        Ok(Self {
            bytes,
            _not_send_sync: PhantomData,
        })
    }

    /// 在闭包内读取变量
    pub fn with<T: PerCpuSafe, R>(&self, var: &PerCpu<T>, f: impl FnOnce(&T) -> R) -> R {
        let offset = self.offset(var);

        // SAFETY: 偏移已经检查
        // 区域由 PerCpuSafe 类型初始化
        let value = unsafe { &*self.bytes.as_ptr().add(offset).cast::<T>() };

        f(value)
    }

    /// 在闭包内独占访问变量
    pub fn with_mut<T: PerCpuSafe, R>(
        &mut self,
        var: &PerCpu<T>,
        f: impl FnOnce(&mut T) -> R,
    ) -> R {
        let offset = self.offset(var);

        // SAFETY: 偏移已经检查
        // &mut self 保证没有其它区域借用
        let value = unsafe { &mut *self.bytes.as_mut_ptr().add(offset).cast::<T>() };

        f(value)
    }

    fn offset<T>(&self, var: &PerCpu<T>) -> usize {
        let start = start() as usize;
        let var = var as *const PerCpu<T> as usize;

        let offset = var
            .checked_sub(start)
            .expect("per-CPU variable is outside the section");

        let end = offset
            .checked_add(core::mem::size_of::<T>())
            .expect("per-CPU variable offset overflow");

        assert!(
            end <= self.bytes.len(),
            "per-CPU variable is outside the region"
        );

        offset
    }
}

/// 获取当前 CPU 的 per-CPU 区域
///
/// # Safety
///
/// 返回的区域必须属于当前 CPU
/// 返回的区域必须已经初始化
/// 每个 CPU 必须返回独立区域
pub unsafe trait BaseSource {
    /// 当前 CPU 的区域
    fn region() -> &'static PerCpuRegion<'static>;
}

/// 在闭包内读取当前 CPU 的变量
pub fn with_current<S: BaseSource, T: PerCpuSafe, R>(
    var: &PerCpu<T>,
    f: impl FnOnce(&T) -> R,
) -> R {
    S::region().with(var, f)
}

/// 检查运行期可见的段状态
///
/// 只检查段非空和段首按 `usize` 对齐
/// 段布局和写权限需在构建后检查 ELF
pub fn debug_check() -> Result<(), InitError> {
    if size() == 0 {
        return Err(InitError::Empty);
    }

    if (start() as usize) % core::mem::align_of::<usize>() != 0 {
        return Err(InitError::Misaligned {
            required: core::mem::align_of::<usize>(),
        });
    }

    Ok(())
}

/// 定义一个 per-CPU 变量
///
/// 定义可分布在不同的模块或文件
/// 所有定义链接到同一个段
///
/// `$vis` 遵循普通 Rust 可见性规则
/// 初始化值是每个 CPU 副本的模板
#[macro_export]
macro_rules! def_percpu {
    ($(#[$attr:meta])* $vis:vis static $name:ident : $ty:ty = $init:expr) => {
        $(#[$attr])*
        #[used]
        #[unsafe(link_section = "percpu_vars")]
        $vis static $name: $crate::PerCpu<$ty> = $crate::PerCpu::new($init);
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{Layout, alloc, dealloc};

    crate::def_percpu!(static COUNTER: u64 = 7);

    #[test]
    fn region_roundtrip() {
        let layout = Layout::from_size_align(size(), required_align()).unwrap();

        // SAFETY: layout 来自 size() 与 required_align()
        let base = unsafe { alloc(layout) };
        assert!(!base.is_null());

        let bytes = unsafe { core::slice::from_raw_parts_mut(base, size()) };
        let mut region = PerCpuRegion::new(bytes).unwrap();

        region.with(&COUNTER, |counter| assert_eq!(*counter, 7));

        region.with_mut(&COUNTER, |counter| *counter = 9);

        region.with(&COUNTER, |counter| assert_eq!(*counter, 9));

        // SAFETY: base 来自上面的 alloc
        // layout 与分配时相同
        unsafe { dealloc(base, layout) };
    }
}
