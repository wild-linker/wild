/*
//#AbstractConfig:default
//#LinkArgs: -nostdlib -static --relax --relax-gp
//#ReferenceLinkers:lld
//#ExpectSym:load_near size=6
//#ExpectSym:load_far

//#Config:riscv64:default
//#Arch: riscv64
//#CompArgs: -march=rv64gc

//#Config:riscv32:default
//#Arch: riscv32
//#CompArgs: -march=rv32gc
*/

.section .text, "ax", @progbits

.globl _start
.type _start, @function
_start:
    .option push
    .option norelax
    la gp, __global_pointer$
    .option pop

    call load_near
    li  t0, 0x7ff
    bne a0, t0, .Lfail

    call load_far
    li  t0, 0x1234
    bne a0, t0, .Lfail

    li a0, 42
    li a7, 93
    ecall
.Lfail:
    li a0, 1
    li a7, 93
    ecall
.size _start, .-_start

.globl load_near
.type load_near, @function
load_near:
    lui a0, %hi(near_sym)
    lw  a0, %lo(near_sym)(a0)
    ret
.size load_near, .-load_near

.globl load_far
.type load_far, @function
load_far:
    lui a0, %hi(far_sym)
    lw  a0, %lo(far_sym)(a0)
    ret
.size load_far, .-load_far

.section .sdata, "aw", @progbits
near_sym:
    .word 0x7ff
    .zero 0x1000
far_sym: 
    .word 0x1234

