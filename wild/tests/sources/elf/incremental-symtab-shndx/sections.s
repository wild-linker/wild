.altmacro
.macro section n
.section section_\n,"a",@progbits
.byte 0
.endm
.set .Li,0
.rept 0xff00
section %.Li
.set .Li,.Li+1
.endr
.section .note.GNU-stack,"",@progbits
