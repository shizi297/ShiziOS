use core::alloc::Layout;
use core::mem::{align_of, size_of};
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering};

use crate::memory::{EarlyPageSource, Pfn};
use crate::page_allocator::{OwnedPage, PageAllocator};

/// 页是否允许被释放
pub(crate) enum MayReturnToFreeList {
    No,
    Yes,
}

/// 物理页的分配状态
pub(crate) enum PageEntry {
    /// 空闲页
    Free {
        next: Option<Pfn>,
        prev: Option<Pfn>,
    },
    /// 使用中的页
    Used {
        ref_count: AtomicU32,
        may_return: MayReturnToFreeList,
    },
}

/// Buddy 支持的最大 order
pub(crate) const MAX_ORDER: usize = 12;

/// 物理页 buddy 分配器
pub(crate) struct Buddy {
    entries: NonNull<PageEntry>,
    page_count: usize,
    free_lists: [Option<Pfn>; MAX_ORDER + 1],
}

/// 单个 order 的空闲块迭代器
struct FreeListIter<'a> {
    buddy: &'a Buddy,
    current: Option<Pfn>,
}

impl Iterator for FreeListIter<'_> {
    type Item = Pfn;

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.current?;

        // SAFETY: current 是空闲链表中的页号，位于元数据数组范围内
        let entry = unsafe { &*self.buddy.entry(current.as_usize()) };

        match entry {
            PageEntry::Free { next, .. } => {
                self.current = *next;
                Some(current)
            }
            PageEntry::Used { .. } => {
                self.current = None;
                None
            }
        }
    }
}

impl Buddy {
    /// 分配页元数据数组及其布局
    fn allocate_metadata<A: EarlyPageSource>(
        allocator: &A,
        page_count: usize,
    ) -> Option<(NonNull<PageEntry>, OwnedPage, Layout)> {
        if page_count == 0 {
            return None;
        }

        // 按页数算出 PageEntry 数组大小
        let size = page_count.checked_mul(size_of::<PageEntry>())?;
        let layout = Layout::from_size_align(size, align_of::<PageEntry>()).ok()?;

        let memory = allocator.alloc(layout).ok()?;
        let ptr = memory.hhdm().as_mut_ptr::<u8>() as *mut PageEntry;

        // 构造全部 Free，保证数组里没有未初始化元素
        for pfn in 0..page_count {
            // SAFETY: 数组刚分配，写入每个 PageEntry
            unsafe {
                ptr.add(pfn).write(PageEntry::Free {
                    next: None,
                    prev: None,
                });
            }
        }

        Some((NonNull::new(ptr)?, memory, layout))
    }

    /// 创建物理页 Buddy 分配器
    ///
    /// 初始化失败时返回原分配器
    pub(crate) fn new<A: EarlyPageSource>(allocator: A) -> Result<Self, A> {
        let page_count = allocator.page_count();

        // 元数据占用的页必须在读取 runs 前分配好
        let (ptr, metadata, layout) = match Self::allocate_metadata(&allocator, page_count) {
            Some(metadata) => metadata,
            None => return Err(allocator),
        };

        // 初始化失败时需要撤销元数据，因此把后续步骤包在可回滚的闭包里
        let result = (|| -> Option<Self> {
            for (start, count, is_free) in allocator.runs() {
                let start = start.as_usize();
                let end = start.checked_add(count)?;

                if end > page_count {
                    return None;
                }

                // 将源提供的范围状态写入对应页元数据
                for pfn in start..end {
                    let entry = if is_free {
                        PageEntry::Free {
                            next: None,
                            prev: None,
                        }
                    } else {
                        // 源只提供空闲状态，非空闲页一律按保留页处理
                        PageEntry::Used {
                            ref_count: AtomicU32::new(1),
                            may_return: MayReturnToFreeList::No,
                        }
                    };

                    // SAFETY: 每个页号只写入一次，且范围已检查
                    unsafe {
                        ptr.as_ptr().add(pfn).write(entry);
                    }
                }
            }

            // 源分配器自身占用的页重新标记为 Free
            let (start, count) = allocator.bitmap_range();
            let usize_start = start.as_usize();
            let usize_end = usize_start.checked_add(count)?;

            if usize_end > page_count {
                return None;
            }

            for pfn in usize_start..usize_end {
                // SAFETY: 源自身页范围已检查
                unsafe {
                    ptr.as_ptr().add(pfn).write(PageEntry::Free {
                        next: None,
                        prev: None,
                    });
                }
            }

            // 位图分配器的额外元数据在 Buddy 接管后也可以释放
            let (start, count) = allocator.meta_range();
            let usize_start = start.as_usize();
            let usize_end = usize_start.checked_add(count)?;

            if usize_end > page_count {
                return None;
            }

            for pfn in usize_start..usize_end {
                // SAFETY: 源自身页范围已检查
                unsafe {
                    ptr.as_ptr().add(pfn).write(PageEntry::Free {
                        next: None,
                        prev: None,
                    });
                }
            }

            let mut buddy = Self {
                entries: ptr,
                page_count,
                free_lists: [None; MAX_ORDER + 1],
            };

            buddy.build_free_lists()?;
            Some(buddy)
        })();

        // 初始化失败时释放元数据并还原源分配器
        match result {
            Some(buddy) => {
                core::mem::forget(metadata);
                console::info!("Buddy max_order: {}", MAX_ORDER);
                console::info!("Buddy metadata: {} KiB", layout.size().div_ceil(1024));
                Ok(buddy)
            }
            None => {
                // SAFETY: metadata 来自当前早期分配器的 alloc
                unsafe { allocator.release(metadata.pfn(), layout) };
                core::mem::forget(metadata);
                Err(allocator)
            }
        }
    }

