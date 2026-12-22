// A section of 12 bytes with an R_RISCV_ALIGN relocation at offset 4 whose addend is ADDEND.
.option push
.option norvc
.section .text.align,"ax",@progbits
.globl align_test
align_test:
    .word 0x00158513
    .space 8, 0
    .reloc align_test + 4, R_RISCV_ALIGN, ADDEND
.option pop
