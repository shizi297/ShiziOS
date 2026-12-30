use core::alloc::{AllocError, Allocator, Layout};
use core::marker::PhantomData;
use core::mem::{align_of, size_of};
use core::ptr::{self, NonNull};

use lf_sync_irq::SpinLockIrq;

use crate::memory::{Pfn, phys_from_hhdm_ptr};
use crate::page_allocator::{self, OwnedPage};

/// 一类小对象的槽位大小
pub(crate) trait ObjectSize {
    const SIZE: usize;
}

/// 位于 slab 块尾的块元数据区
///
/// 对象槽位从块基址开始，块元数据区位于块尾
#[repr(C)]
struct SlabBlockMeta<G: ObjectSize> {
    prev: Option<NonNull<SlabBlockMeta<G>>>,
    next: Option<NonNull<SlabBlockMeta<G>>>,
    /// 空闲对象链表的头
    free: Option<NonNull<u8>>,
    /// 已分配对象数量
    inuse: usize,
    _class: PhantomData<G>,
}

/// 完全空的 slab 块链表
struct EmptyList<G: ObjectSize> {
    head: Option<NonNull<SlabBlockMeta<G>>>,
    count: usize,
}

impl<G: ObjectSize> EmptyList<G> {
    const fn new() -> Self {
        Self {
            head: None,
            count: 0,
        }
    }

    /// 返回链表头块
    fn front(&self) -> Option<NonNull<SlabBlockMeta<G>>> {
        self.head
    }

    /// 返回链表中的块数
    fn len(&self) -> usize {
        self.count
    }

    /// 把块加入链表头
    ///
    /// # Safety
    ///
    /// 调用者持有 slab 锁，`block` 是存活块且当前不在任何链表
    unsafe fn push(&mut self, block: NonNull<SlabBlockMeta<G>>) {
        // SAFETY: block 是存活的块元数据区，调用者持有 slab 锁
        let meta = unsafe { &mut *block.as_ptr() };
        let head = self.head;

        meta.prev = None;
        meta.next = head;

        if let Some(first) = head {
            // SAFETY: first 是同一列表中存活的块元数据区
            let first = unsafe { &mut *first.as_ptr() };
            first.prev = Some(block);
        }

        self.head = Some(block);
        self.count += 1;
    }

    /// 从链表摘除块并清空其前后指针
    ///
    /// # Safety
    ///
    /// 调用者持有 slab 锁，`block` 是存活块且当前在该链表中
    unsafe fn unlink(&mut self, block: NonNull<SlabBlockMeta<G>>) {
        // SAFETY: block 当前在该列表中，调用者持有 slab 锁
        let meta = unsafe { &mut *block.as_ptr() };
        let prev = meta.prev;
        let next = meta.next;

        if let Some(prev) = prev {
            // SAFETY: prev 是同一列表中存活的块元数据区
            let prev = unsafe { &mut *prev.as_ptr() };
            prev.next = next;
        } else {
            self.head = next;
        }

        if let Some(next) = next {
            // SAFETY: next 是同一列表中存活的块元数据区
            let next = unsafe { &mut *next.as_ptr() };
            next.prev = prev;
        }

        meta.prev = None;
        meta.next = None;

        self.count -= 1;
    }
}

/// 块所在的链表
#[derive(Clone, Copy)]
enum BlockListKind {
    Partial,
    Full,
}

struct State<G: ObjectSize> {
    partial: Option<NonNull<SlabBlockMeta<G>>>,
    full: Option<NonNull<SlabBlockMeta<G>>>,
    empty: EmptyList<G>,
}

impl<G: ObjectSize> State<G> {
    const fn new() -> Self {
        Self {
            partial: None,
            full: None,
            empty: EmptyList::new(),
        }
    }

    /// 把块加入指定链表头
    fn push_block(&mut self, kind: BlockListKind, block: NonNull<SlabBlockMeta<G>>) {
        let head = match kind {
            BlockListKind::Partial => &mut self.partial,
            BlockListKind::Full => &mut self.full,
        };

        // SAFETY: block 是存活的块元数据区，调用者持有 slab 锁
        let meta = unsafe { &mut *block.as_ptr() };
        meta.prev = None;
        meta.next = *head;

        if let Some(first) = *head {
            // SAFETY: first 是同一列表中存活的块元数据区
            let first = unsafe { &mut *first.as_ptr() };
            first.prev = Some(block);
        }

        *head = Some(block);
    }

