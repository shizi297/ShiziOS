//! 中断入口与寄存器帧
use core::mem::{offset_of, size_of};

use crate::exceptions::exception_dispatch;

/// 中断、异常、系统调用时保存的通用寄存器
///
/// syscall 参数依次使用 rdi、rsi、rdx、r10、r8、r9
/// rcx、r11 在 syscall 时分别保存用户 rip、rflags
#[repr(C)]
pub struct GeneralRegs {
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub rbx: u64,
    pub rbp: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
}


/// CPU 压入的硬件帧
#[repr(C)]
pub struct HardwareFrame {
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}


/// 中断、异常、系统调用和信号处理时保存的完整上下文
#[repr(C)]
pub struct PtRegs {
    pub regs: GeneralRegs,
    pub vector: u64,
    pub error: u64,
    pub hw: HardwareFrame,
}


const OFF_REGS: usize = offset_of!(PtRegs, regs);
const REGS_SIZE: usize = OFF_REGS + size_of::<GeneralRegs>();
// 跳过 regs、vector、error，得到 iret 帧起点
const FRAME_SKIP: usize = REGS_SIZE + 16;

const OFF_RDI: usize = OFF_REGS + offset_of!(GeneralRegs, rdi);
const OFF_RSI: usize = OFF_REGS + offset_of!(GeneralRegs, rsi);
const OFF_RDX: usize = OFF_REGS + offset_of!(GeneralRegs, rdx);
const OFF_RCX: usize = OFF_REGS + offset_of!(GeneralRegs, rcx);
const OFF_RAX: usize = OFF_REGS + offset_of!(GeneralRegs, rax);
const OFF_R8: usize = OFF_REGS + offset_of!(GeneralRegs, r8);
const OFF_R9: usize = OFF_REGS + offset_of!(GeneralRegs, r9);
const OFF_R10: usize = OFF_REGS + offset_of!(GeneralRegs, r10);
const OFF_R11: usize = OFF_REGS + offset_of!(GeneralRegs, r11);
const OFF_RBX: usize = OFF_REGS + offset_of!(GeneralRegs, rbx);
const OFF_RBP: usize = OFF_REGS + offset_of!(GeneralRegs, rbp);
const OFF_R12: usize = OFF_REGS + offset_of!(GeneralRegs, r12);
const OFF_R13: usize = OFF_REGS + offset_of!(GeneralRegs, r13);
const OFF_R14: usize = OFF_REGS + offset_of!(GeneralRegs, r14);
const OFF_R15: usize = OFF_REGS + offset_of!(GeneralRegs, r15);

// CPU 自动压入 error code 的异常向量
const ERROR_CODE_BITMAP: u64 = (1 << 8)
    | (1 << 10)
    | (1 << 11)
    | (1 << 12)
    | (1 << 13)
    | (1 << 14)
    | (1 << 17)
    | (1 << 21)
    | (1 << 29)
    | (1 << 30);


// 每个 vector 的入口相对表起点的偏移
// init 用表基址 + 偏移得到绝对入口地址
// SAFETY: irq_entry_table 由本文件汇编定义，只读
unsafe extern "C" {
    static irq_entry_table: [usize; 256];
}

/// 返回各向量入口相对表的偏移
pub(crate) fn entry_table() -> &'static [usize; 256] {
    // SAFETY: irq_entry_table 由下方汇编提供，只读
    unsafe { &irq_entry_table }
}

