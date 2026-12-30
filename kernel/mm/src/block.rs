use core::mem::{align_of, size_of};
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering};

use arch_address::HhdmAddr;
use lf_bitmap::{Bitmap, Zero};

use crate::memory::{PAGE_SIZE, Pfn, phys_from_hhdm_ptr, phys_to_virt};

/// 从位图中分配连续页
fn alloc_from_bitmap(bm: &mut Bitmap<'static>, pages: usize, align: usize) -> Option<HhdmAddr> {
    if pages == 0 {
        return None;
    }

    let align_pages = align.max(PAGE_SIZE) / PAGE_SIZE;
    let mut run_start = 0;
    let mut run_len = 0;
    let mut start = None;

    'outer: for pos in bm.scan::<Zero>(0) {
        if run_len == 0 || pos != run_start + run_len {
            run_start = pos;
            run_len = 1;
        } else {
            run_len += 1;
        }

        while run_len >= pages {
            if run_start % align_pages == 0 {
                start = Some(run_start);
                break 'outer;
            }
            run_start += 1;
            run_len -= 1;
        }
    }

    let start = Pfn::new(start?);
    let end = start.as_usize() + pages;
    bm.range(start.as_usize(), end)?.fill(true);

    Some(phys_to_virt(start.to_phys()))
}

/// 页位图分配器
pub(crate) struct BlockAllocator {
    bm: Bitmap<'static>,
    refcounts: NonNull<AtomicU32>,
    meta_range: (Pfn, usize),
}

impl BlockAllocator {
    /// 创建页位图分配器
    ///
    /// 引用计数元数据从位图分配器自身申请
    pub(crate) fn new(mut bm: Bitmap<'static>) -> Option<Self> {
        let page_count = bm.bits();
        let bytes = page_count.checked_mul(size_of::<AtomicU32>())?;
        let pages = bytes.div_ceil(PAGE_SIZE);
        let addr = alloc_from_bitmap(&mut bm, pages, align_of::<AtomicU32>())?;
        let phys = phys_from_hhdm_ptr(addr.as_mut_ptr::<u8>());
        let start = Pfn::from_phys(phys)?;
        let refcounts = NonNull::new(addr.as_mut_ptr::<AtomicU32>())?;
        let mut allocator = Self {
            bm,
            refcounts,
            meta_range: (start, pages),
        };

        allocator.init_refcounts();
        Some(allocator)
    }

    /// 初始化每页引用计数
    fn init_refcounts(&mut self) {
        let refs = self.refcounts.as_ptr();

        for pfn in 0..self.bm.bits() {
            let used = self.bm.get(pfn).unwrap_or(false);
            let count = if used { 1 } else { 0 };

            // SAFETY: pfn 在引用计数数组范围内，数组尚未初始化元素
            unsafe {
                refs.add(pfn).write(AtomicU32::new(count));
            }
        }
    }

    /// 分配 pages 个连续页
    ///
    /// 成功时返回 HHDM 直接映射地址
    pub(crate) fn alloc(&mut self, pages: usize, align: usize) -> Option<HhdmAddr> {
        let addr = alloc_from_bitmap(&mut self.bm, pages, align)?;
        let pfn = Pfn::from_phys(phys_from_hhdm_ptr(addr.as_mut_ptr::<u8>()))?;

        self.set_refcounts(pfn, pages);
        Some(addr)
    }

    /// 将新分配范围的引用计数设为 1
    fn set_refcounts(&mut self, start: Pfn, pages: usize) {
        let refs = self.refcounts.as_ptr();

        for pfn in start.as_usize()..start.as_usize() + pages {
            // SAFETY: pfn 在引用计数数组范围内
            unsafe {
                refs.add(pfn).write(AtomicU32::new(1));
            }
        }
    }