    /// 增加一段连续页的引用计数
    pub(crate) fn retain(&mut self, pfn: Pfn, order: usize) {
        assert!(order <= MAX_ORDER, "retain: invalid order");
        let pages = 1usize << order;
        let start = pfn.as_usize();
        assert!(start & (pages - 1) == 0, "retain: unaligned block");
        let end = start.checked_add(pages).expect("retain: overflow");
        assert!(end <= self.page_count, "retain: out of range");

        for current in start..end {
            // SAFETY: current 在数组范围内
            let entry = unsafe { &mut *self.entry_mut(current) };

            match entry {
                PageEntry::Used {
                    ref_count,
                    may_return: MayReturnToFreeList::Yes,
                } => {
                    ref_count.fetch_add(1, Ordering::AcqRel);
                }
                PageEntry::Used {
                    may_return: MayReturnToFreeList::No,
                    ..
                } => panic!("retain: reserved page"),
                PageEntry::Free { .. } => panic!("retain: page not allocated"),
            }
        }
    }

    /// 查询一页当前持有的引用数
    pub(crate) fn refcount(&self, pfn: Pfn) -> u32 {
        assert!(pfn.as_usize() < self.page_count, "refcount: out of range");

        // SAFETY: pfn 在数组范围内
        let entry = unsafe { &*self.entry(pfn.as_usize()) };

        match entry {
            PageEntry::Used { ref_count, .. } => ref_count.load(Ordering::Acquire),
            PageEntry::Free { .. } => panic!("refcount: page not allocated"),
        }
    }

    /// 按 order 分配连续物理页
    pub(crate) fn alloc(&mut self, order: usize, align_order: usize) -> Option<Pfn> {
        if order > MAX_ORDER {
            return None;
        }

        for current_order in order..=MAX_ORDER {
            let found = {
                let mut free_blocks = self.free_blocks(current_order);

                if current_order >= align_order {
                    free_blocks.next()
                } else {
                    free_blocks.find(|pfn| pfn.as_usize().trailing_zeros() as usize >= align_order)
                }
            };

            let Some(base) = found else {
                continue;
            };

            self.remove_free(base, current_order);

            // 找到的块可能比目标更大
            // 逐级拆到目标 order，保留左半块
            self.split_blocks(base, current_order, order);

            let pages = 1usize << order;
            // 整块标记为已分配
            for pfn in base.as_usize()..base.as_usize() + pages {
                // SAFETY: pfn 在元数据数组范围内
                unsafe {
                    self.entry_mut(pfn).write(PageEntry::Used {
                        ref_count: AtomicU32::new(1),
                        may_return: MayReturnToFreeList::Yes,
                    });
                }
            }

            return Some(base);
        }

        None
    }

