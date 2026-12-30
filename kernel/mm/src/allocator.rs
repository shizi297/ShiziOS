//! 内核分配器与全局分配器

use core::alloc::{AllocError, Allocator, GlobalAlloc, Layout};
use core::marker::PhantomData;
use core::mem::size_of;
use core::ptr::NonNull;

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
        Self { _kind: PhantomData }
    }
}

impl KernelAllocator<Phys> {
    /// 按布局和标志分配内核内存
    pub fn alloc(&self, layout: Layout, flags: AllocFlags) -> Result<NonNull<[u8]>, AllocError> {
        let _ = flags;

        if layout.size() <= MAX_SLAB_SIZE {
            SMALL_ALLOCATOR.allocate(layout)
        } else {
            let page = page_allocator::alloc(layout)?;
            let ptr = NonNull::new(page.hhdm().as_mut_ptr::<u8>()).ok_or(AllocError)?;
            let memory = NonNull::slice_from_raw_parts(ptr, layout.size());

            // 页分配的拥有权转交给内核堆，后续由 free 释放
            core::mem::forget(page);
            Ok(memory)
        }
    }

    /// 释放通过 `alloc` 获得的内存
    ///
    /// # Safety
    ///
    /// `ptr` 必须来自同一分配器的 `alloc`，且 `layout` 与分配时一致
    pub unsafe fn free(&self, ptr: NonNull<u8>, layout: Layout) {
        if layout.size() <= MAX_SLAB_SIZE {
            // SAFETY: 调用者保证 ptr 来自同一分配器的 alloc，且 layout 与分配时一致
            unsafe { SMALL_ALLOCATOR.deallocate(ptr, layout) };
        } else {
            let phys = phys_from_hhdm_ptr(ptr.as_ptr().cast_const());
            let pfn = Pfn::from_phys(phys).expect("unaligned allocation");

            // SAFETY: 调用者保证 ptr 对应一份仍然有效的页分配
            let page = unsafe { OwnedPage::from_pfn(pfn, layout) };
            drop(page);
        }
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
