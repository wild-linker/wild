/*
//#AbstractConfig:default
//#LinkArgs:-nostdlib -static -T ./layout.ld
//#ReferenceLinkers:bfd,lld
//#DiffEnabled:false

//#Config:riscv64:default
//#Arch: riscv64
//#CompArgs: -march=rv64gc

//#Config:riscv32:default
//#Arch: riscv32
//#CompArgs: -march=rv32gc
*/

.section .text, "ax", @progbits
/* With this alignment, removing the padding below doesn't shrink the output section. */
.option push
.option norelax
.p2align 6
.option pop
.globl _start
_start:
    li a0, 42
    li a7, 93
    .p2align 3
.globl after
after:
    ecall

.data
    .4byte 0