    /// 释放 order 个连续物理页
    ///
    /// 非法释放或释放保留页会 panic
    pub(crate) fn free(&mut self, pfn: Pfn, order: usize) {
        assert!(order <= MAX_ORDER, "free: invalid order");
        let pages = 1usize << order;
        let start = pfn.as_usize();
        assert!(start & (pages - 1) == 0, "free: unaligned block");
        let end = start.checked_add(pages).expect("free: overflow");
        assert!(end <= self.page_count, "free: out of range");

        // 保留页不能释放，重复释放也不能接受
        for current in start..end {
            // SAFETY: current 在数组范围内
            let entry = unsafe { &*self.entry(current) };

            match entry {
                PageEntry::Used {
                    may_return: MayReturnToFreeList::Yes,
                    ..
                } => {}
                PageEntry::Used {
                    may_return: MayReturnToFreeList::No,
                    ..
                } => {
                    panic!("free: reserved page");
                }
                PageEntry::Free { .. } => panic!("free: page not allocated"),
            }
        }

        let mut all_released = true;

        for current in start..end {
            // SAFETY: current 在数组范围内
            let entry = unsafe { &mut *self.entry_mut(current) };
            let PageEntry::Used {
                ref_count,
                may_return: MayReturnToFreeList::Yes,
            } = entry
            else {
                unreachable!()
            };
            let old = ref_count.fetch_sub(1, Ordering::AcqRel);

            match old {
                0 => panic!("free: invalid reference count"),
                1 => {
                    *entry = PageEntry::Free {
                        next: None,
                        prev: None,
                    };
                }
                _ => all_released = false,
            }
        }

        if all_released {
            // 合并后的块插入最终 order 的链表
            let (base, merged_order) = self.merge_blocks(start, order);
            self.insert_free(Pfn::new(base), merged_order);
        } else {
            self.rebuild_free_lists()
                .expect("free: rebuilding free lists failed");
        }
    }

    fn rebuild_free_lists(&mut self) -> Option<()> {
        self.free_lists = [None; MAX_ORDER + 1];
        self.build_free_lists()
    }

    /// 将一个空闲块拆成两个低一阶的块
    fn split_block(&mut self, base: Pfn, order: usize) {
        let child_order = order - 1;
        // 左半块保留在 base，右半块进入低一阶空闲链表
        let upper = Pfn::new(base.as_usize() + (1usize << child_order));
        self.insert_free(upper, child_order);
    }

    /// 把块拆到目标 order
    fn split_blocks(&mut self, base: Pfn, from_order: usize, to_order: usize) {
        let mut order = from_order;
        // 每次只拆一层，直到达到目标 order
        while order > to_order {
            self.split_block(base, order);
            order -= 1;
        }
    }

    /// 合并一对 buddy，无法合并时返回 None
    fn merge_block(&mut self, base: usize, order: usize) -> Option<(usize, usize)> {
        if order >= MAX_ORDER {
            return None;
        }

        // buddy 必须完整落入物理页范围且全部空闲
        let buddy = base ^ (1usize << order);
        let buddy_end = buddy.checked_add(1usize << order)?;

        if buddy_end > self.page_count {
            return None;
        }

        if !self.is_block_free(buddy, 1usize << order) {
            return None;
        }

        // 合并前把 buddy 从空闲链表移除
        self.remove_free(Pfn::new(buddy), order);
        Some((base.min(buddy), order + 1))
    }

    /// 尽可能向上合并 buddy
    fn merge_blocks(&mut self, base: usize, order: usize) -> (usize, usize) {
        let mut base = base;
        let mut order = order;
        // 合并后继续尝试更高 order
        while let Some(merged) = self.merge_block(base, order) {
            // 合并后的块基址取较小地址
            base = merged.0;
            order = merged.1;
        }
        (base, order)
    }

    /// 按当前页状态建立各 order 的空闲链表
    fn build_free_lists(&mut self) -> Option<()> {
        let mut pfn = 0;
        // 跳过使用页，寻找下一段连续空闲范围
        while pfn < self.page_count {
            // SAFETY: pfn 在数组范围内
            if !matches!(unsafe { &*self.entry(pfn) }, PageEntry::Free { .. }) {
                pfn += 1;
                continue;
            }

            let start = pfn;
            // 连续 Free 页组成一个空闲范围
            while pfn < self.page_count
                && matches!(unsafe { &*self.entry(pfn) }, PageEntry::Free { .. })
            {
                pfn += 1;
            }
            self.add_free_range(start, pfn - start)?;
        }
        Some(())
    }