    /// 从指定链表摘除块并清空其前后指针
    fn unlink_block(&mut self, kind: BlockListKind, block: NonNull<SlabBlockMeta<G>>) {
        let head = match kind {
            BlockListKind::Partial => &mut self.partial,
            BlockListKind::Full => &mut self.full,
        };

        // SAFETY: block 当前在该列表中，调用者持有 slab 锁
        let meta = unsafe { &mut *block.as_ptr() };
        let prev = meta.prev;
        let next = meta.next;

        if let Some(prev) = prev {
            // SAFETY: prev 是同一列表中存活的块元数据区
            let prev = unsafe { &mut *prev.as_ptr() };
            prev.next = next;
        } else {
            *head = next;
        }

        if let Some(next) = next {
            // SAFETY: next 是同一列表中存活的块元数据区
            let next = unsafe { &mut *next.as_ptr() };
            next.prev = prev;
        }

        meta.prev = None;
        meta.next = None;
    }

    /// 从 partial 或全空块中取出一个满足对齐的对象
    fn allocate(&mut self, align: usize) -> Option<NonNull<u8>> {
        let mut current = self.partial;

        while let Some(block) = current {
            // SAFETY: block 在 partial 列表中，调用者持有 slab 锁
            let (next, object, full) = unsafe {
                let meta = &mut *block.as_ptr();
                let next = meta.next;

                let object = meta.take_object(align);
                let full = meta.inuse == Slab::<G>::CAPACITY;

                (next, object, full)
            };

            if let Some(object) = object {
                if full {
                    self.unlink_block(BlockListKind::Partial, block);
                    self.push_block(BlockListKind::Full, block);
                }

                return Some(object);
            }

            current = next;
        }

        let mut current = self.empty.front();

        while let Some(block) = current {
            // SAFETY: block 在 empty 列表中，调用者持有 slab 锁
            let (next, object, full) = unsafe {
                let meta = &mut *block.as_ptr();
                let next = meta.next;

                let object = meta.take_object(align);
                let full = meta.inuse == Slab::<G>::CAPACITY;

                (next, object, full)
            };

            if let Some(object) = object {
                // SAFETY: block 在空块链表中，调用者持有 slab 锁
                unsafe { self.empty.unlink(block) };

                if full {
                    self.push_block(BlockListKind::Full, block);
                } else {
                    self.push_block(BlockListKind::Partial, block);
                }

                return Some(object);
            }

            current = next;
        }

        None
    }
}

// SAFETY: 这些指针只在 Slab 内部锁保护下解引用，状态移动不会让块指针逃逸
unsafe impl<G: ObjectSize> Send for State<G> {}

/// 固定槽位大小的 slab 分配器
///
/// 块大小固定为 BLOCK_SIZE，对象槽位从块基址开始，元数据区在块尾
pub(crate) struct Slab<G: ObjectSize> {
    state: SpinLockIrq<State<G>>,
    max_empty: usize,
}

/// 把下一个空闲对象写入当前空闲槽位
///
/// # Safety
///
/// `object` 必须是至少能容纳一个指针的对象槽位
unsafe fn write_free_next(object: NonNull<u8>, next: Option<NonNull<u8>>) {
    let next = match next {
        Some(next) => next.as_ptr(),
        None => ptr::null_mut::<u8>(),
    };

    // SAFETY: object 是至少能放一个指针的对象槽，可以非对齐写入下一个空闲对象
    unsafe { object.as_ptr().cast::<*mut u8>().write_unaligned(next) };
}

/// 从当前空闲槽位读取下一个空闲对象
///
/// # Safety
///
/// `object` 必须是至少能容纳一个指针的对象槽位
unsafe fn read_free_next(object: NonNull<u8>) -> Option<NonNull<u8>> {
    // SAFETY: object 是至少能放一个指针的对象槽，可以非对齐读取下一个空闲对象
    let next = unsafe { object.as_ptr().cast::<*mut u8>().read_unaligned() };
    NonNull::new(next)
}

