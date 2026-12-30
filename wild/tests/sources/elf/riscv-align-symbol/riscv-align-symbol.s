/*
 * All six bytes of alignment padding are removed. A label inside the padding
 * moves back by the full six bytes, even if this puts it before the section.
//#AbstractConfig:base
//#Compiler:clang
//#LinkArgs:-nostdlib -static -Ttext=0x400000
//#ExpectSym:inside address=0x3ffffe,size=4
//#ExpectSym:after address=0x400000

// The end of before moves behind its start, so the size wraps at XLEN.
//#Config:riscv64:base
//#Arch:riscv64
//#ExpectSym:before address=0x400000,size=0xfffffffffffffffe

//#Config:riscv32:base
//#Arch:riscv32
//#ExpectSym:before address=0x400000,size=0xfffffffe
*/

.option rvc
.option norelax
.text
.balign 8
.globl before
before:
    .size before, 4
    .4byte 0x00000013
    .2byte 0x0001
    .reloc before, R_RISCV_ALIGN, 6

.globl inside
.set inside, before + 4
.size inside, 4

.globl after
after:
    c.nop

.globl _start
_start:
    li a0, 42
    li a7, 93
    ecall
