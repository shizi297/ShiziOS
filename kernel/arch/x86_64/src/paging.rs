//! x86_64 4 级页表

use alloc::alloc::{alloc_zeroed, dealloc};
use arch_core::{
    IrqSave, MapError, MapFlags, PageSize, PagingOps, PhysAddr, TlbFlush as TlbFlushTrait,
    Translation, VirtAddr,
};
use core::alloc::Layout;
use lf_sync::{OnceLock, SpinLock, SpinLockGuard};
use x86_64::PhysAddr as X64PhysAddr;
use x86_64::VirtAddr as X64VirtAddr;
use x86_64::instructions::tlb;
use x86_64::registers::control::Cr3;
use x86_64::structures::paging::mapper::MappedFrame;
use x86_64::structures::paging::page_table::{PageTableEntry, PageTableLevel};
use x86_64::structures::paging::{
    Page, PageSize as X64PageSize, PageTable, PageTableFlags, PageTableIndex, PhysFrame, Size1GiB,
    Size2MiB, Size4KiB,
};

use crate::irq::X86_64IrqSave;

/// 架构基页大小
pub const PAGE_SIZE: usize = Size4KiB::SIZE as usize;

/// 单张页表的页表项数量
const PAGE_ENTRIES: usize = 512;

/// 顶层页表前 256 项对应用户半区
const USER_TOP_ENTRIES: usize = 256;

/// 4 KiB 映射最多新建 PDPT、PD、PT 三张页表
const MAX_NEW_TABLES: usize = 3;

/// 页表页使用的 4 KiB 物理帧
type PageTableFrame = PhysFrame<Size4KiB>;

static KERNEL_ROOT: OnceLock<PageTableFrame> = OnceLock::new();

#[derive(Clone, Copy)]
struct PageTablePage {
    frame: PageTableFrame,
}

impl PageTablePage {
    fn from_frame(frame: PageTableFrame) -> Self {
        Self { frame }
    }

    fn frame(self) -> PageTableFrame {
        self.frame
    }

    /// 返回页表指针
    fn pointer(self) -> *mut PageTable {
        let phys = PhysAddr::new(self.frame.start_address().as_u64() as usize);

        phys.to_hhdm().as_mut_ptr::<PageTable>()
    }

    /// 返回页表项指针
    fn entry_pointer(self, index: PageTableIndex) -> *mut PageTableEntry {
        let table = self.pointer();

        // SAFETY: 调用者保证 index 小于页表项数量
        unsafe { core::ptr::addr_of_mut!((&mut *table)[usize::from(index)]) }
    }

    /// 读取页表项
    fn read_entry(self, index: PageTableIndex) -> PageTableEntry {
        // SAFETY: 页表页由当前地址空间持有，读取不会越过页表
        unsafe { self.entry_pointer(index).read_volatile() }
    }

    /// 写入页表项
    fn write_entry(self, index: PageTableIndex, value: PageTableEntry) {
        // SAFETY: 页表页由当前地址空间持有，写入不会越过页表
        unsafe {
            self.entry_pointer(index).write_volatile(value);
        }
    }

    /// 分配一个零初始化的页表页
    fn new() -> Result<Self, MapError> {
        let layout = Self::layout();
        // SAFETY: layout 表示一个页表页，返回值在 free 中用同一布局归还
        let ptr = unsafe { alloc_zeroed(layout) };

        if ptr.is_null() {
            return Err(MapError::OutOfMemory);
        }

        let hhdm_offset = boot::info().memory.hhdm_offset as usize;
        let phys = PhysAddr::new(ptr as usize - hhdm_offset);

        // 页表页必须 4 KiB 对齐，且物理地址在 52 位范围内
        if !phys.as_usize().is_multiple_of(PAGE_SIZE)
            || X64PhysAddr::try_new(phys.as_usize() as u64).is_err()
        {
            // SAFETY: ptr 刚由全局分配器返回，尚未被任何页表引用
            unsafe { dealloc(ptr, layout) };
            return Err(MapError::InvalidAddress);
        }

        let frame = PageTableFrame::from_start_address(X64PhysAddr::new(phys.as_usize() as u64));

        match frame {
            Ok(frame) => Ok(Self::from_frame(frame)),
            Err(_) => {
                // SAFETY: ptr 刚由全局分配器返回，尚未被任何页表引用
                unsafe { dealloc(ptr, layout) };
                Err(MapError::InvalidAddress)
            }
        }
    }

