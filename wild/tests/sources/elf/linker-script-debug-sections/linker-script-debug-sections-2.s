.section .text.in_group,"axG",@progbits,grp,comdat
.weak in_group
in_group:
  ret

// These refer to the discarded copy of `in_group`.
.section .debug_info,"",@progbits
.quad .text.in_group

.section .debug_line,"",@progbits
.quad .text.in_group

.section .debug_sorted.a,"",@progbits
.long 0x11111111

.section .note.GNU-stack,"",@progbits