impl<G: ObjectSize> SlabBlockMeta<G> {
    /// 从空闲对象链表中取出一个地址满足对齐要求的空闲槽位
    fn take_object(&mut self, align: usize) -> Option<NonNull<u8>> {
        let mut prev = None;
        let mut current = self.free?;

        while (current.as_ptr() as usize) & (align - 1) != 0 {
            prev = Some(current);
            // SAFETY: current 是块内 freelist 的节点
            current = unsafe { read_free_next(current) }?;
        }

        // SAFETY: current 是块内 freelist 的节点
        let next = unsafe { read_free_next(current) };

        if let Some(prev) = prev {
            // SAFETY: prev 是同一 freelist 中的前驱
            unsafe { write_free_next(prev, next) };
        } else {
            self.free = next;
        }

        self.inuse += 1;
        Some(current)
    }
}

impl<G: ObjectSize> Slab<G> {
    const BLOCK_SIZE: usize = 64 * 1024;
    const META_SIZE: usize = size_of::<SlabBlockMeta<G>>();
    const META_OFFSET: usize = Self::BLOCK_SIZE - Self::META_SIZE;
    const CAPACITY: usize = Self::META_OFFSET / G::SIZE;

    /// 创建分配器，首次分配时才申请第一个 slab
    pub(crate) const fn new(max_empty: usize) -> Self {
        assert!(Self::BLOCK_SIZE.is_power_of_two());
        assert!(G::SIZE >= size_of::<*mut u8>());
        assert!(Self::META_SIZE <= Self::BLOCK_SIZE);
        assert!(Self::CAPACITY > 0);
        assert!(Self::META_OFFSET % align_of::<SlabBlockMeta<G>>() == 0);

        Self {
            state: SpinLockIrq::new(State::new()),
            max_empty,
        }
    }

    /// 初始化新块的对象空闲链和块尾元数据区
    ///
    /// # Safety
    ///
    /// `base` 必须指向按块布局分配的整块，且调用者持有 slab 锁
    unsafe fn init_block(base: NonNull<u8>) -> NonNull<SlabBlockMeta<G>> {
        let base_ptr = base.as_ptr();
        let mut free = None;

        // 从高地址向低地址串空闲链，分配时从块基址处的槽位开始
        for index in (0..Self::CAPACITY).rev() {
            // SAFETY: index 小于容量，槽位地址在块内
            let object = unsafe { NonNull::new_unchecked(base_ptr.add(index * G::SIZE)) };

            // SAFETY: 槽位至少能放一个空闲对象指针
            unsafe { write_free_next(object, free) };

            free = Some(object);
        }

        // SAFETY: 块基址按块大小对齐，元数据区偏移已按元数据区对齐校验
        let meta_ptr = unsafe { base_ptr.add(Self::META_OFFSET).cast::<SlabBlockMeta<G>>() };

        // SAFETY: 块元数据区位置在块内且对齐，尚未初始化
        unsafe {
            meta_ptr.write(SlabBlockMeta {
                prev: None,
                next: None,
                free,
                inuse: 0,
                _class: PhantomData,
            });
        }

        // SAFETY: meta_ptr 非空且在块内
        unsafe { NonNull::new_unchecked(meta_ptr) }
    }

    /// 向页分配器申请并初始化一个块
    fn allocate_block(&self) -> Result<NonNull<SlabBlockMeta<G>>, AllocError> {
        let layout =
            Layout::from_size_align(Self::BLOCK_SIZE, Self::BLOCK_SIZE).map_err(|_| AllocError)?;
        let page = page_allocator::alloc(layout)?;
        let base = NonNull::new(page.hhdm().as_mut_ptr::<u8>()).ok_or(AllocError)?;

        // 页分配的拥有权转交给 slab 块，后续由 free_block 释放
        core::mem::forget(page);

        // SAFETY: base 是满足块布局的页块起点，初始化只写入该块内部
        Ok(unsafe { Self::init_block(base) })
    }

