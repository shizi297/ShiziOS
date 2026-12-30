//! 全局页分配器服务

use core::alloc::{AllocError, Layout};

use arch_address::{HhdmAddr, PhysAddr};
use lf_sync::OnceLock;
use lf_sync_irq::SpinLockIrq;

use crate::memory::{Pfn, phys_to_virt};

/// 页分配器接口
pub(crate) trait PageAllocator {
    /// 按布局分配一组页
    fn alloc(&self, layout: Layout) -> Result<OwnedPage, AllocError>;

    /// 增加一份页引用
    ///
    /// # Safety
    ///
    /// `pfn` 必须来自同一页分配器的一次有效分配
    ///
    /// 调用者必须已经持有一份引用
    unsafe fn retain(&self, pfn: Pfn, layout: Layout) -> OwnedPage;

    /// 释放一份页引用
    ///
    /// # Safety
    ///
    /// `pfn` 必须来自同一页分配器的一次有效分配，且调用者持有一份引用
    unsafe fn release(&self, pfn: Pfn, layout: Layout);

    /// 返回该分配当前持有的引用数
    fn refcount(&self, pfn: Pfn, layout: Layout) -> u32;
}

/// 一次页分配的拥有型引用
pub(crate) struct OwnedPage {
    start: Pfn,
    layout: Layout,
}

impl OwnedPage {
    /// 起始页号
    pub(crate) fn pfn(&self) -> Pfn {
        self.start
    }

    /// 起始物理地址
    pub(crate) fn phys(&self) -> PhysAddr {
        self.start.to_phys()
    }

    /// 起始 HHDM 地址
    pub(crate) fn hhdm(&self) -> HhdmAddr {
        phys_to_virt(self.phys())
    }

    /// 接管一份已经存在的引用
    ///
    /// # Safety
    ///
    /// `start` 和 `layout` 必须描述一次当前有效的分配
    ///
    /// 调用者必须确实拥有一份引用
    pub(crate) unsafe fn from_pfn(start: Pfn, layout: Layout) -> Self {
        Self { start, layout }
    }
}

impl Clone for OwnedPage {
    fn clone(&self) -> Self {
        // SAFETY: 当前对象持有一份有效引用
        unsafe { retain(self.start, self.layout) }
    }
}

impl Drop for OwnedPage {
    fn drop(&mut self) {
        // SAFETY: 当前对象持有一份有效引用
        unsafe { release(self.start, self.layout) };
    }
}

/// 指向全局页分配器的类型化引用
struct AllocatorRef(&'static dyn PageAllocator);

// SAFETY: 所有访问都会经过中断安全自旋锁串行化
unsafe impl Send for AllocatorRef {}

static PAGE_ALLOCATOR: OnceLock<SpinLockIrq<AllocatorRef>> = OnceLock::new();

/// 将选中的页分配器注册为全局页分配器
pub(crate) fn publish(allocator: &'static dyn PageAllocator) {
    if PAGE_ALLOCATOR
        .set(SpinLockIrq::new(AllocatorRef(allocator)))
        .is_err()
    {
        panic!("page allocator already initialized");
    }
}

/// 从全局页分配器申请页
pub(crate) fn alloc(layout: Layout) -> Result<OwnedPage, AllocError> {
    let Some(allocator) = PAGE_ALLOCATOR.get() else {
        return Err(AllocError);
    };

    let guard = allocator.lock();

    guard.0.alloc(layout)
}

/// 通过全局页分配器增加一份页引用
///
/// # Safety
///
/// `pfn` 和 `layout` 必须描述一次有效分配，且调用者持有一份引用
pub(crate) unsafe fn retain(pfn: Pfn, layout: Layout) -> OwnedPage {
    let Some(allocator) = PAGE_ALLOCATOR.get() else {
        panic!("page allocator not initialized");
    };

    let guard = allocator.lock();

    // SAFETY: 调用者保证这是一份有效引用
    unsafe { guard.0.retain(pfn, layout) }
}

/// 通过全局页分配器释放一份页引用
///
/// # Safety
///
/// `pfn` 和 `layout` 必须描述一次有效分配，且调用者持有一份引用
pub(crate) unsafe fn release(pfn: Pfn, layout: Layout) {
    let Some(allocator) = PAGE_ALLOCATOR.get() else {
        panic!("page allocator not initialized");
    };

    let guard = allocator.lock();

    // SAFETY: 调用者保证这是一份有效引用
    unsafe { guard.0.release(pfn, layout) };
}

/// 查询一份页引用当前的数量
pub(crate) fn refcount(pfn: Pfn, layout: Layout) -> u32 {
    let Some(allocator) = PAGE_ALLOCATOR.get() else {
        panic!("page allocator not initialized");
    };

    let guard = allocator.lock();

    guard.0.refcount(pfn, layout)
}