    /// 归还一个已经不再被页表引用的页表页
    ///
    /// 调用方必须保证相关 TLB 已经失效，且页表项已经摘除
    fn free(self) {
        let ptr = self.pointer().cast::<u8>();

        // SAFETY: 页表页来自 new，且页面已经不再被页表引用
        unsafe { dealloc(ptr, Self::layout()) };
    }

    fn layout() -> Layout {
        Layout::from_size_align(PAGE_SIZE, PAGE_SIZE).expect("page table layout is valid")
    }
}

trait PageTableEntryExt {
    fn is_present(&self) -> bool;
    fn address(&self) -> PhysAddr;
    fn table_frame(&self) -> PageTableFrame;
    fn huge_page_size(&self, level: PageTableLevel) -> Option<PageSize>;
    fn map_flags(&self) -> MapFlags;
    fn translate(&self, va: VirtAddr, size: PageSize) -> Result<Translation, MapError>;
}

impl PageTableEntryExt for PageTableEntry {
    fn is_present(&self) -> bool {
        self.flags().contains(PageTableFlags::PRESENT)
    }

    fn address(&self) -> PhysAddr {
        PhysAddr::new(self.addr().as_u64() as usize)
    }

    fn table_frame(&self) -> PageTableFrame {
        self.frame()
            .expect("present page table entry must reference a page table")
    }

    fn huge_page_size(&self, level: PageTableLevel) -> Option<PageSize> {
        let flags = self.flags();

        if !flags.contains(PageTableFlags::PRESENT) || !flags.contains(PageTableFlags::HUGE_PAGE) {
            return None;
        }

        // PS 位只在 PDPTE 和 PDE 表示大页
        match level {
            PageTableLevel::Two => Some(PageSize::Size2MiB),
            PageTableLevel::Three => Some(PageSize::Size1GiB),
            _ => None,
        }
    }

    fn map_flags(&self) -> MapFlags {
        let page_flags = self.flags();
        let mut flags = MapFlags::READ;

        if page_flags.contains(PageTableFlags::WRITABLE) {
            flags |= MapFlags::WRITE;
        }
        if !page_flags.contains(PageTableFlags::NO_EXECUTE) {
            flags |= MapFlags::EXECUTE;
        }
        if page_flags.contains(PageTableFlags::USER_ACCESSIBLE) {
            flags |= MapFlags::USER;
        }
        if page_flags.contains(PageTableFlags::GLOBAL) {
            flags |= MapFlags::GLOBAL;
        }

        flags
    }

    fn translate(&self, va: VirtAddr, size: PageSize) -> Result<Translation, MapError> {
        let frame = match size {
            PageSize::Size4KiB => {
                MappedFrame::Size4KiB(self.frame().map_err(|_| MapError::InvalidAddress)?)
            }
            PageSize::Size2MiB => {
                MappedFrame::Size2MiB(PhysFrame::<Size2MiB>::containing_address(self.addr()))
            }
            PageSize::Size1GiB => {
                MappedFrame::Size1GiB(PhysFrame::<Size1GiB>::containing_address(self.addr()))
            }
        };
        let base = frame.start_address().as_u64() as usize;
        let offset = va.as_usize() & (size.bytes() - 1);

        Ok(Translation {
            phys: PhysAddr::new(base + offset),
            size,
            flags: self.map_flags(),
        })
    }
}

trait VirtAddrPagingExt {
    fn page_index(self, level: PageTableLevel) -> PageTableIndex;
    fn user_top_index(self) -> usize;
}

impl VirtAddrPagingExt for VirtAddr {
    fn page_index(self, level: PageTableLevel) -> PageTableIndex {
        let page = Page::<Size4KiB>::containing_address(X64VirtAddr::new(self.as_usize() as u64));

        page.page_table_index(level)
    }

    fn user_top_index(self) -> usize {
        usize::from(self.page_index(PageTableLevel::Four))
    }
}

/// 一次映射请求
struct MapRequest {
    va: VirtAddr,
    pa: PhysAddr,
    size: PageSize,
    flags: MapFlags,
}

