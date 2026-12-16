//! 内核分配器与全局分配器

use core::alloc::{AllocError, Allocator, GlobalAlloc, Layout};
use core::marker::PhantomData;
use core::ptr::NonNull;

use lf_sync::{OnceLock, SpinLockIrq};

/// 指向全局物理分配器的类型化引用
struct AllocatorRef(&'static dyn Allocator);

// SAFETY: 所有访问都会经过中断安全自旋锁串行化
unsafe impl Send for AllocatorRef {}

static PHYSICAL_ALLOCATOR: OnceLock<SpinLockIrq<AllocatorRef, arch::IrqSaveImpl>> =
    OnceLock::new();

/// 物理内存分配域
pub struct Phys;

/// MMIO 映射域
pub struct Mmio;

/// 匿名页映射域
pub struct Anon;

/// 文件页映射域
pub struct File;

/// 分配标志占位类型
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocFlags;

/// 内核分配器模板
pub struct KernelAllocator<K> {
    _kind: PhantomData<K>,
}

impl<K> KernelAllocator<K> {
    /// 创建内核分配器值
    pub const fn new() -> Self {
        Self {
            _kind: PhantomData,
        }
    }
}

impl KernelAllocator<Phys> {
    /// 按布局和标志分配内核内存
    pub fn alloc(
        &self,
        layout: Layout,
        flags: AllocFlags,
    ) -> Result<NonNull<[u8]>, AllocError> {
        let _ = flags;
        let Some(allocator) = PHYSICAL_ALLOCATOR.get() else {
            return Err(AllocError);
        };
        let guard = allocator.lock();
        guard.0.allocate(layout)
    }

    /// 释放通过 `alloc` 获得的内存
    ///
    /// # Safety
    ///
    /// `ptr` 必须来自同一分配器的 `alloc`，且 `layout` 与分配时一致
    pub unsafe fn free(&self, ptr: NonNull<u8>, layout: Layout) {
        let Some(allocator) = PHYSICAL_ALLOCATOR.get() else {
            panic!("kernel allocator not initialized");
        };
        let guard = allocator.lock();
        // SAFETY: 调用者保证 ptr 来自同一分配器的 alloc，且 layout 与分配时一致
        unsafe { guard.0.deallocate(ptr, layout) };
    }
}

/// 全局分配器封装
pub struct GlobalAllocator {
    inner: KernelAllocator<Phys>,
}

impl GlobalAllocator {
    /// 创建全局分配器
    pub const fn new() -> Self {
        Self {
            inner: KernelAllocator::<Phys>::new(),
        }
    }
}

// SAFETY: KernelAllocator<Phys> 的 alloc/free 满足 GlobalAlloc 的分配与释放约定
unsafe impl GlobalAlloc for GlobalAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match self.inner.alloc(layout, AllocFlags) {
            Ok(memory) => memory.as_ptr() as *mut u8,
            Err(_) => core::ptr::null_mut(),
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let Some(ptr) = NonNull::new(ptr) else {
            return;
        };
        // SAFETY: 调用者保证 ptr 来自同一分配器的 alloc，且 layout 与分配时一致
        unsafe { self.inner.free(ptr, layout) };
    }
}

#[cfg(not(test))]
#[global_allocator]
static GLOBAL_ALLOCATOR: GlobalAllocator = GlobalAllocator::new();

/// 将选中的物理分配器发布为全局物理分配器
pub(crate) fn publish(allocator: &'static dyn Allocator) {
    if PHYSICAL_ALLOCATOR
        .set(SpinLockIrq::new(AllocatorRef(allocator)))
        .is_err()
    {
        panic!("physical allocator already initialized");
    }
}
