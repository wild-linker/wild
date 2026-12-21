// Identical to the CIE that `_start` uses, so we don't write this copy.
.section .text.second_no_personality,"ax",@progbits
.globl second_no_personality
second_no_personality:
    .cfi_startproc
    ret
    .cfi_endproc

// The first copy of this CIE that we keep, since the earlier copy's FDE is dead.
.section .text.second_with_personality,"ax",@progbits
.globl second_with_personality
second_with_personality:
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

// The CIE has the same bytes as the one in third.s, but its personality is a different, local
// symbol, so both copies are kept.
.section .text.second_with_local_personality,"ax",@progbits
.globl second_with_local_personality
second_with_local_personality:
    .cfi_startproc
    .cfi_personality 0x1b, local_pers
    ret
    .cfi_endproc

.section .text.local_pers,"ax",@progbits
local_pers:
    ret

.section .note.GNU-stack,"",@progbits