impl MapRequest {
    /// 检查请求
    fn validate(&self) -> Result<(), MapError> {
        // 映射必须可读
        // 用户页不能标记为全局
        if !self.flags.contains(MapFlags::READ)
            || (self.flags.contains(MapFlags::USER) && self.flags.contains(MapFlags::GLOBAL))
        {
            return Err(MapError::InvalidFlags);
        }

        let bytes = self.size.bytes();
        let base = self.va.as_usize();

        // 起始地址必须按页大小对齐
        if !base.is_multiple_of(bytes) {
            return Err(MapError::Misaligned);
        }

        let last = base
            .checked_add(bytes - 1)
            .ok_or(MapError::InvalidAddress)?;

        // 首尾都必须位于 48 位 canonical 地址空间
        if X64VirtAddr::try_new(base as u64).is_err() || X64VirtAddr::try_new(last as u64).is_err()
        {
            return Err(MapError::InvalidAddress);
        }

        // 范围必须位于用户半区
        if self.va.user_top_index() >= USER_TOP_ENTRIES {
            return Err(MapError::InvalidAddress);
        }

        let physical = self.pa.as_usize() as u64;
        let last = physical
            .checked_add(bytes as u64 - 1)
            .ok_or(MapError::InvalidAddress)?;

        // 物理地址必须按页大小对齐
        if !self.pa.as_usize().is_multiple_of(bytes) {
            return Err(MapError::Misaligned);
        }

        // 首尾都必须位于 52 位物理地址范围
        if X64PhysAddr::try_new(physical).is_err() || X64PhysAddr::try_new(last).is_err() {
            return Err(MapError::InvalidAddress);
        }

        Ok(())
    }
}

/// 一次解除映射请求
struct UnmapRequest {
    va: VirtAddr,
    size: PageSize,
}

impl UnmapRequest {
    /// 检查请求
    fn validate(&self) -> Result<(), MapError> {
        let bytes = self.size.bytes();
        let base = self.va.as_usize();

        // 起始地址必须按页大小对齐
        if !base.is_multiple_of(bytes) {
            return Err(MapError::Misaligned);
        }

        let last = base
            .checked_add(bytes - 1)
            .ok_or(MapError::InvalidAddress)?;

        // 首尾都必须位于 48 位 canonical 地址空间
        if X64VirtAddr::try_new(base as u64).is_err() || X64VirtAddr::try_new(last as u64).is_err()
        {
            return Err(MapError::InvalidAddress);
        }

        // 范围必须位于用户半区
        if self.va.user_top_index() >= USER_TOP_ENTRIES {
            return Err(MapError::InvalidAddress);
        }

        Ok(())
    }
}

/// 一次权限修改请求
struct ProtectRequest {
    va: VirtAddr,
    size: PageSize,
    flags: MapFlags,
}

impl ProtectRequest {
    /// 检查请求
    fn validate(&self) -> Result<(), MapError> {
        // 映射必须可读
        // 用户页不能标记为全局
        if !self.flags.contains(MapFlags::READ)
            || (self.flags.contains(MapFlags::USER) && self.flags.contains(MapFlags::GLOBAL))
        {
            return Err(MapError::InvalidFlags);
        }

        let bytes = self.size.bytes();
        let base = self.va.as_usize();

        // 起始地址必须按页大小对齐
        if !base.is_multiple_of(bytes) {
            return Err(MapError::Misaligned);
        }

        let last = base
            .checked_add(bytes - 1)
            .ok_or(MapError::InvalidAddress)?;

        // 首尾都必须位于 48 位 canonical 地址空间
        if X64VirtAddr::try_new(base as u64).is_err() || X64VirtAddr::try_new(last as u64).is_err()
        {
            return Err(MapError::InvalidAddress);
        }

        // 范围必须位于用户半区
        if self.va.user_top_index() >= USER_TOP_ENTRIES {
            return Err(MapError::InvalidAddress);
        }

        Ok(())
    }
}

trait PageSizePagingExt {
    fn target_level(self) -> PageTableLevel;
}

impl PageSizePagingExt for PageSize {
    fn target_level(self) -> PageTableLevel {
        match self {
            PageSize::Size4KiB => PageTableLevel::One,
            PageSize::Size2MiB => PageTableLevel::Two,
            PageSize::Size1GiB => PageTableLevel::Three,
        }
    }
}