    /// 在保留上限内保留空块，否则将整块归还页分配器
    fn handle_empty(&self, state: &mut State<G>, block: NonNull<SlabBlockMeta<G>>) {
        if state.empty.len() < self.max_empty {
            // SAFETY: block 已从其它链表摘除且完全为空，调用者持有 slab 锁
            unsafe { state.empty.push(block) };
            return;
        }

        // SAFETY: block 已从列表移除且完全为空，不再有任何引用
        unsafe { Self::free_block(block) };
    }

    /// 将整块归还页分配器
    ///
    /// # Safety
    ///
    /// 块必须已从所有链表移除，且不再有任何引用
    unsafe fn free_block(block: NonNull<SlabBlockMeta<G>>) {
        // SAFETY: 块元数据区在块尾，减去固定偏移得到块基址
        let base =
            unsafe { NonNull::new_unchecked((block.as_ptr() as *mut u8).sub(Self::META_OFFSET)) };

        let layout = Layout::from_size_align(Self::BLOCK_SIZE, Self::BLOCK_SIZE)
            .expect("invalid slab block layout");
        let phys = phys_from_hhdm_ptr(base.as_ptr().cast_const());
        let pfn = Pfn::from_phys(phys).expect("unaligned slab block");

        // SAFETY: block 由页分配器按这个 Layout 分配，且已无引用
        let page = unsafe { OwnedPage::from_pfn(pfn, layout) };
        drop(page);
    }
}

// SAFETY: 对象只在所属 Slab 内分配和释放，全部状态由内部锁保护，返回地址满足 Layout
unsafe impl<G: ObjectSize> Allocator for Slab<G> {
    /// 分配一个不超过当前槽位大小且对齐不超过块大小的对象
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        // 超出当前槽位大小或块能提供的对齐，不在此分配器处理
        if layout.size() > G::SIZE {
            return Err(AllocError);
        }

        if layout.align() > Self::BLOCK_SIZE {
            return Err(AllocError);
        }

        let align = layout.align();
        let mut state = self.state.lock();

        if let Some(object) = state.allocate(align) {
            return Ok(NonNull::slice_from_raw_parts(object, layout.size()));
        }

        let block = self.allocate_block()?;
        // SAFETY: block 是刚初始化的存活块，调用者持有 slab 锁，先作为空块入链表
        unsafe { state.empty.push(block) };

        let Some(object) = state.allocate(align) else {
            // SAFETY: block 仍在空块链表中且没有对象占用，调用者持有 slab 锁
            unsafe {
                state.empty.unlink(block);

                Self::free_block(block);
            }
            return Err(AllocError);
        };

        Ok(NonNull::slice_from_raw_parts(object, layout.size()))
    }

    /// 归还对象并调整所属块所在的链表
    unsafe fn deallocate(&self, ptr: NonNull<u8>, _layout: Layout) {
        // 对象指针按块大小向下对齐，得到块基址
        let base_addr = (ptr.as_ptr() as usize) & !(Self::BLOCK_SIZE - 1);
        let mut state = self.state.lock();

        // SAFETY: ptr 指向存活的 slab 对象，块基址按块大小对齐
        let block = unsafe {
            NonNull::new_unchecked((base_addr + Self::META_OFFSET) as *mut SlabBlockMeta<G>)
        };

        // SAFETY: block 是存活的块元数据区，调用者持有 slab 锁
        let old_inuse = unsafe { (&*block.as_ptr()).inuse };
        assert!(old_inuse > 0 && old_inuse <= Self::CAPACITY);

        let new_inuse = old_inuse - 1;

        // SAFETY: block 是存活的块元数据区，调用者持有 slab 锁
        // ptr 是本块对象槽位，freelist 指针有效
        unsafe {
            let meta = &mut *block.as_ptr();
            let old_free = meta.free;
            write_free_next(ptr, old_free);
            meta.free = Some(ptr);
            meta.inuse = new_inuse;
        }

        if old_inuse == Self::CAPACITY {
            state.unlink_block(BlockListKind::Full, block);

            if new_inuse == 0 {
                self.handle_empty(&mut state, block);
            } else {
                state.push_block(BlockListKind::Partial, block);
            }
        } else if new_inuse == 0 {
            state.unlink_block(BlockListKind::Partial, block);
            self.handle_empty(&mut state, block);
        }
    }
}
