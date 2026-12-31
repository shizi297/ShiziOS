//! 内核分配器与全局分配器

use core::alloc::{AllocError, Allocator, GlobalAlloc, Layout};
use core::marker::PhantomData;
use core::mem::size_of;
use core::ptr::NonNull;

use arch_address::{HhdmAddr, PhysAddr};

use crate::memory::{PAGE_SIZE, Pfn, phys_from_hhdm_ptr};
use crate::page_allocator::{self, OwnedPage};
use crate::slab::{ObjectSize, Slab};

const MIN_SLAB_SIZE: usize = 16;
const MAX_SLAB_SIZE: usize = 2048;
const SLAB_MAX_EMPTY: usize = 5;

const _: () = assert!(MIN_SLAB_SIZE > 0);
const _: () = assert!(MIN_SLAB_SIZE & (MIN_SLAB_SIZE - 1) == 0);
const _: () = assert!(MAX_SLAB_SIZE & (MAX_SLAB_SIZE - 1) == 0);
const _: () = assert!(MIN_SLAB_SIZE <= MAX_SLAB_SIZE);
const _: () = assert!(MIN_SLAB_SIZE >= size_of::<*mut u8>());
const _: () = assert!(MAX_SLAB_SIZE <= PAGE_SIZE);

/// 一个固定大小类
struct SlabClass<const SIZE: usize>;

impl<const SIZE: usize> ObjectSize for SlabClass<SIZE> {
    const SIZE: usize = SIZE;
}

/// 固定大小类的 Slab 分配器集合
struct SlabSet {
    slab_16: Slab<SlabClass<16>>,
    slab_32: Slab<SlabClass<32>>,
    slab_64: Slab<SlabClass<64>>,
    slab_128: Slab<SlabClass<128>>,
    slab_256: Slab<SlabClass<256>>,
    slab_512: Slab<SlabClass<512>>,
    slab_1024: Slab<SlabClass<1024>>,
    slab_2048: Slab<SlabClass<2048>>,
}

impl SlabSet {
    const fn new() -> Self {
        Self {
            slab_16: Slab::new(SLAB_MAX_EMPTY),
            slab_32: Slab::new(SLAB_MAX_EMPTY),
            slab_64: Slab::new(SLAB_MAX_EMPTY),
            slab_128: Slab::new(SLAB_MAX_EMPTY),
            slab_256: Slab::new(SLAB_MAX_EMPTY),
            slab_512: Slab::new(SLAB_MAX_EMPTY),
            slab_1024: Slab::new(SLAB_MAX_EMPTY),
            slab_2048: Slab::new(SLAB_MAX_EMPTY),
        }
    }

    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        self.slab_for_size(layout.size())
            .ok_or(AllocError)?
            .allocate(layout)
    }

    /// 归还小对象
    ///
    /// # Safety
    ///
    /// `ptr` 必须来自同一大小类的 Slab，且 `layout` 与分配时一致
    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        let Some(slab) = self.slab_for_size(layout.size()) else {
            unreachable!("deallocate: invalid slab size class");
        };

        // SAFETY: 调用者保证 ptr 来自同一 Slab，且 layout 与分配时一致
        unsafe { slab.deallocate(ptr, layout) };
    }

    fn slab_for_size(&self, size: usize) -> Option<&dyn Allocator> {
        if size > MAX_SLAB_SIZE {
            return None;
        }

        let class_size = size.max(MIN_SLAB_SIZE).next_power_of_two();
        match class_size {
            16 => Some(&self.slab_16),
            32 => Some(&self.slab_32),
            64 => Some(&self.slab_64),
            128 => Some(&self.slab_128),
            256 => Some(&self.slab_256),
            512 => Some(&self.slab_512),
            1024 => Some(&self.slab_1024),
            2048 => Some(&self.slab_2048),
            _ => None,
        }
    }
}

static SMALL_ALLOCATOR: SlabSet = SlabSet::new();

/// 物理内存分配域
pub struct Phys;

/// MMIO 映射域
pub struct Mmio;

/// 匿名页映射域
pub struct Anon;

/// 文件页映射域
pub struct File;

/// 分配语义标志
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocFlags(u8);

impl AllocFlags {
    /// 分配结果背后的对象可以被增加引用
    pub const SHARED: Self = Self(1 << 0);

    /// 是否包含指定标志
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// 判断布局和语义是否需要走页分配路径
fn uses_page_allocator(layout: Layout, flags: AllocFlags) -> bool {
    flags.contains(AllocFlags::SHARED) || layout.size() > MAX_SLAB_SIZE
}

/// 内核分配器的拥有型分配结果
pub struct PhysAllocation {
    /// 分配的 HHDM 起始地址
    ptr: HhdmAddr,

    /// 本次申请的范围和对齐
    layout: Layout,

    /// 申请时要求的语义标志
    flags: AllocFlags,
}

impl PhysAllocation {
    /// 接管一份已经存在的 Phys 域分配
    ///
    /// # Safety
    ///
    /// `ptr` 必须是一次仍然有效的分配的起始地址
    ///
    /// `layout` 和 `flags` 必须与分配时一致
    ///
    /// 调用者必须当前持有这份分配的一份引用
    pub unsafe fn from_raw(ptr: HhdmAddr, layout: Layout, flags: AllocFlags) -> Self {
        Self { ptr, layout, flags }
    }