/// 构造指向下一级页表的页表项
fn table_entry(frame: PageTableFrame) -> PageTableEntry {
    let mut entry = PageTableEntry::new();

    // 中间层始终可写并允许用户访问，最终权限由叶子项决定
    entry.set_frame(
        frame,
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::USER_ACCESSIBLE,
    );

    entry
}

/// 构造叶子页表项
fn leaf_entry(phys: PhysAddr, size: PageSize, flags: MapFlags) -> PageTableEntry {
    let mut entry = PageTableEntry::new();
    let mut page_flags = PageTableFlags::PRESENT;

    if flags.contains(MapFlags::WRITE) {
        page_flags |= PageTableFlags::WRITABLE;
    }
    if flags.contains(MapFlags::USER) {
        page_flags |= PageTableFlags::USER_ACCESSIBLE;
    }
    if flags.contains(MapFlags::GLOBAL) {
        page_flags |= PageTableFlags::GLOBAL;
    }
    if !flags.contains(MapFlags::EXECUTE) {
        page_flags |= PageTableFlags::NO_EXECUTE;
    }
    if size != PageSize::Size4KiB {
        page_flags |= PageTableFlags::HUGE_PAGE;
    }

    entry.set_addr(X64PhysAddr::new(phys.as_usize() as u64), page_flags);

    entry
}

/// 记录一次新建页表操作，供回滚时撤销
struct RollbackEntry {
    parent: *mut PageTableEntry,
    table: PageTablePage,
}

/// 拥有一个页表 root
pub struct X86_64Root {
    page: PageTablePage,
    lock: SpinLock<()>,
}

struct X86_64RootGuard<'a> {
    irq_state: u64,
    lock: Option<SpinLockGuard<'a, ()>>,
}

impl Drop for X86_64RootGuard<'_> {
    fn drop(&mut self) {
        drop(self.lock.take());
        X86_64IrqSave::restore(self.irq_state);
    }
}

/// 尚未提交的映射计划
///
/// 未提交时由 `Drop` 清空父项并释放这些页
pub struct X86_64MapPlan<'a> {
    leaf: *mut PageTableEntry,
    value: PageTableEntry,
    rollback: [Option<RollbackEntry>; MAX_NEW_TABLES],
    rollback_len: usize,
    committed: bool,
    guard: Option<X86_64RootGuard<'a>>,
}

impl<'a> X86_64MapPlan<'a> {
    fn new(guard: X86_64RootGuard<'a>) -> Self {
        Self {
            leaf: core::ptr::null_mut(),
            value: PageTableEntry::new(),
            rollback: core::array::from_fn(|_| None),
            rollback_len: 0,
            committed: false,
            guard: Some(guard),
        }
    }

    fn record(&mut self, parent: *mut PageTableEntry, table: PageTablePage) {
        let index = self.rollback_len;

        assert!(index < MAX_NEW_TABLES, "too many new page tables");
        self.rollback[index] = Some(RollbackEntry { parent, table });
        self.rollback_len += 1;
    }

    fn prepare_leaf(&mut self, leaf: *mut PageTableEntry, value: PageTableEntry) {
        self.leaf = leaf;
        self.value = value;
    }

    fn commit(mut self) {
        assert!(!self.leaf.is_null(), "mapping plan has no leaf");

        let value = core::mem::replace(&mut self.value, PageTableEntry::new());

        // SAFETY: leaf 指向当前 root 持有的页表项
        unsafe { self.leaf.write_volatile(value) };
        self.committed = true;

        drop(self.guard.take());
    }
}

impl Drop for X86_64MapPlan<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }

        // 先摘除所有父项，避免释放父页表后再访问其中的子项
        for entry in &self.rollback[..self.rollback_len] {
            let Some(entry) = entry else {
                continue;
            };

            // SAFETY: 这些页表项由本计划写入，父页表仍然有效
            unsafe { entry.parent.write_volatile(PageTableEntry::new()) };
        }

        for entry in &self.rollback[..self.rollback_len] {
            let Some(entry) = entry else {
                continue;
            };

            // 页表页由本计划分配，已经从父页表摘除
            entry.table.free();
        }
    }
}

pub struct X86_64Paging;

impl X86_64Root {
    fn current_frame() -> PageTableFrame {
        let (frame, _) = Cr3::read();

        frame
    }

