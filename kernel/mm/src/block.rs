use arch::VirtAddr;
use lf_bitmap::{Bitmap, Zero};

use crate::memory::{Pfn, PAGE_SIZE, phys_to_virt, virt_to_phys};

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
            assert!(self.bm.get(pfn).unwrap_or(false), "free: page not allocated");
        }

        self.bm.range(start, end).expect("free: invalid range").fill(false);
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
        BlockMapRuns { bm: &self.bm, next: 0 }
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
        (Pfn::from_phys(phys).expect("bitmap must be page aligned"), pages)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    /// 用宿主堆构造 'static 位图存储
    fn test_bitmap(words: usize) -> Bitmap<'static> {
        let buf: &'static mut [u64] =
            Box::leak(vec![0u64; words].into_boxed_slice());
        Bitmap::init::<Zero>(buf, words * 64).unwrap()
    }

    fn block(words: usize) -> BlockAllocator {
        BlockAllocator::new(test_bitmap(words))
    }

    #[test]
    fn alloc_contiguous_and_free() {
        let mut block = block(2);

        let addr = block.alloc(2, PAGE_SIZE).unwrap();
        assert_eq!(addr.as_usize(), 0);

        // 释放后应能再次分配同一段连续页
        block.free(addr, 2);
        assert!(block.alloc(2, PAGE_SIZE).is_some());
    }

    #[test]
    fn alloc_skips_used_pages() {
        let mut bm = test_bitmap(2);
        bm.set(0, true).unwrap();
        bm.set(1, true).unwrap();

        let mut block = BlockAllocator::new(bm);
        // 前两页被占用，连续两页应从 PFN 2 开始
        let addr = block.alloc(2, PAGE_SIZE).unwrap();
        assert_eq!(addr.as_usize(), 2 * PAGE_SIZE);
    }

    #[test]
    #[should_panic(expected = "out of range")]
    fn free_out_of_range_panics() {
        let mut block = block(1);
        block.free(VirtAddr::new(100 * PAGE_SIZE), 1);
    }

    #[test]
    #[should_panic(expected = "page not allocated")]
    fn free_already_free_panics() {
        let mut block = block(1);
        block.free(VirtAddr::new(0), 1);
    }

    #[test]
    fn alloc_zero_pages_fails() {
        let mut block = block(1);
        assert!(block.alloc(0, PAGE_SIZE).is_none());
    }

    #[test]
    fn alloc_spans_whole_words() {
        let mut block = block(2);
        // 65 页跨过单个 u64 位图字
        let addr = block.alloc(65, PAGE_SIZE).unwrap();
        assert_eq!(addr.as_usize(), 0);
    }

    #[test]
    fn alloc_fails_without_contiguous_run() {
        let mut bm = test_bitmap(1);
        bm.range(0, 64).unwrap().fill(true);

        let mut block = BlockAllocator::new(bm);
        assert!(block.alloc(1, PAGE_SIZE).is_none());
    }

    #[test]
    fn alloc_more_than_capacity_fails() {
        let mut block = block(1);
        assert!(block.alloc(65, PAGE_SIZE).is_none());
    }

    #[test]
    fn free_then_reuse_same_pages() {
        let mut block = block(2);

        let addr = block.alloc(2, PAGE_SIZE).unwrap();
        block.free(addr, 2);

        // 释放后的范围应能再次分配
        let again = block.alloc(2, PAGE_SIZE).unwrap();
        assert_eq!(again.as_usize(), 0);
    }

    #[test]
    #[should_panic(expected = "unaligned")]
    fn free_unaligned_panics() {
        let mut block = block(1);
        block.free(VirtAddr::new(1), 1);
    }

    #[test]
    fn alloc_respects_alignment() {
        let mut block = block(8);
        block.alloc(1, PAGE_SIZE).unwrap();

        // 0 页已占用，下一个 4 页对齐起点是 4
        let addr = block.alloc(1, 4 * PAGE_SIZE).unwrap();
        assert_eq!(addr.as_usize(), 4 * PAGE_SIZE);
    }

    // backing 模拟物理内存，addr 是其中的偏移
    fn fill_block(backing: &mut [u8], addr: VirtAddr, pages: usize, pattern: u8) {
        for i in 0..pages {
            let off = addr.as_usize() + i * PAGE_SIZE;
            backing[off..off + PAGE_SIZE].fill(pattern);
        }
    }

    fn check_block(backing: &[u8], addr: VirtAddr, pages: usize, pattern: u8) {
        for i in 0..pages {
            let off = addr.as_usize() + i * PAGE_SIZE;
            assert!(
                backing[off..off + PAGE_SIZE].iter().all(|&b| b == pattern),
                "page data corrupted at offset {}",
                off,
            );
        }
    }

    #[test]
    fn data_survives_other_allocations_and_free() {
        let mut backing = vec![0u8; 8 * PAGE_SIZE];
        let mut block = block(8);

        // 保留块作为最终校验基准
        let keep = block.alloc(1, PAGE_SIZE).unwrap();
        fill_block(&mut backing, keep, 1, 0xAA);

        let temp = block.alloc(1, PAGE_SIZE).unwrap();
        fill_block(&mut backing, temp, 1, 0xBB);

        block.free(temp, 1);

        // 释放的块会被下一次分配复用
        let reuse = block.alloc(1, PAGE_SIZE).unwrap();
        fill_block(&mut backing, reuse, 1, 0xCC);

        check_block(&backing, keep, 1, 0xAA);
        check_block(&backing, reuse, 1, 0xCC);
    }

    struct LiveBlock {
        addr: VirtAddr,
        pages: usize,
        pattern: u8,
    }

    #[test]
    fn stress_alloc_free_preserves_live_data() {
        let total_pages = 64;
        let mut backing = vec![0u8; total_pages * PAGE_SIZE];
        let mut block = block(total_pages);
        let mut live: Vec<LiveBlock> = Vec::new();

        // 分配不同大小的块并写入唯一 pattern
        for i in 0..24 {
            let pages = 1 + i % 3;
            let addr = block.alloc(pages, PAGE_SIZE).unwrap();
            let pattern = (i * 37 + 11) as u8;
            fill_block(&mut backing, addr, pages, pattern);
            live.push(LiveBlock { addr, pages, pattern });
        }

        // 释放一部分，制造空闲空洞
        for idx in (0..live.len()).rev() {
            if idx % 3 == 0 {
                let item = live.remove(idx);
                block.free(item.addr, item.pages);
            }
        }

        for i in 0..12 {
            let pages = 1 + i % 2;
            let addr = block.alloc(pages, PAGE_SIZE).unwrap();
            let pattern = (i * 53 + 7) as u8;
            fill_block(&mut backing, addr, pages, pattern);
            live.push(LiveBlock { addr, pages, pattern });
        }

        for idx in (0..live.len()).rev() {
            if idx % 5 == 0 {
                let item = live.remove(idx);
                block.free(item.addr, item.pages);
            }
        }

        // 后续分配不能破坏仍存活的块
        for item in &live {
            check_block(&backing, item.addr, item.pages, item.pattern);
        }

        for item in live {
            block.free(item.addr, item.pages);
        }

        assert!(block.alloc(1, PAGE_SIZE).is_some());
    }
}
