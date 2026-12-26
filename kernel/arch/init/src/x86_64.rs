use crate::{CpuSummary, HypervisorKind};
use arch_fault::entry_table;
use arch_paging::X86_64Root;
use core::mem::{offset_of, size_of};
use lf_sync::OnceLock;
use raw_cpuid::{CpuId, Hypervisor};
use x86_64::registers::control::{Cr0, Cr0Flags, Cr4, Cr4Flags};
use x86_64::registers::xcontrol::{XCr0, XCr0Flags};

use x86_64::VirtAddr;
use x86_64::instructions::interrupts;
use x86_64::instructions::segmentation::{CS, SS, Segment};
use x86_64::instructions::tables::load_tss;
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable, SegmentSelector};
use x86_64::structures::idt::{Entry, HandlerFunc, InterruptDescriptorTable};
use x86_64::structures::tss::TaskStateSegment;

/// 初始化 CPU 环境和早期 trap
pub fn init() -> Option<CpuSummary> {
    let cpuid = CpuId::new();
    let Some(feature) = cpuid.get_feature_info() else {
        console::warn!("CPU feature info unavailable");
        return None;
    };

    let Some(extended) = cpuid.get_extended_feature_info() else {
        console::warn!("CPU extended feature info unavailable");
        return None;
    };

    let mut supported = true;
    let required = [
        ("mce", feature.has_mce()),
        ("fxsave", feature.has_fxsave_fxstor()),
        ("sse", feature.has_sse()),
        ("sse2", feature.has_sse2()),
        ("xsave", feature.has_xsave()),
        ("fsgsbase", extended.has_fsgsbase()),
    ];

    for (name, present) in required {
        if !present {
            console::warn!("missing required CPU feature: {}", name);
            supported = false;
        }
    }

    if !supported {
        return None;
    }

    let smep = extended.has_smep();
    let smap = extended.has_smap();

    if !smep {
        console::warn!("SMEP unavailable, continuing without SMEP");
    }
    if !smap {
        console::warn!("SMAP unavailable, continuing without SMAP");
    }

    if Cr4::read().contains(Cr4Flags::L5_PAGING) {
        console::warn!("5-level paging is not supported");
        return None;
    }

    X86_64Root::init_kernel_root();

    let hypervisor = cpuid
        .get_hypervisor_info()
        .map(|info| match info.identify() {
            Hypervisor::Xen => HypervisorKind::Xen,
            Hypervisor::VMware => HypervisorKind::Vmware,
            Hypervisor::HyperV => HypervisorKind::HyperV,
            Hypervisor::KVM => HypervisorKind::Kvm,
            Hypervisor::QEMU => HypervisorKind::Qemu,
            Hypervisor::Bhyve => HypervisorKind::Bhyve,
            Hypervisor::QNX => HypervisorKind::Qnx,
            Hypervisor::ACRN => HypervisorKind::Acrn,
            Hypervisor::Unknown(_, _, _) => HypervisorKind::Other,
        });
    let kvm = matches!(hypervisor, Some(HypervisorKind::Kvm));

    let mut cr0 = Cr0::read();
    cr0.remove(Cr0Flags::EMULATE_COPROCESSOR);
    cr0.remove(Cr0Flags::TASK_SWITCHED);
    cr0.insert(Cr0Flags::MONITOR_COPROCESSOR);
    // SAFETY: 只改 CR0 控制位，CPU 特性已检查
    unsafe {
        Cr0::write(cr0);
    }

    let mut cr4 = Cr4::read();
    cr4.insert(
        Cr4Flags::PAGE_SIZE_EXTENSION
            | Cr4Flags::PHYSICAL_ADDRESS_EXTENSION
            | Cr4Flags::MACHINE_CHECK_EXCEPTION
            | Cr4Flags::PAGE_GLOBAL
            | Cr4Flags::OSFXSR
            | Cr4Flags::OSXMMEXCPT_ENABLE
            | Cr4Flags::FSGSBASE
            | Cr4Flags::OSXSAVE,
    );
    if smep {
        cr4.insert(Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION);
    }
    if smap {
        cr4.insert(Cr4Flags::SUPERVISOR_MODE_ACCESS_PREVENTION);
    }
    // SAFETY: 只改 CR4 控制位，依赖的 CPU 特性已检查
    unsafe {
        Cr4::write(cr4);
    }

    let mut xcr0 = XCr0::read();
    xcr0.insert(XCr0Flags::X87 | XCr0Flags::SSE);
    // SAFETY: 只改 XCR0 的 x87/SSE 位
    unsafe {
        XCr0::write(xcr0);
    }

    init_traps();

    Some(CpuSummary {
        arch: "x86_64",
        hypervisor,
        kvm,
        smep,
        smap,
    })
}