/// 中断入口公共路径
///
/// SAFETY: 只能由 IRQ 入口跳转进入，栈布局与 PtRegs 匹配
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub extern "C" fn common_interrupt() -> ! {
    core::arch::naked_asm!(
        "sub rsp, {regs_size}",
        "mov [rsp + {off_rdi}], rdi",
        "mov [rsp + {off_rsi}], rsi",
        "mov [rsp + {off_rdx}], rdx",
        "mov [rsp + {off_rcx}], rcx",
        "mov [rsp + {off_rax}], rax",
        "mov [rsp + {off_r8}], r8",
        "mov [rsp + {off_r9}], r9",
        "mov [rsp + {off_r10}], r10",
        "mov [rsp + {off_r11}], r11",
        "mov [rsp + {off_rbx}], rbx",
        "mov [rsp + {off_rbp}], rbp",
        "mov [rsp + {off_r12}], r12",
        "mov [rsp + {off_r13}], r13",
        "mov [rsp + {off_r14}], r14",
        "mov [rsp + {off_r15}], r15",
        "mov r12, rsp",
        "and rsp, -16",
        "mov rdi, r12",
        "call {dispatch}",
        "mov rsp, r12",
        "mov rdi, [rsp + {off_rdi}]",
        "mov rsi, [rsp + {off_rsi}]",
        "mov rdx, [rsp + {off_rdx}]",
        "mov rcx, [rsp + {off_rcx}]",
        "mov rax, [rsp + {off_rax}]",
        "mov r8, [rsp + {off_r8}]",
        "mov r9, [rsp + {off_r9}]",
        "mov r10, [rsp + {off_r10}]",
        "mov r11, [rsp + {off_r11}]",
        "mov rbx, [rsp + {off_rbx}]",
        "mov rbp, [rsp + {off_rbp}]",
        "mov r12, [rsp + {off_r12}]",
        "mov r13, [rsp + {off_r13}]",
        "mov r14, [rsp + {off_r14}]",
        "mov r15, [rsp + {off_r15}]",
        "add rsp, {frame_skip}",
        "iretq",
        regs_size = const REGS_SIZE,
        frame_skip = const FRAME_SKIP,
        off_rdi = const OFF_RDI,
        off_rsi = const OFF_RSI,
        off_rdx = const OFF_RDX,
        off_rcx = const OFF_RCX,
        off_rax = const OFF_RAX,
        off_r8 = const OFF_R8,
        off_r9 = const OFF_R9,
        off_r10 = const OFF_R10,
        off_r11 = const OFF_R11,
        off_rbx = const OFF_RBX,
        off_rbp = const OFF_RBP,
        off_r12 = const OFF_R12,
        off_r13 = const OFF_R13,
        off_r14 = const OFF_R14,
        off_r15 = const OFF_R15,
        dispatch = sym exception_dispatch,
    );
}

// 入口栈布局（低地址到高地址）：
//   无 error code 向量：push 0，再 push vector
//   有 error code 向量：硬件已压 error，只 push vector
//
//   [rsp]      vector
//   [rsp+8]    error
//   [rsp+16]   rip
//   [rsp+24]   cs
//   [rsp+32]   rflags
//   [rsp+40]   rsp
//   [rsp+48]   ss
//
// 进入 common_interrupt 时按此布局访问 vector/error
core::arch::global_asm!(
    r#"
.altmacro

.macro IRQ_ENTRY vector, has_error
    .globl irq_entry_\vector
    .type irq_entry_\vector, @function
    .align 8
irq_entry_\vector:
    .if \has_error == 0
        push 0
    .endif
    push \vector
    jmp common_interrupt
.endm

.macro TABLE_ENTRY vector
    .quad irq_entry_\vector - irq_entry_table
.endm

.section .text.irq_entries, "ax"
.align 8
.set vector, 0
.rept 32
    .if (({bitmap} >> vector) & 1) != 0
        IRQ_ENTRY %vector, 1
    .else
        IRQ_ENTRY %vector, 0
    .endif
    .set vector, vector + 1
.endr

.set vector, 32
.rept 224
    IRQ_ENTRY %vector, 0
    .set vector, vector + 1
.endr

.section .rodata
.align 8
.globl irq_entry_table
.type irq_entry_table, @object
irq_entry_table:
.set vector, 0
.rept 256
    TABLE_ENTRY %vector
    .set vector, vector + 1
.endr
.size irq_entry_table, . - irq_entry_table
"#,
    bitmap = const ERROR_CODE_BITMAP,
);