    /// 将空闲范围切成对齐块并加入空闲链表
    fn add_free_range(&mut self, start: usize, count: usize) -> Option<()> {
        let end = start.checked_add(count)?;
        let mut pos = start;

        while pos < end {
            let remaining = end - pos;
            // 选择地址对齐且不超过剩余空间的最大块
            let mut block_order = 0;

            while block_order < MAX_ORDER {
                let next_order = block_order + 1;
                let block_pages = 1usize << next_order;

                if pos % block_pages != 0 || block_pages > remaining {
                    break;
                }
                block_order = next_order;
            }

            let pages = 1usize << block_order;
            // 块内每一页都必须是 Free
            for pfn in pos..pos + pages {
                // SAFETY: pfn 在数组范围内
                unsafe {
                    self.entry_mut(pfn).write(PageEntry::Free {
                        next: None,
                        prev: None,
                    });
                }
            }
            self.insert_free(Pfn::new(pos), block_order);
            pos += pages;
        }
        Some(())
    }

    /// 判断一段物理页是否全部空闲
    fn is_block_free(&self, start: usize, pages: usize) -> bool {
        // 越界或不是整段 Free 都不能合并
        start + pages <= self.page_count
            && (start..start + pages)
                .all(|pfn| matches!(unsafe { &*self.entry(pfn) }, PageEntry::Free { .. }))
    }

    /// 返回指定 order 中空闲块的迭代器
    fn free_blocks(&self, order: usize) -> FreeListIter<'_> {
        FreeListIter {
            buddy: self,
            current: self.free_lists[order],
        }
    }

    /// 把空闲块插入指定 order 的空闲链表
    fn insert_free(&mut self, pfn: Pfn, order: usize) {
        let old = self.free_lists[order];
        // SAFETY: pfn 是有效空闲块基址
        let entry = unsafe { &mut *self.entry_mut(pfn.as_usize()) };

        if let PageEntry::Free { next, prev } = entry {
            *next = old;
            *prev = None;
        } else {
            panic!("insert_free: page not free");
        }

        // 新空闲页索引成为链表头，旧头索引成为其后继
        if let Some(old) = old {
            // SAFETY: old 是有效空闲块基址
            let old_entry = unsafe { &mut *self.entry_mut(old.as_usize()) };

            if let PageEntry::Free { prev, .. } = old_entry {
                *prev = Some(pfn);
            }
        }
        self.free_lists[order] = Some(pfn);
    }

    /// 从指定 order 的空闲链表移除块
    fn remove_free(&mut self, pfn: Pfn, order: usize) {
        // SAFETY: pfn 是有效空闲块基址
        let entry = unsafe { &mut *self.entry_mut(pfn.as_usize()) };
        let (next, prev) = match entry {
            PageEntry::Free { next, prev } => (*next, *prev),
            PageEntry::Used { .. } => panic!("remove_free: page not free"),
        };

        // 更新页元数据中的前驱/后继索引，或更新链表头
        if let Some(prev) = prev {
            // SAFETY: prev 是有效空闲块基址
            let prev_entry = unsafe { &mut *self.entry_mut(prev.as_usize()) };

            if let PageEntry::Free {
                next: prev_next, ..
            } = prev_entry
            {
                *prev_next = next;
            }
        } else {
            self.free_lists[order] = next;
        }

        if let Some(next) = next {
            // SAFETY: next 是有效空闲块基址
            let next_entry = unsafe { &mut *self.entry_mut(next.as_usize()) };

            if let PageEntry::Free {
                prev: next_prev, ..
            } = next_entry
            {
                *next_prev = prev;
            }
        }
    }

    /// 返回指定页的只读元数据指针
    unsafe fn entry(&self, pfn: usize) -> *const PageEntry {
        // SAFETY: 调用者保证 pfn 在数组范围内
        unsafe { self.entries.as_ptr().add(pfn) }
    }

    /// 返回指定页的可写元数据指针
    unsafe fn entry_mut(&self, pfn: usize) -> *mut PageEntry {
        // SAFETY: 调用者保证 pfn 在数组范围内
        unsafe { self.entries.as_ptr().add(pfn) }
    }
}
