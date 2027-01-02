.section merge_relocs,"aM",@progbits,8
.globl merge_table
merge_table:
    .dc.a val_a
    .dc.a val_b

.section .rodata,"a",@progbits
.globl val_a
val_a:
    .long 11

.globl val_b
val_b:
    .long 31
