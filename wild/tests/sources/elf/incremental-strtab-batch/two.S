#ifndef COUNT
#define COUNT 60
#endif
.altmacro
.macro symbol n
.local two_local_\n
.set two_local_\n,\n
.endm
.set .Li,0
.rept COUNT
symbol %.Li
.set .Li,.Li+1
.endr
.section .note.GNU-stack,"",@progbits