    /// 增加一段页的引用计数
    pub(crate) fn retain(&mut self, start: Pfn, pages: usize) {
        let start = start.as_usize();
        let end = start.checked_add(pages).expect("retain: overflow");
        let refs = self.refcounts.as_ptr();

        assert!(end <= self.bm.bits(), "retain: out of range");

        for pfn in start..end {
            assert!(
                self.bm.get(pfn).unwrap_or(false),
                "retain: page not allocated"
            );
            assert!(!self.in_meta_range(pfn), "retain: metadata page");

            // SAFETY: pfn 在引用计数数组范围内且已初始化
            unsafe {
                (*refs.add(pfn)).fetch_add(1, Ordering::AcqRel);
            }
        }
    }

    /// 释放一段页的一份引用
    pub(crate) fn release(&mut self, start: Pfn, pages: usize) {
        let start = start.as_usize();
        let end = start.checked_add(pages).expect("release: overflow");
        let refs = self.refcounts.as_ptr();

        assert!(end <= self.bm.bits(), "release: out of range");

        for pfn in start..end {
            assert!(
                self.bm.get(pfn).unwrap_or(false),
                "release: page not allocated"
            );
            assert!(!self.in_meta_range(pfn), "release: metadata page");

            // SAFETY: pfn 在引用计数数组范围内且已初始化
            let old = unsafe { (*refs.add(pfn)).fetch_sub(1, Ordering::AcqRel) };

            match old {
                0 => panic!("release: invalid reference count"),
                1 => {
                    self.bm
                        .range(pfn, pfn + 1)
                        .expect("release: invalid range")
                        .fill(false);
                }
                _ => {}
            }
        }
    }

    /// 查询一页的引用计数
    #[allow(dead_code)]
    pub(crate) fn refcount(&self, pfn: Pfn) -> u32 {
        let pfn = pfn.as_usize();

        assert!(
            self.bm.get(pfn).unwrap_or(false),
            "refcount: page not allocated"
        );
        assert!(!self.in_meta_range(pfn), "refcount: metadata page");

        // SAFETY: pfn 在引用计数数组范围内且已初始化
        unsafe { (*self.refcounts.as_ptr().add(pfn)).load(Ordering::Acquire) }
    }

    /// 判断页号是否落在分配器元数据范围内
    fn in_meta_range(&self, pfn: usize) -> bool {
        let (start, count) = self.meta_range;
        pfn >= start.as_usize() && pfn < start.as_usize() + count
    }

    /// 返回额外元数据占用的物理页范围
    pub(crate) fn meta_range(&self) -> (Pfn, usize) {
        self.meta_range
    }
}

/// 位图中的连续页范围迭代器
struct BlockMapRuns<'a> {
    bm: &'a Bitmap<'static>,
    next: usize,
}

impl Iterator for BlockMapRuns<'_> {
    type Item = (Pfn, usize, bool);

    fn next(&mut self) -> Option<Self::Item> {
        let bits = self.bm.bits();

        if self.next >= bits {
            return None;
        }

        let start = self.next;
        let free = !self.bm.get(start).unwrap_or(true);
        self.next += 1;

        while self.next < bits {
            let next_free = !self.bm.get(self.next).unwrap_or(true);

            if next_free != free {
                break;
            }
            self.next += 1;
        }

        Some((Pfn::new(start), self.next - start, free))
    }
}

impl BlockAllocator {
    /// 返回位图中的连续页范围
    pub(crate) fn runs(&self) -> impl Iterator<Item = (Pfn, usize, bool)> {
        BlockMapRuns {
            bm: &self.bm,
            next: 0,
        }
    }

    /// 返回页位图覆盖的总页数
    pub(crate) fn page_count(&self) -> usize {
        self.bm.bits()
    }

    /// 返回位图自身占用的页范围
    pub(crate) fn bitmap_range(&self) -> (Pfn, usize) {
        let phys = phys_from_hhdm_ptr(self.bm.as_words().as_ptr() as *const u8);
        let pages = (self.bm.as_words().len() * 8).div_ceil(PAGE_SIZE);
        (
            Pfn::from_phys(phys).expect("bitmap must be page aligned"),
            pages,
        )
    }
}
