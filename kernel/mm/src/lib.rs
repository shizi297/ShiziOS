#![no_std]

//! 内存管理

#[cfg(test)]
extern crate std;

mod allocator;
mod block;
mod buddy;
mod memory;
mod page_allocator;
mod slab;

use core::alloc::{AllocError, Layout};
use core::cell::UnsafeCell;

use arch_address::PhysAddr;

use boot::MemoryRegionKind;
use lf_bitmap::{Bitmap, One};

use block::BlockAllocator;

use crate::memory::{EarlyPageSource, PAGE_SIZE, Pfn, phys_from_hhdm_ptr, phys_to_virt};
use crate::page_allocator::{OwnedPage, PageAllocator};

pub use allocator::{
    AllocFlags, Anon, File, GlobalAllocator, KernelAllocator, Mmio, Phys, PhysAllocation,
};

/// 遍历引导信息内存映射，仅返回标记为 Usable 的可用物理内存区域，产出 (base, length)
fn usable_regions() -> impl Iterator<Item = (PhysAddr, usize)> {
    let info = boot::info();
    info.memory
        .map
        .iter()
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
        bm.range(start_pfn.as_usize(), end_pfn.as_usize())?
            .fill(false);
    }

    // 位图自身位于 usable 区，需要重新标记为占用
    let phys = phys_from_hhdm_ptr(bm.as_words().as_ptr() as *const u8);
    let bytes = bm.as_words().len() * 8;
    let bitmap_pages = bytes.div_ceil(PAGE_SIZE);
    let start_pfn = Pfn::from_phys(phys)?;
    let end_pfn = Pfn::new(start_pfn.as_usize() + bitmap_pages);
    bm.range(start_pfn.as_usize(), end_pfn.as_usize())?
        .fill(true);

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
            let bitmap: &'static mut [u64] =
                unsafe { core::slice::from_raw_parts_mut(addr.as_mut_ptr::<u64>(), bitmap_words) };

            let mut bm = Bitmap::init::<One>(bitmap, page_count)?;
            init_bitmap(&mut bm)?;

            return Some(bm);
        }
    }

    None
}

/// 把 BlockAllocator 适配成早期页来源
fn early_allocator(block: BlockAllocator) -> impl EarlyPageSource {
    struct Adapter {
        block: UnsafeCell<BlockAllocator>,
    }

    impl Adapter {
        fn layout_pages(layout: Layout) -> usize {
            layout.size().max(1).div_ceil(PAGE_SIZE)
        }
    }

    impl PageAllocator for Adapter {
        fn alloc(&self, layout: Layout) -> Result<OwnedPage, AllocError> {
            // SAFETY: Adapter 独占持有 BlockAllocator
            let block = unsafe { &mut *self.block.get() };

            let pages = Self::layout_pages(layout);
            let virt = block.alloc(pages, layout.align()).ok_or(AllocError)?;
            let phys = phys_from_hhdm_ptr(virt.as_mut_ptr::<u8>());
            let pfn = Pfn::from_phys(phys).ok_or(AllocError)?;

            // SAFETY: 刚刚分配了一组页，当前持有一份引用
            Ok(unsafe { OwnedPage::from_pfn(pfn, layout) })
        }

        unsafe fn retain(&self, pfn: Pfn, layout: Layout) -> OwnedPage {
            // SAFETY: Adapter 独占持有 BlockAllocator
            let block = unsafe { &mut *self.block.get() };
            let pages = Self::layout_pages(layout);

            block.retain(pfn, pages);

            // SAFETY: 调用者持有一份有效引用
            unsafe { OwnedPage::from_pfn(pfn, layout) }
        }

        unsafe fn release(&self, page: &OwnedPage) {
            // SAFETY: Adapter 独占持有 BlockAllocator
            let block = unsafe { &mut *self.block.get() };
            let pages = Self::layout_pages(page.layout());

            block.release(page.pfn(), pages);
        }

        fn refcount(&self, pfn: Pfn, _layout: Layout) -> u32 {
            // SAFETY: Adapter 独占持有 BlockAllocator
            let block = unsafe { &*self.block.get() };

            block.refcount(pfn)
        }
    }

    impl EarlyPageSource for Adapter {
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

        fn meta_range(&self) -> (Pfn, usize) {
            // SAFETY: Adapter 独占持有 BlockAllocator
            unsafe { (&*self.block.get()).meta_range() }
        }
    }

    Adapter {
        block: UnsafeCell::new(block),
    }
}

