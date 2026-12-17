/*
A ULEB128 value must keep the number of bytes that the assembler reserved for it.

//#AbstractConfig:default
//#LinkArgs: -nostdlib -static --relax --gc-sections
// GNU ld leaves the value for the discarded function unchanged.
//#ReferenceLinkers:lld

//#AbstractConfig:overflow:default
//#CompArgs:-Wa,--defsym,OVERFLOW=1
//#ExpectError:does not fit in the 1 reserved bytes|exceeds available space

//#Config:shrink-riscv64:default
//#Arch: riscv64
//#CompArgs: -march=rv64gc
//#ExpectSectionBytes:.gcc_except_table=0xc00055
//#ExpectSectionBytes:.debug_test=0xc00055800066

//#Config:shrink-riscv32:default
//#Arch: riscv32
//#CompArgs: -march=rv32gc
//#ExpectSectionBytes:.gcc_except_table=0xa00055
//#ExpectSectionBytes:.debug_test=0xa00055800066

//#Config:overflow-riscv64:overflow
//#Arch: riscv64

//#Config:overflow-riscv32:overflow
//#Arch: riscv32
*/

.section .text, "ax", @progbits
.globl _start
.type _start, @function
_start:
    /* 128 bytes before relaxation, 64 (riscv64) or 32 (riscv32) after. */
.Lcalls_start:
    .rept 16
    call foo
    .endr
.Lcalls_end:
    li a0, 42
    li a7, 93
    ecall
.size _start, .-_start

.type foo, @function
foo:
    ret
.size foo, .-foo

.section .text.discarded, "ax", @progbits
.Ldiscarded_start:
    .rept 20
    call foo
    .endr
.Ldiscarded_end:

.section .gcc_except_table, "aR", @progbits
    .uleb128 .Lcalls_end - .Lcalls_start
    .byte 0x55

.section .debug_test, "", @progbits
    .uleb128 .Lcalls_end - .Lcalls_start
    .byte 0x55
    .uleb128 .Ldiscarded_end - .Ldiscarded_start
    .byte 0x66

.ifdef OVERFLOW
.section .text.large, "axR", @progbits
.Llarge_start:
    .zero 400
.Llarge_end:

.section .debug_overflow, "", @progbits
.Lone_byte:
    .byte 0
    .reloc .Lone_byte, R_RISCV_SET_ULEB128, .Llarge_end
    .reloc .Lone_byte, R_RISCV_SUB_ULEB128, .Llarge_start
.endif
