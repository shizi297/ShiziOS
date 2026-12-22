use arch_api::VirtAddr;
use lf_bitmap::{Bitmap, Zero};

use crate::memory::{PAGE_SIZE, Pfn, phys_to_virt, virt_to_phys};

/// 页位图分配器
pub(crate) struct BlockAllocator {
    bm: Bitmap<'static>,
}

impl BlockAllocator {
    /// 创建页位图分配器
    pub(crate) fn new(bm: Bitmap<'static>) -> Self {
        Self { bm }
    }

    /// 分配 pages 个连续页
    ///
    /// 成功时返回 HHDM 直接映射地址
    pub(crate) fn alloc(&mut self, pages: usize, align: usize) -> Option<VirtAddr> {
        if pages == 0 {
            return None;
        }

        let align_pages = align.max(PAGE_SIZE) / PAGE_SIZE;
        let mut run_start = 0;
        let mut run_len = 0;
        let mut start = None;

        'outer: for pos in self.bm.scan::<Zero>(0) {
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
        self.bm.range(start.as_usize(), end)?.fill(true);

        Some(phys_to_virt(start.to_phys()))
    }

    /// 释放 pages 个连续页
    ///
    /// addr 必须来自 alloc，非法释放直接 panic
    pub(crate) fn free(&mut self, addr: VirtAddr, pages: usize) {
        // 虚拟地址还原成物理页号
        let phys = virt_to_phys(addr);
        let start = Pfn::from_phys(phys).expect("free: unaligned address");

        let start = start.as_usize();
        let end = start + pages;
        assert!(end <= self.bm.bits(), "free: out of range");

        // 任一页未分配都视为非法释放
        for pfn in start..end {
            assert!(
                self.bm.get(pfn).unwrap_or(false),
                "free: page not allocated"
            );
        }

        self.bm
            .range(start, end)
            .expect("free: invalid range")
            .fill(false);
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
        let virt = VirtAddr::new(self.bm.as_words().as_ptr() as usize);
        let phys = virt_to_phys(virt);
        let pages = (self.bm.as_words().len() * 8).div_ceil(PAGE_SIZE);
        (
            Pfn::from_phys(phys).expect("bitmap must be page aligned"),
            pages,
        )
    }
}