/// 把 Buddy 适配成页分配器
fn buddy_allocator(buddy: buddy::Buddy) -> impl PageAllocator {
    struct Adapter {
        buddy: UnsafeCell<buddy::Buddy>,
    }

    impl Adapter {
        /// 将分配布局的大小转换为 Buddy order
        ///
        /// 超过最大 order 时返回 None
        fn layout_order(layout: Layout) -> Option<usize> {
            let pages = layout.size().max(1).div_ceil(PAGE_SIZE);

            let needed = pages.checked_next_power_of_two()?;
            let order = needed.trailing_zeros() as usize;

            (order <= buddy::MAX_ORDER).then_some(order)
        }
    }

    impl PageAllocator for Adapter {
        fn alloc(&self, layout: Layout) -> Result<OwnedPage, AllocError> {
            let order = Self::layout_order(layout).ok_or(AllocError)?;
            let align_pages = layout.align().max(PAGE_SIZE) / PAGE_SIZE;
            let align_order = align_pages.trailing_zeros() as usize;

            // SAFETY: Adapter 独占持有 Buddy
            let buddy = unsafe { &mut *self.buddy.get() };
            let pfn = buddy.alloc(order, align_order).ok_or(AllocError)?;

            // SAFETY: 刚刚分配了一组页，当前持有一份引用
            Ok(unsafe { OwnedPage::from_pfn(pfn, layout) })
        }

        unsafe fn retain(&self, pfn: Pfn, layout: Layout) -> OwnedPage {
            let order = Self::layout_order(layout).expect("invalid allocation layout");

            // SAFETY: Adapter 独占持有 Buddy
            let buddy = unsafe { &mut *self.buddy.get() };
            buddy.retain(pfn, order);

            // SAFETY: 调用者持有一份有效引用
            unsafe { OwnedPage::from_pfn(pfn, layout) }
        }

        unsafe fn release(&self, page: &OwnedPage) {
            let order = Self::layout_order(page.layout()).expect("invalid allocation layout");

            // SAFETY: Adapter 独占持有 Buddy
            let buddy = unsafe { &mut *self.buddy.get() };
            buddy.free(page.pfn(), order);
        }

        fn refcount(&self, pfn: Pfn, _layout: Layout) -> u32 {
            // SAFETY: Adapter 独占持有 Buddy
            let buddy = unsafe { &*self.buddy.get() };

            buddy.refcount(pfn)
        }
    }

    Adapter {
        buddy: UnsafeCell::new(buddy),
    }
}

/// 把分配器对象放入自己被分配的存储，并提升为 'static 引用
fn promote<A: PageAllocator + 'static>(allocator: A) -> &'static dyn PageAllocator {
    let memory = match allocator.alloc(Layout::new::<A>()) {
        Ok(memory) => memory,
        Err(_) => panic!("page allocator storage allocation failed"),
    };

    let ptr = memory.hhdm().as_mut_ptr::<u8>() as *mut A;

    // SAFETY: 存储由该分配器自己分配为 Used 页，之后不会释放
    let allocator_ref: &'static dyn PageAllocator = unsafe {
        ptr.write(allocator);
        &*ptr
    };

    core::mem::forget(memory);
    allocator_ref
}

/// 初始化内存管理子系统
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

    let block = BlockAllocator::new(bm)?;

    console::flavor!("Memblock's hard at work!"; ">𖥦<");

    let allocator: &'static dyn PageAllocator = buddy::Buddy::new(early_allocator(block))
        .map_or_else(
            |early| {
                console::warn!("Buddy initialization failed"; "Buddy's having a bad day...");
                console::info!("selected early allocator");
                console::flavor!("[Early] Oh... me?"; "₌᳐⦁֊⦁₌᳐੭💬");
                promote(early)
            },
            |buddy| {
                console::info!("selected page allocator: Buddy");
                console::flavor!("[Buddy] Yayyy~!"; "˶ᗜᜊᗜ˶");
                promote(buddy_allocator(buddy))
            },
        );

    page_allocator::publish(allocator);

    console::info!("Slab classes: 16..2048 B");
    console::flavor!("[Slab] Tiny boxes, all tidy!"; "⁃ ⩊ ⁃");

    console::flavor!("Memory manager's keeping house!"; "᳐˶ᵒ ᜊ ˂˶");

    Some(())
}
