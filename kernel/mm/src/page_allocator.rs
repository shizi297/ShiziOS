//! 全局页分配器服务

use core::alloc::{AllocError, Allocator, Layout};
use core::ptr::NonNull;

use lf_sync::{OnceLock, SpinLockIrq};

/// 指向全局页分配器的类型化引用
struct AllocatorRef(&'static dyn Allocator);

// SAFETY: 所有访问都会经过中断安全自旋锁串行化
unsafe impl Send for AllocatorRef {}

static PAGE_ALLOCATOR: OnceLock<SpinLockIrq<AllocatorRef, arch::IrqSaveImpl>> = OnceLock::new();

/// 将选中的页分配器注册为全局页分配器
pub(crate) fn publish(allocator: &'static dyn Allocator) {
    if PAGE_ALLOCATOR
        .set(SpinLockIrq::new(AllocatorRef(allocator)))
        .is_err()
    {
        panic!("page allocator already initialized");
    }
}

/// 从全局页分配器申请一个满足 Layout 的块
pub(crate) fn allocate(layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
    let Some(allocator) = PAGE_ALLOCATOR.get() else {
        return Err(AllocError);
    };

    let guard = allocator.lock();

    guard.0.allocate(layout)
}

/// 归还全局页分配器分配的块
///
/// # Safety
///
/// `ptr` 必须来自同一页分配器的 `allocate`，且 `layout` 与申请时一致
pub(crate) unsafe fn deallocate(ptr: NonNull<u8>, layout: Layout) {
    let Some(allocator) = PAGE_ALLOCATOR.get() else {
        panic!("page allocator not initialized");
    };

    let guard = allocator.lock();

    // SAFETY: 调用者保证 ptr 来自同一分配器，且 layout 与分配时一致
    unsafe { guard.0.deallocate(ptr, layout) };
}
