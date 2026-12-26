use core::sync::atomic::{AtomicPtr, Ordering};

use arch_address::VirtAddr;

use crate::{AddressFault, AddressFaultHandler};

use crate::extable::find_fixup;
use x86_64::registers::control::Cr2;

use crate::entry::PtRegs;

fn exception_name(vector: usize) -> &'static str {
    match vector {
        0 => "Divide Error",
        1 => "Debug",
        2 => "Non-Maskable Interrupt",
        3 => "Breakpoint",
        4 => "Overflow",
        5 => "Bound Range Exceeded",
        6 => "Invalid Opcode",
        7 => "Device Not Available",
        8 => "Double Fault",
        9 => "Coprocessor Segment Overrun",
        10 => "Invalid TSS",
        11 => "Segment Not Present",
        12 => "Stack-Segment Fault",
        13 => "General Protection Fault",
        14 => "Page Fault",
        16 => "x87 Floating-Point Exception",
        17 => "Alignment Check",
        18 => "Machine Check",
        19 => "SIMD Floating-Point Exception",
        20 => "Virtualization Exception",
        21 => "Control Protection Exception",
        28 => "Hypervisor Injection Exception",
        29 => "VMM Communication Exception",
        30 => "Security Exception",
        _ => "Reserved",
    }
}

/// 保存当前注册的 #PF 处理函数
struct AddressFaultSlot(AtomicPtr<()>);

impl AddressFaultSlot {
    const fn new() -> Self {
        Self(AtomicPtr::new(core::ptr::null_mut()))
    }

    fn set(&self, handler: AddressFaultHandler) {
        // SAFETY: 函数指针只是通过裸指针保存，读取时还原为同一类型
        let ptr = handler as usize as *mut ();
        self.0.store(ptr, Ordering::Release);
    }

    fn get(&self) -> Option<AddressFaultHandler> {
        let ptr = self.0.load(Ordering::Acquire);

        if ptr.is_null() {
            None
        } else {
            // SAFETY: set 只写入同类型函数指针
            Some(unsafe { core::mem::transmute::<*mut (), AddressFaultHandler>(ptr) })
        }
    }
}

static ADDRESS_FAULT_HANDLER: AddressFaultSlot = AddressFaultSlot::new();

/// 注册 #PF 处理函数
pub fn set_address_fault_handler(handler: AddressFaultHandler) {
    ADDRESS_FAULT_HANDLER.set(handler);
}

// 错误码 bit2：fault 来自用户态
const PF_USER: u64 = 1 << 2;

/// 内核 #PF 先查 extable，再交给后期 handler
///
/// SAFETY: entry 传入当前中断帧，布局与 PtRegs 匹配
#[unsafe(no_mangle)]
pub extern "C" fn exception_dispatch(regs: *mut PtRegs) {
    // SAFETY: entry 保证 regs 指向当前中断帧
    let regs = unsafe { &mut *regs };
    let vector = regs.vector as usize;
    let name = exception_name(vector);

    let cr2 = if vector == 14 {
        let error = regs.error;
        let addr = Cr2::read_raw();

        // 内核 fault 先尝试 extable 修复
        if error & PF_USER == 0 {
            if let Some(fixup) = find_fixup(regs.hw.rip as usize) {
                regs.hw.rip = fixup as u64;

                return;
            }
        }

        let user = error & PF_USER != 0;

        if let Some(handler) = ADDRESS_FAULT_HANDLER.get() {
            let info = AddressFault {
                addr: VirtAddr::new(addr as usize),
                rip: VirtAddr::new(regs.hw.rip as usize),
                error,
                user,
            };

            if handler(info) {
                return;
            }
        }
        Some(addr)
    } else {
        None
    };

    panic!(
        concat!(
            "exception {}: {}\r\n",
            "  vector={:#x} error={:#x}\r\n",
            "  rip={:#x} cs={:#x} rflags={:#x}\r\n",
            "  rsp={:#x} ss={:#x}\r\n",
            "  rax={:#x} rbx={:#x} rcx={:#x} rdx={:#x}\r\n",
            "  rsi={:#x} rdi={:#x} rbp={:#x}\r\n",
            "  r8={:#x} r9={:#x} r10={:#x} r11={:#x}\r\n",
            "  r12={:#x} r13={:#x} r14={:#x} r15={:#x}\r\n",
            "  cr2={cr2:x?}"
        ),
        vector,
        name,
        regs.vector,
        regs.error,
        regs.hw.rip,
        regs.hw.cs,
        regs.hw.rflags,
        regs.hw.rsp,
        regs.hw.ss,
        regs.regs.rax,
        regs.regs.rbx,
        regs.regs.rcx,
        regs.regs.rdx,
        regs.regs.rsi,
        regs.regs.rdi,
        regs.regs.rbp,
        regs.regs.r8,
        regs.regs.r9,
        regs.regs.r10,
        regs.regs.r11,
        regs.regs.r12,
        regs.regs.r13,
        regs.regs.r14,
        regs.regs.r15,
        cr2 = cr2,
    );
}