const ENTRY_SIZE: usize = size_of::<Entry<HandlerFunc>>();
const _: () = assert!(size_of::<InterruptDescriptorTable>() == 256 * ENTRY_SIZE);
const _: () = assert!(offset_of!(InterruptDescriptorTable, double_fault) == 8 * ENTRY_SIZE);
const _: () = assert!(offset_of!(InterruptDescriptorTable, page_fault) == 14 * ENTRY_SIZE);

#[repr(align(16))]
/// double fault 专用 IST 栈
struct DoubleFaultStack {
    #[allow(dead_code)]
    data: [u8; 4096],
}

static DOUBLE_FAULT_STACK: DoubleFaultStack = DoubleFaultStack { data: [0; 4096] };

static GDT: OnceLock<GlobalDescriptorTable> = OnceLock::new();
static TSS: OnceLock<TaskStateSegment> = OnceLock::new();
static IDT: OnceLock<InterruptDescriptorTable> = OnceLock::new();

struct GdtSelectors {
    code: SegmentSelector,
    data: SegmentSelector,
    tss: SegmentSelector,
}

/// 加载早期 GDT/TSS/IDT
fn init_traps() {
    interrupts::disable();
    init_tss();
    let selectors = init_gdt();
    load_gdt(selectors);
    init_idt();
    load_idt();
}

/// 建立 TSS 和 double fault IST
fn init_tss() {
    let base = &DOUBLE_FAULT_STACK as *const DoubleFaultStack as *const u8;
    // SAFETY: DOUBLE_FAULT_STACK 是有效的静态存储
    let stack_top = unsafe { base.add(size_of::<DoubleFaultStack>()) as usize };

    let mut tss = TaskStateSegment::new();
    tss.interrupt_stack_table[0] = VirtAddr::new(stack_top as u64);
    let _ = TSS.set(tss);
}

/// 建立 GDT 和 TSS 描述符
fn init_gdt() -> GdtSelectors {
    let tss_ref = TSS.get().unwrap();

    let mut gdt = GlobalDescriptorTable::new();
    let code = gdt.append(Descriptor::kernel_code_segment());
    let data = gdt.append(Descriptor::kernel_data_segment());
    let tss = gdt.append(Descriptor::tss_segment(tss_ref));
    let _ = GDT.set(gdt);

    GdtSelectors { code, data, tss }
}

/// 加载 GDT，刷新 CS/SS，加载 TR
fn load_gdt(selectors: GdtSelectors) {
    GDT.get().unwrap().load();

    // lgdt 不会重新加载段寄存器，旧描述符仍被 CS/SS 缓存
    // SAFETY: 选择子来自刚加载的 GDT
    unsafe {
        CS::set_reg(selectors.code);
        SS::set_reg(selectors.data);
        load_tss(selectors.tss);
    }
}

/// 用入口表填充 IDT
fn init_idt() {
    let mut idt = InterruptDescriptorTable::new();
    let table = entry_table();

    // SAFETY: IDT 内部就是 256 个 Entry，布局有编译期断言
    let entries = unsafe { idt_entries(&mut idt) };

    for vector in 0..256 {
        let offset = table[vector];
        let addr = VirtAddr::new((table.as_ptr() as usize).wrapping_add(offset) as u64);
        // SAFETY: 入口地址来自汇编表，IDT 元素有效
        unsafe {
            entries[vector].set_handler_addr(addr);
        }
    }

    let offset = table[8];
    let double_fault = VirtAddr::new((table.as_ptr() as usize).wrapping_add(offset) as u64);
    // SAFETY: double fault 使用 TSS IST0
    unsafe {
        idt.double_fault
            .set_handler_addr(double_fault)
            .set_stack_index(0);
    }

    let _ = IDT.set(idt);
}

/// 加载 IDT
fn load_idt() {
    IDT.get().unwrap().load();
}

// SAFETY: IDT 布局由 x86_64 库固定，断言已检查
unsafe fn idt_entries(idt: &mut InterruptDescriptorTable) -> &mut [Entry<HandlerFunc>; 256] {
    unsafe { &mut *(idt as *mut InterruptDescriptorTable as *mut [Entry<HandlerFunc>; 256]) }
}
