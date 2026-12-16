#![no_std]

//! 物理内存初始化

#[cfg(test)]
extern crate std;

mod block;
mod buddy;
mod memory;

use core::alloc::{AllocError, Allocator, Layout};
use core::cell::UnsafeCell;
use core::ptr::NonNull;

use arch::{PhysAddr, VirtAddr};

use lf_sync::{OnceLock, SpinLockIrq};

use boot::MemoryRegionKind;
use lf_bitmap::{Bitmap, One};

use block::BlockAllocator;

use crate::memory::{PhysicalPageSource, Pfn, PAGE_SIZE, phys_to_virt, virt_to_phys};

/// 指向全局物理分配器的类型化引用
struct AllocatorRef(&'static dyn Allocator);

// SAFETY: 所有访问都会经过中断安全自旋锁串行化
unsafe impl Send for AllocatorRef {}

static PHYSICAL_ALLOCATOR: OnceLock<SpinLockIrq<AllocatorRef, arch::IrqSaveImpl>> =
    OnceLock::new();

/// 遍历引导信息内存映射，仅返回标记为 Usable 的可用物理内存区域，产出 (base, length)
fn usable_regions() -> impl Iterator<Item = (PhysAddr, usize)> {
    let info = boot::info();
    info.memory.map.iter()
        .filter(|r| r.kind == MemoryRegionKind::Usable)
        .map(|r| (PhysAddr::new(r.base as usize), r.length as usize))
}

fn all_ram_regions() -> impl Iterator<Item = (PhysAddr, usize)> {
    boot::info()
        .memory
        .map
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                MemoryRegionKind::Usable
                    | MemoryRegionKind::AcpiReclaimable
                    | MemoryRegionKind::AcpiNvs
                    | MemoryRegionKind::BadMemory
                    | MemoryRegionKind::BootloaderReclaimable
                    | MemoryRegionKind::ExecutableAndModules
            )
        })
        .map(|r| (PhysAddr::new(r.base as usize), r.length as usize))
}

/// 返回所有物理内存区域的最高地址
fn physical_address_limit() -> PhysAddr {
    let mut max = PhysAddr::new(0);
    for (base, length) in all_ram_regions() {
        let end = base + length;
        if end > max {
            max = end;
        }
    }
    max
}

/// 统计所有可用区域的页数
fn usable_page_count() -> usize {
    usable_regions()
        .map(|(base, length)| {
            let start = base.align_up(PAGE_SIZE);
            let end = (base + length).align_down(PAGE_SIZE);
            if end <= start {
                0
            } else {
                (end.as_usize() - start.as_usize()) / PAGE_SIZE
            }
        })
        .sum()
}

/// 按内存图初始化位图，标记可用页和位图自身
fn init_bitmap(bm: &mut Bitmap<'static>) -> Option<()> {
    // 所有可用页标为空闲
    for (base, length) in usable_regions() {
        let start = base.align_up(PAGE_SIZE);
        let end = (base + length).align_down(PAGE_SIZE);
        if end <= start {
            continue;
        }

        let start_pfn = Pfn::from_phys(start)?;
        let end_pfn = Pfn::from_phys(end)?;
        bm.range(start_pfn.as_usize(), end_pfn.as_usize())?.fill(false);
    }

    // 位图自身位于 usable 区，需要重新标记为占用
    let virt = VirtAddr::new(bm.as_words().as_ptr() as usize);
    let phys = virt_to_phys(virt);
    let bytes = bm.as_words().len() * 8;
    let bitmap_pages = bytes.div_ceil(PAGE_SIZE);
    let start_pfn = Pfn::from_phys(phys)?;
    let end_pfn = Pfn::new(start_pfn.as_usize() + bitmap_pages);
    bm.range(start_pfn.as_usize(), end_pfn.as_usize())?.fill(true);

    Some(())
}

/// 在可用区域内寻找能存放位图的空间
fn init_block_bitmap() -> Option<Bitmap<'static>> {
    // 计算位图分配器需要的内存
    let memory_size = physical_address_limit();
    let page_count = memory_size.as_usize().div_ceil(PAGE_SIZE);
    let page_bitmap_size = page_count.div_ceil(8);

    // 寻找能存储位图分配器的空闲内存
    for (base, length) in usable_regions() {
        let base_align = base.align_up(PAGE_SIZE);
        let end_align = (base + length).align_down(PAGE_SIZE);
        if base_align + page_bitmap_size <= end_align {
            // 位图通过 HHDM 直接访问
            let addr = phys_to_virt(base_align);
            let bitmap_words = page_bitmap_size.div_ceil(8);

            // SAFETY: 地址在 usable 区域，初始化后标记为占用
            let bitmap: &'static mut [u64] = unsafe {
                core::slice::from_raw_parts_mut(addr.as_mut_ptr::<u64>(), bitmap_words)
            };

            let mut bm = Bitmap::init::<One>(bitmap, page_count)?;
            init_bitmap(&mut bm)?;
            return Some(bm);
        }
    }

    None
}

