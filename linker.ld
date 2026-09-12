ENTRY(_start)

mmio        = 0xfffffffff8000000;
fb          = 0xfffffffffc000000;
bootboot    = 0xffffffffffe00000;
environment = 0xffffffffffe01000;

PHDRS
{
  all PT_LOAD FLAGS(7);    
}

SECTIONS
{
    . = 0xffffffffffe02000;
    
    .text : {
        KEEP(*(.text.boot))
        *(.text .text.*)
    } :all

    . = ALIGN(8);
    __fixup_start = .;
    .fixup : {
        KEEP(*(.fixup))
    } :all
    . = ALIGN(8);
    __fixup_end = .;

    .rodata : {
        . = ALIGN(8);
        __ex_table_start = .;
        KEEP(*(__ex_table))
        . = ALIGN(8);
        __ex_table_end = .;

        *(.rodata .rodata.*)
    } :all

    . = ALIGN(8);
    .kobject : {
        KEEP(*(.kobject))
        KEEP(*(.kobject.*))
    } :all

    .initcall : ALIGN(8) {
        __start_initcall_fs_0 = .;
        KEEP(*(.initcall_fs_0))
        __stop_initcall_fs_0 = .;
    
        __start_initcall_kthreadtest_0 = .;
        KEEP(*(.initcall_kthreadtest_0))
        __stop_initcall_kthreadtest_0 = .;
    
        __start_initcall_drivers_0 = .;
        KEEP(*(.initcall_drivers_0))
        __stop_initcall_drivers_0 = .;
    
        __start_initcall_exec_0 = .;
        KEEP(*(.initcall_exec_0))
        __stop_initcall_exec_0 = .;
    } :all

    .data : {
        *(.data .data.*)
        . = ALIGN(8);
        PROVIDE(__stack_chk_guard = .);
        LONG(0x595e9fbd94fda766);
    } :all

    . = ALIGN(8);
    __init_array_start = .;
    .init_array : {
        KEEP(*(.init_array))
        KEEP(*(.init_array.*))
    } :all
    __init_array_end = .;

    . = ALIGN(8);
    __fini_array_start = .;
    .fini_array : {
        KEEP(*(.fini_array))
        KEEP(*(.fini_array.*))
    } :all
    __fini_array_end = .;

    .bss : {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(16);
        __bss_end = .;
    } :all

    /DISCARD/ : { 
        *(.eh_frame) 
        *(.comment) 
    }
}