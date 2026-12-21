/*
//#AbstractConfig:default
//#LinkArgs: -nostdlib -static
//#DiffIgnore:file-header.entry

//#Config:riscv64:default
//#Arch: riscv64
//#CompArgs: -march=rv64gc

//#Config:riscv32:default
//#Arch: riscv32
//#CompArgs: -march=rv32gc
*/

.globl _start
_start:
    la      a0, aligned_sym
    andi    a1, a0, 31
    bnez    a1, .Lfail
    lla     a0, aligned_8
    andi    a1, a0, 7
    bnez    a1, .Lfail
    lla     a0, aligned_4
    andi    a1, a0, 3
    bnez    a1, .Lfail
    li      a0, 42
    li      a7, 93
    ecall

.Lfail:
    li      a0, 1
    li      a7, 93
    ecall

.p2align 5
.globl aligned_sym
aligned_sym:
    ret

/* Alignments of twice the smallest instruction size, where the padding is a power of two that's
 * smaller than the requested alignment. */
.p2align 4
.option norvc
    nop
.p2align 3
.globl aligned_8
aligned_8:
.option rvc
    c.nop
.p2align 2
.globl aligned_4
aligned_4:
    ret
