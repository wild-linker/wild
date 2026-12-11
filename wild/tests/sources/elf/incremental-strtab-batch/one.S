#ifndef COUNT
#define COUNT 1
#endif
.altmacro
.macro symbol n
.local one_local_\n
.set one_local_\n,\n
.endm
.set .Li,0
.rept COUNT
symbol %.Li
.set .Li,.Li+1
.endr
.section .note.GNU-stack,"",@progbits