    /// 记录引导阶段的内核 root，供创建用户 root 时复制内核半区
    pub(crate) fn init_kernel_root() {
        let _ = KERNEL_ROOT.set(Self::current_frame());
    }

    fn kernel_frame() -> PageTableFrame {
        KERNEL_ROOT
            .get()
            .copied()
            .unwrap_or_else(Self::current_frame)
    }

    /// 获取 root 锁并关闭本地中断
    fn lock(&self) -> X86_64RootGuard<'_> {
        let irq_state = X86_64IrqSave::save_and_disable();
        let lock = self.lock.lock();

        X86_64RootGuard {
            irq_state,
            lock: Some(lock),
        }
    }

    /// 准备一次 4 级映射
    ///
    /// 遇到已有映射或分配失败时回滚
    fn prepare_map<'a>(
        &'a self,
        va: VirtAddr,
        pa: PhysAddr,
        size: PageSize,
        flags: MapFlags,
    ) -> Result<X86_64MapPlan<'a>, MapError> {
        let request = MapRequest {
            va,
            pa,
            size,
            flags,
        };
        request.validate()?;
        let MapRequest {
            va,
            pa,
            size,
            flags,
        } = request;

        let guard = self.lock();
        let target = size.target_level();
        let mut table = self.page;
        let mut level = PageTableLevel::Four;
        let mut plan = X86_64MapPlan::new(guard);

        // 沿页表路径下移，缺失的中间页表先挂入并记入可回滚计划
        while level != target {
            let index = va.page_index(level);
            let entry = table.read_entry(index);

            if entry.is_present() {
                if entry.huge_page_size(level).is_some() {
                    return Err(MapError::AlreadyMapped);
                }

                table = PageTablePage::from_frame(entry.table_frame());
            } else {
                let child = PageTablePage::new()?;
                let parent = table.entry_pointer(index);
                plan.record(parent, child);
                // SAFETY: parent 指向当前页表的空项，child 是新页表
                unsafe { parent.write_volatile(table_entry(child.frame())) };
                table = child;
            }

            level = level
                .next_lower_level()
                .expect("target level must be reachable");
        }

        let index = va.page_index(level);
        let existing = table.read_entry(index);

        if existing.is_present() {
            return Err(MapError::AlreadyMapped);
        }

        let leaf = table.entry_pointer(index);
        // 叶子项留到提交时再写入
        plan.prepare_leaf(leaf, leaf_entry(pa, size, flags));

        Ok(plan)
    }

    /// 解除一个精确页大小的映射并返回原物理页基址
    ///
    /// 只清叶子项
    /// 不释放叶子物理页
    ///
    /// 已有映射的页大小与请求不一致时返回 `UnsupportedPageSize`
    fn unmap(&self, va: VirtAddr, size: PageSize) -> Result<Option<PhysAddr>, MapError> {
        let _guard = self.lock();
        let root = self.page;
        let request = UnmapRequest { va, size };
        request.validate()?;
        let UnmapRequest { va, size } = request;

        let target = size.target_level();
        let mut table = root;

        // 先定位到目标层级
        // 覆盖范围更大的大页不能部分解除
        let mut level = PageTableLevel::Four;
        while level != target {
            let entry = table.read_entry(va.page_index(level));

            if !entry.is_present() {
                return Ok(None);
            }
            if entry.huge_page_size(level).is_some() {
                return Err(MapError::UnsupportedPageSize);
            }

            table = PageTablePage::from_frame(entry.table_frame());
            level = level
                .next_lower_level()
                .expect("target level must be reachable");
        }

        let index = va.page_index(target);
        let entry = table.read_entry(index);

        // 2 MiB / 1 GiB 请求必须命中该层级的大页叶子
        if !entry.is_present() {
            return Ok(None);
        }
        if target != PageTableLevel::One && entry.huge_page_size(target).is_none() {
            return Err(MapError::UnsupportedPageSize);
        }

        let phys = entry.address();

        // 只清除叶子项，页表页由 reclaim 回收
        table.write_entry(index, PageTableEntry::new());

        Ok(Some(phys))
    }

    /// 修改一个已存在映射的权限
    ///
    /// 只接受与实际映射相同的页大小，不拆分大页
    fn protect(&self, va: VirtAddr, size: PageSize, flags: MapFlags) -> Result<(), MapError> {
        let _guard = self.lock();
        let root = self.page;
        let request = ProtectRequest { va, size, flags };
        request.validate()?;
        let ProtectRequest { va, size, flags } = request;

        let target = size.target_level();
        let mut table = root;

        let mut level = PageTableLevel::Four;
        while level != target {
            let entry = table.read_entry(va.page_index(level));

            if !entry.is_present() {
                return Err(MapError::NotMapped);
            }
            if entry.huge_page_size(level).is_some() {
                return Err(MapError::UnsupportedPageSize);
            }

            table = PageTablePage::from_frame(entry.table_frame());
            level = level
                .next_lower_level()
                .expect("target level must be reachable");
        }

        let index = va.page_index(target);
        let mut entry = table.read_entry(index);

        if !entry.is_present() {
            return Err(MapError::NotMapped);
        }
        if target != PageTableLevel::One && entry.huge_page_size(target).is_none() {
            return Err(MapError::UnsupportedPageSize);
        }

        // 保留 present、accessed、dirty 和缓存相关位
        let mut page_flags = entry.flags();
        page_flags.remove(
            PageTableFlags::WRITABLE
                | PageTableFlags::USER_ACCESSIBLE
                | PageTableFlags::GLOBAL
                | PageTableFlags::NO_EXECUTE,
        );

        if flags.contains(MapFlags::WRITE) {
            page_flags |= PageTableFlags::WRITABLE;
        }
        if flags.contains(MapFlags::USER) {
            page_flags |= PageTableFlags::USER_ACCESSIBLE;
        }
        if flags.contains(MapFlags::GLOBAL) {
            page_flags |= PageTableFlags::GLOBAL;
        }
        if !flags.contains(MapFlags::EXECUTE) {
            page_flags |= PageTableFlags::NO_EXECUTE;
        }

        entry.set_flags(page_flags);
        table.write_entry(index, entry);

        Ok(())
    }

    /// 遍历 4 级页表查询地址翻译
    ///
    /// 虚拟地址必须位于 canonical 空间
    /// 没有映射时返回 `None`
    fn query(&self, va: VirtAddr) -> Result<Option<Translation>, MapError> {
        let _guard = self.lock();
        let root = self.page;
        if X64VirtAddr::try_new(va.as_usize() as u64).is_err() {
            return Err(MapError::InvalidAddress);
        }

        let mut table = root;

        // 从顶层向下遍历，命中大页叶子时按其实际页大小返回
        let mut level = PageTableLevel::Four;
        loop {
            let entry = table.read_entry(va.page_index(level));

            if !entry.is_present() {
                return Ok(None);
            }

            if let Some(size) = entry.huge_page_size(level) {
                return Ok(Some(entry.translate(va, size)?));
            }

            if level == PageTableLevel::One {
                return Ok(Some(entry.translate(va, PageSize::Size4KiB)?));
            }

            table = PageTablePage::from_frame(entry.table_frame());
            level = level
                .next_lower_level()
                .expect("level one must return before moving lower");
        }
    }

    /// 创建用户 root
    fn create() -> Result<Self, MapError> {
        let page = PageTablePage::new()?;
        let kernel = PageTablePage::from_frame(Self::kernel_frame());

        // 只复制顶层内核半区项，下级内核页表继续共享
        for index in USER_TOP_ENTRIES..PAGE_ENTRIES {
            let index = PageTableIndex::new(index as u16);
            let value = kernel.read_entry(index);

            page.write_entry(index, value);
        }

        Ok(Self {
            page,
            lock: SpinLock::new(()),
        })
    }

    /// 回收用户半区中的空页表页，保留 root 页和内核半区
    fn reclaim(&self) {
        let _guard = self.lock();
        let root = self.page;

        // 内核半区是共享页表，只回收用户半区
        for index in 0..USER_TOP_ENTRIES {
            let index = PageTableIndex::new(index as u16);
            let entry = root.read_entry(index);

            if !entry.is_present() {
                continue;
            }

            let child = PageTablePage::from_frame(entry.table_frame());

            if prune_table(child, PageTableLevel::Three) {
                root.write_entry(index, PageTableEntry::new());
                child.free();
            }
        }
    }

    /// 释放 root 的用户半区页表和 root 页
    ///
    /// 不释放内核半区共享页表，也不释放叶子物理页
    ///
    /// # Panics
    ///
    /// root 仍然是当前地址空间时 panic
    fn destroy(self) {
        let root = self.page;

        if root.frame() == Self::current_frame() {
            panic!("cannot destroy the current page table root");
        }

        // 用户半区页表随 root 一起释放，内核半区保持共享
        for index in 0..USER_TOP_ENTRIES {
            let index = PageTableIndex::new(index as u16);
            let entry = root.read_entry(index);

            if !entry.is_present() {
                continue;
            }

            free_table(
                PageTablePage::from_frame(entry.table_frame()),
                PageTableLevel::Three,
            );
        }

        root.free();
    }
}