/// 把 BlockAllocator 适配成标准 Allocator
fn early_allocator(block: BlockAllocator) -> impl PhysicalPageSource {
    struct Adapter {
        block: UnsafeCell<BlockAllocator>,
    }

    // SAFETY: Adapter 独占持有 BlockAllocator，所有访问都经过该对象
    unsafe impl Allocator for Adapter {
        fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
            // SAFETY: Adapter 独占持有 BlockAllocator
            let block = unsafe { &mut *self.block.get() };

            // 向上取整到页，零大小分配也占一页
            let pages = layout.size().max(1).div_ceil(PAGE_SIZE);
            let virt = block.alloc(pages, layout.align()).ok_or(AllocError)?;

            let ptr = NonNull::new(virt.as_mut_ptr::<u8>()).ok_or(AllocError)?;
            Ok(NonNull::slice_from_raw_parts(ptr, layout.size()))
        }

        unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
            // SAFETY: Adapter 独占持有 BlockAllocator
            let block = unsafe { &mut *self.block.get() };

            // 用同一布局算回页数
            let pages = layout.size().max(1).div_ceil(PAGE_SIZE);
            block.free(VirtAddr::new(ptr.as_ptr() as usize), pages);
        }
    }

    impl PhysicalPageSource for Adapter {
        fn runs(&self) -> impl Iterator<Item = (Pfn, usize, bool)> {
            // SAFETY: Adapter 独占持有 BlockAllocator
            unsafe { (&*self.block.get()).runs() }
        }

        fn page_count(&self) -> usize {
            // SAFETY: Adapter 独占持有 BlockAllocator
            unsafe { (&*self.block.get()).page_count() }
        }

        fn bitmap_range(&self) -> (Pfn, usize) {
            // SAFETY: Adapter 独占持有 BlockAllocator
            unsafe { (&*self.block.get()).bitmap_range() }
        }
    }

    Adapter {
        block: UnsafeCell::new(block),
    }
}

/// 把 Buddy 适配成标准 Allocator
fn buddy_allocator(buddy: buddy::Buddy) -> impl Allocator {
    struct Adapter {
        buddy: UnsafeCell<buddy::Buddy>,
    }

    impl Adapter {
        /// 将分配布局转换为满足大小和对齐要求的 Buddy order
        ///
        /// 超过最大 order 时返回 None
        fn layout_order(layout: Layout) -> Option<usize> {
            let pages = layout.size().max(1).div_ceil(PAGE_SIZE);
            let align_pages = layout.align().max(PAGE_SIZE) / PAGE_SIZE;
            let needed = pages.max(align_pages).checked_next_power_of_two()?;
            let order = needed.trailing_zeros() as usize;
            (order <= buddy::MAX_ORDER).then_some(order)
        }
    }

    // SAFETY: Adapter 独占持有 Buddy
    unsafe impl Allocator for Adapter {
        fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
            let order = Self::layout_order(layout).ok_or(AllocError)?;
            // SAFETY: Adapter 独占持有 Buddy
            let buddy = unsafe { &mut *self.buddy.get() };
            let pfn = buddy.alloc(order).ok_or(AllocError)?;
            let addr = phys_to_virt(pfn.to_phys());
            let ptr = NonNull::new(addr.as_mut_ptr::<u8>()).ok_or(AllocError)?;
            Ok(NonNull::slice_from_raw_parts(ptr, layout.size()))
        }

        unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
            let order = Self::layout_order(layout).expect("invalid allocation layout");
            let virt = VirtAddr::new(ptr.as_ptr() as usize);
            let pfn = Pfn::from_phys(virt_to_phys(virt)).expect("unaligned allocation");
            // SAFETY: Adapter 独占持有 Buddy
            let buddy = unsafe { &mut *self.buddy.get() };
            buddy.free(pfn, order);
        }
    }

    Adapter {
        buddy: UnsafeCell::new(buddy),
    }
}

/// 把分配器对象放入自己分配的存储，并提升为 'static 引用
fn promote<A: Allocator + 'static>(allocator: A) -> &'static dyn Allocator {
    let memory = match allocator.allocate(Layout::new::<A>()) {
        Ok(memory) => memory,
        Err(_) => panic!("physical allocator storage allocation failed"),
    };
    let ptr = memory.as_ptr() as *mut u8 as *mut A;

    // SAFETY: 存储由该分配器自己分配为 Used 页，之后不会释放
    let allocator_ref: &'static dyn Allocator = unsafe {
        ptr.write(allocator);
        &*ptr
    };
    allocator_ref
}

/// 将选中的物理分配器发布为全局物理分配器
fn publish(allocator: &'static dyn Allocator) {
    if PHYSICAL_ALLOCATOR
        .set(SpinLockIrq::new(AllocatorRef(allocator)))
        .is_err()
    {
        panic!("physical allocator already initialized");
    }
}

/// 初始化物理页分配器子系统
pub fn init() -> Option<()> {
    let limit = physical_address_limit();
    let pages = usable_page_count();

    console::info!("Physical address limit: {:#x}", limit.as_usize());
    console::info!(
        "Usable memory: {} MiB, {} pages",
        pages * PAGE_SIZE / (1024 * 1024),
        pages
    );

    let bm = init_block_bitmap()?;
    let bitmap_bytes = bm.as_words().len() * 8;
    console::info!("Memblock bitmap {} KiB", bitmap_bytes.div_ceil(1024));

    let block = BlockAllocator::new(bm);
    console::flavor!("Memblock's hard at work!"; ">𖥦<");

    let allocator: &'static dyn Allocator = buddy::Buddy::new(early_allocator(block))
        .map_or_else(
            |early| {
                console::warn!("Buddy initialization failed"; "Buddy's having a bad day...");
                console::info!("selected physical allocator: early");
                console::flavor!("[Early] Oh... me?"; "₌᳐⦁֊⦁₌᳐੭💬");
                promote(early)
            },
            |buddy| {
                console::info!("selected physical allocator: Buddy");
                console::flavor!("[Buddy] Yayyy~!"; "˶ᗜᜊᗜ˶");
                promote(buddy_allocator(buddy))
            },
        );
    publish(allocator);
    console::flavor!("Memory manager's keeping house!"; "᳐˶ᵒ ᜊ ˂˶");
    Some(())
}
