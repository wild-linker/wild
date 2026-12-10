#ifndef SIZE
#define SIZE 32
#endif
#ifndef BSS_SIZE
#define BSS_SIZE 32
#endif

.section pool,"a",@progbits,unique,1
.p2align 3
.globl a
.type a,@object
a:
    .byte 10
    .space SIZE-1
.size a,SIZE

#ifdef EXTRA
.section pool,"a",@progbits,unique,2
.p2align 3
    .byte EXTRA_VALUE
    .space EXTRA-1
#endif

.section .bss.a,"aw",@nobits
.p2align 3
.globl a_bss
.type a_bss,@object
a_bss:
    .space BSS_SIZE
.size a_bss,BSS_SIZE
.section .note.GNU-stack,"",@progbits
