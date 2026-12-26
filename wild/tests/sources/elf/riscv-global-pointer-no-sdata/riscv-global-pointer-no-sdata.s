/*
//#AbstractConfig:default
//#LinkArgs: -nostdlib -static --relax --relax-gp
//#ReferenceLinkers:bfd
//#ExpectSym:load_ro size=12

//#Config:riscv64:default
//#Arch: riscv64
//#CompArgs: -march=rv64g

//#Config:riscv32:default
//#Arch: riscv32
//#CompArgs: -march=rv32g
*/

.section .text, "ax", @progbits

.globl _start
.type _start, @function
_start:
    .option push
    .option norelax
    la gp, __global_pointer$
    .option pop

    call load_ro
    li  t0, 0x7ff
    bne a0, t0, .Lfail

    li a0, 42
    li a7, 93
    ecall
.Lfail:
    li a0, 1
    li a7, 93
    ecall
.size _start, .-_start

.globl load_ro
.type load_ro, @function
load_ro:
    lui a0, %hi(ro_sym)
    lw  a0, %lo(ro_sym)(a0)
    ret
.size load_ro, .-load_ro

.section .rodata, "a", @progbits
ro_sym:
    .word 0x7ff