    /// 分配范围的 HHDM 地址
    pub fn hhdm(&self) -> HhdmAddr {
        self.ptr
    }

    /// 分配范围的物理地址
    pub fn phys(&self) -> PhysAddr {
        self.ptr.to_phys()
    }

    /// 本次申请的范围和对齐
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// 申请时要求的语义标志
    pub fn flags(&self) -> AllocFlags {
        self.flags
    }
}

impl Drop for PhysAllocation {
    fn drop(&mut self) {
        // SAFETY: 当前对象持有一份有效分配
        unsafe { deallocate(self.ptr, self.layout, self.flags) };
    }
}

/// 按分配路径归还一份 Phys 域分配
///
/// # Safety
///
/// `ptr`、`layout` 和 `flags` 必须描述一份仍然有效的分配
///
/// 调用者必须交出这份分配的一份引用
unsafe fn deallocate(ptr: HhdmAddr, layout: Layout, flags: AllocFlags) {
    if uses_page_allocator(layout, flags) {
        let pfn = Pfn::from_phys(ptr.to_phys()).expect("unaligned allocation");

        // SAFETY: 调用者保证这是一份有效的页分配
        let page = unsafe { OwnedPage::from_pfn(pfn, layout) };
        drop(page);
    } else {
        // SAFETY: 调用者保证这是一份有效的 slab 分配
        let ptr = unsafe { NonNull::new_unchecked(ptr.as_mut_ptr::<u8>()) };

        // SAFETY: 调用者保证这是一份有效的 slab 分配
        unsafe { SMALL_ALLOCATOR.deallocate(ptr, layout) };
    }
}

/// 内核分配器模板
pub struct KernelAllocator<K> {
    /// 分配域标记
    _kind: PhantomData<K>,
}

impl KernelAllocator<Phys> {
    /// 按布局和语义标志分配一份 Phys 域内存
    pub fn alloc(layout: Layout, flags: AllocFlags) -> Result<PhysAllocation, AllocError> {
        let ptr = if uses_page_allocator(layout, flags) {
            let page = page_allocator::alloc(layout)?;
            let ptr = page.hhdm();
            core::mem::forget(page);
            ptr
        } else {
            let ptr: NonNull<u8> = SMALL_ALLOCATOR.allocate(layout)?.cast();

            phys_from_hhdm_ptr(ptr.as_ptr().cast_const()).to_hhdm()
        };

        // SAFETY: 刚分配得到一份当前有效的分配
        Ok(unsafe { PhysAllocation::from_raw(ptr, layout, flags) })
    }

    /// 增加一份页引用
    ///
    /// 只对带 `SHARED` 标志的页分配有意义
    ///
    /// 非页分配返回 `None`
    pub fn try_retain(allocation: &PhysAllocation) -> Option<PhysAllocation> {
        if !allocation.flags.contains(AllocFlags::SHARED) {
            return None;
        }

        let pfn = Pfn::from_phys(allocation.ptr.to_phys()).expect("unaligned allocation");

        // SAFETY: SHARED 分配由页分配器提供，且 allocation 持有一份有效引用
        let page = unsafe { page_allocator::retain(pfn, allocation.layout) };

        // SAFETY: 新引用已经取得，由新的对象持有
        let retained = unsafe {
            PhysAllocation::from_raw(allocation.ptr, allocation.layout, allocation.flags)
        };
        core::mem::forget(page);
        Some(retained)
    }

    /// 查询一份页引用的当前数量
    ///
    /// 只对带 `SHARED` 标志的页分配有意义
    ///
    /// 非页分配返回 `None`
    pub fn refcount(allocation: &PhysAllocation) -> Option<u32> {
        if !allocation.flags.contains(AllocFlags::SHARED) {
            return None;
        }

        let pfn = Pfn::from_phys(allocation.ptr.to_phys()).expect("unaligned allocation");

        Some(page_allocator::refcount(pfn, allocation.layout))
    }
}

/// 全局分配器封装
pub struct GlobalAllocator;

impl GlobalAllocator {
    /// 创建全局分配器
    pub const fn new() -> Self {
        Self
    }
}

// SAFETY: KernelAllocator<Phys> 的分配和释放路径满足 GlobalAlloc 的约定
unsafe impl GlobalAlloc for GlobalAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match KernelAllocator::<Phys>::alloc(layout, AllocFlags::default()) {
            Ok(allocation) => {
                let ptr = allocation.hhdm().as_mut_ptr::<u8>();

                // 所有权改由裸指针路径持有
                core::mem::forget(allocation);
                ptr
            }
            Err(_) => core::ptr::null_mut(),
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let Some(ptr) = NonNull::new(ptr) else {
            return;
        };

        // SAFETY: 调用者保证 ptr 来自同一分配器的 alloc，且 layout 与分配时一致
        let ptr = phys_from_hhdm_ptr(ptr.as_ptr().cast_const()).to_hhdm();

        // SAFETY: 调用者保证 ptr 来自同一分配器的 alloc，且 layout 与分配时一致
        let allocation = unsafe { PhysAllocation::from_raw(ptr, layout, AllocFlags::default()) };
        drop(allocation);
    }
}

#[cfg(not(test))]
#[global_allocator]
static GLOBAL_ALLOCATOR: GlobalAllocator = GlobalAllocator::new();
