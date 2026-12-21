#ifndef VARIANT
#define VARIANT 0
#endif
.file "retained.c"
.local retained_local
.set retained_local,1+100*VARIANT
.globl retained_global
.set retained_global,2+100*VARIANT
#if !VARIANT
.local retained_extra
.set retained_extra,3
#endif
.section .note.GNU-stack,"",@progbits