/// 递归释放一个页表子树中的页表页
///
/// 不释放叶子物理页
/// `level` 是该页表页的层级
fn free_table(table: PageTablePage, level: PageTableLevel) {
    for index in 0..PAGE_ENTRIES {
        let index = PageTableIndex::new(index as u16);
        let entry = table.read_entry(index);

        if !entry.is_present() {
            continue;
        }

        if let Some(next_level) = level.next_lower_level() {
            if entry.huge_page_size(level).is_some() {
                // 大页叶子指向数据页，不能递归释放
                continue;
            }

            free_table(PageTablePage::from_frame(entry.table_frame()), next_level);
        }
    }

    table.free();
}

/// 递归回收没有映射的页表页，并返回该页表是否已经为空
///
/// 调用方负责释放返回为空的页表页
fn prune_table(table: PageTablePage, level: PageTableLevel) -> bool {
    let mut empty = true;

    for index in 0..PAGE_ENTRIES {
        let index = PageTableIndex::new(index as u16);
        let entry = table.read_entry(index);

        if !entry.is_present() {
            continue;
        }

        if let Some(next_level) = level.next_lower_level() {
            if entry.huge_page_size(level).is_some() {
                empty = false;
                continue;
            }

            let child = PageTablePage::from_frame(entry.table_frame());

            // 子页表为空时清父项并释放
            if prune_table(child, next_level) {
                table.write_entry(index, PageTableEntry::new());
                child.free();
                continue;
            }
        }

        empty = false;
    }

    empty
}

