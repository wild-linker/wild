/*
// Relocation tables don't have to be sorted by offset. Here the table is in the reverse order to the
// code, so relaxation has to delete bytes, move later relocations and compute alignment padding
// without relying on table order.
//#AbstractConfig:default
//#Arch: riscv64
//#Mode: static
//#CompArgs: -march=rv64gc
//#LinkArgs: -nostdlib -static --relax
//#ReferenceLinkers: lld
//#DiffEnabled: false

//#Config:reversed:default

// Each CALL is separated from its RELAX by the other CALL.
//#Config:interleaved:default
//#CompArgs: -march=rv64gc -Wa,--defsym,INTERLEAVED=1
*/

/* Stop the assembler from adding relaxation relocations of its own. */
.option norelax
.option norvc

.section .text, "ax", @progbits
.p2align 4

.globl _start
.type _start, @function
_start:
    li a0, 0
.Lcall1:
    .4byte 0x00000097 /* auipc ra, 0 */
    .4byte 0x000080e7 /* jalr ra, 0(ra) */
.Lcall2:
    .4byte 0x00000097
    .4byte 0x000080e7
.Lalign:
    .4byte 0x00000013, 0x00000013, 0x00000013 /* nop */
aligned:
    la t0, aligned
    andi t0, t0, 15
    bnez t0, .Lfail
    li a7, 93
    ecall
.Lfail:
    li a0, 1
    li a7, 93
    ecall
.size _start, .-_start

.type add20, @function
add20:
    addi a0, a0, 20
    ret
.size add20, .-add20

.type add22, @function
add22:
    addi a0, a0, 22
    ret
.size add22, .-add22

.reloc .Lalign, R_RISCV_ALIGN, 12
.ifdef INTERLEAVED
.reloc .Lcall2, R_RISCV_CALL, add22
.reloc .Lcall1, R_RISCV_CALL, add20
.reloc .Lcall2, R_RISCV_RELAX, 0
.reloc .Lcall1, R_RISCV_RELAX, 0
.else
.reloc .Lcall2, R_RISCV_CALL, add22
.reloc .Lcall2, R_RISCV_RELAX, 0
.reloc .Lcall1, R_RISCV_CALL, add20
.reloc .Lcall1, R_RISCV_RELAX, 0
.endif
