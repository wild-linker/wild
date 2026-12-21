// Identical to the CIE in second.s, so this FDE points at that copy.
.section .text.third_with_personality,"ax",@progbits
.globl third_with_personality
third_with_personality:
    .cfi_startproc
    .cfi_personality 0x9b, DW.ref.pers
    ret
    .cfi_endproc

.hidden DW.ref.pers
.weak DW.ref.pers
.section .data.rel.local.DW.ref.pers,"awG",@progbits,DW.ref.pers,comdat
.align 8
.type DW.ref.pers, @object
.size DW.ref.pers, 8
DW.ref.pers:
    .quad pers

// Same bytes as the CIE in second.s that uses `local_pers`, but this `local_pers` is our own.
.section .text.third_with_local_personality,"ax",@progbits
.globl third_with_local_personality
third_with_local_personality:
    .cfi_startproc
    .cfi_personality 0x1b, local_pers
    ret
    .cfi_endproc

.section .text.local_pers,"ax",@progbits
local_pers:
    ret

.section .note.GNU-stack,"",@progbits