/// 页表变化留下的 TLB 刷新凭据
#[must_use]
pub struct X86_64TlbFlush {
    va: VirtAddr,
    size: PageSize,
}

impl X86_64TlbFlush {
    /// 让当前 CPU 上指定范围的 TLB 失效
    fn flush_range(self) {
        let request = UnmapRequest {
            va: self.va,
            size: self.size,
        };

        if request.validate().is_err() {
            return;
        }

        for offset in (0..self.size.bytes()).step_by(PAGE_SIZE) {
            let addr = self.va.as_usize() + offset;

            tlb::flush(X64VirtAddr::new(addr as u64));
        }
    }
}

impl TlbFlushTrait for X86_64TlbFlush {
    fn flush_local(self) {
        self.flush_range();
    }

    fn ignore(self) {}
}

impl PagingOps for X86_64Paging {
    type Root = X86_64Root;
    type MapPlan<'a> = X86_64MapPlan<'a>;
    type Flush = X86_64TlbFlush;

    fn create_root() -> Result<Self::Root, MapError> {
        X86_64Root::create()
    }

    /// # Panics
    ///
    /// root 仍然是当前地址空间时 panic
    fn destroy_root(root: Self::Root) {
        root.destroy();
    }

    fn prepare_map<'a>(
        root: &'a Self::Root,
        va: VirtAddr,
        pa: PhysAddr,
        size: PageSize,
        flags: MapFlags,
    ) -> Result<Self::MapPlan<'a>, MapError> {
        root.prepare_map(va, pa, size, flags)
    }

    fn commit_map(plan: Self::MapPlan<'_>) {
        plan.commit();
    }

    fn unmap(
        root: &Self::Root,
        va: VirtAddr,
        size: PageSize,
    ) -> Result<Option<(PhysAddr, Self::Flush)>, MapError> {
        match root.unmap(va, size)? {
            Some(phys) => Ok(Some((phys, X86_64TlbFlush { va, size }))),
            None => Ok(None),
        }
    }

    fn protect(
        root: &Self::Root,
        va: VirtAddr,
        size: PageSize,
        flags: MapFlags,
    ) -> Result<Self::Flush, MapError> {
        root.protect(va, size, flags)?;

        Ok(X86_64TlbFlush { va, size })
    }

    fn query(root: &Self::Root, va: VirtAddr) -> Result<Option<Translation>, MapError> {
        root.query(va)
    }

    fn root_phys(root: &Self::Root) -> PhysAddr {
        PhysAddr::new(root.page.frame().start_address().as_u64() as usize)
    }

    fn reclaim(root: &Self::Root) {
        root.reclaim();
    }
}

#[cfg(test)]
mod tests {
    //! 只测试不依赖页表内存和 CR3 的纯逻辑

    use super::*;

    #[test]
    fn page_index_checks() {
        assert_eq!(
            usize::from(VirtAddr::new(0x1000).page_index(PageTableLevel::One)),
            1
        );
        assert_eq!(
            usize::from(VirtAddr::new(0x20_0000).page_index(PageTableLevel::Two)),
            1
        );
        assert_eq!(
            usize::from(VirtAddr::new(0x4000_0000).page_index(PageTableLevel::Three)),
            1
        );
        assert_eq!(
            usize::from(VirtAddr::new(0xffff_8000_0000_0000).page_index(PageTableLevel::Four)),
            256
        );
    }

    #[test]
    fn mapping_validation_checks() {
        let request = UnmapRequest {
            va: VirtAddr::new(0x1000),
            size: PageSize::Size4KiB,
        };
        assert_eq!(request.validate(), Ok(()));
        assert_eq!(
            UnmapRequest {
                va: VirtAddr::new(0x1001),
                size: PageSize::Size4KiB,
            }
            .validate(),
            Err(MapError::Misaligned)
        );
        assert_eq!(
            UnmapRequest {
                va: VirtAddr::new(0x0000_8000_0000_0000),
                size: PageSize::Size4KiB,
            }
            .validate(),
            Err(MapError::InvalidAddress)
        );
        assert_eq!(
            UnmapRequest {
                va: VirtAddr::new(0xffff_8000_0000_0000),
                size: PageSize::Size4KiB,
            }
            .validate(),
            Err(MapError::InvalidAddress)
        );
        assert_eq!(
            ProtectRequest {
                va: VirtAddr::new(0xffff_8000_0000_0000),
                size: PageSize::Size4KiB,
                flags: MapFlags::READ,
            }
            .validate(),
            Err(MapError::InvalidAddress)
        );

        let request = ProtectRequest {
            va: VirtAddr::new(0x1000),
            size: PageSize::Size4KiB,
            flags: MapFlags::READ,
        };
        assert_eq!(request.validate(), Ok(()));
        assert_eq!(
            ProtectRequest {
                va: VirtAddr::new(0x1000),
                size: PageSize::Size4KiB,
                flags: MapFlags::WRITE,
            }
            .validate(),
            Err(MapError::InvalidFlags)
        );
        assert_eq!(
            ProtectRequest {
                va: VirtAddr::new(0x1000),
                size: PageSize::Size4KiB,
                flags: MapFlags::READ | MapFlags::USER | MapFlags::GLOBAL,
            }
            .validate(),
            Err(MapError::InvalidFlags)
        );
    }

    #[test]
    fn pte_encoding_checks() {
        let flags = MapFlags::READ | MapFlags::WRITE | MapFlags::EXECUTE;
        let entry = leaf_entry(PhysAddr::new(0x2000), PageSize::Size4KiB, flags);
        let page_flags = entry.flags();

        assert!(page_flags.contains(PageTableFlags::PRESENT));
        assert!(page_flags.contains(PageTableFlags::WRITABLE));
        assert!(!page_flags.contains(PageTableFlags::NO_EXECUTE));
        assert_eq!(entry.map_flags(), flags);

        let huge = leaf_entry(
            PhysAddr::new(0x2000_0000),
            PageSize::Size2MiB,
            MapFlags::READ,
        );
        let huge_flags = huge.flags();

        assert!(huge_flags.contains(PageTableFlags::HUGE_PAGE));
        assert!(huge_flags.contains(PageTableFlags::NO_EXECUTE));
    }
}
