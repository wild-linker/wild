#ifndef VARIANT
#define VARIANT 0
#endif

.file "provider.c"
.text
.globl answer
.type answer,@function
answer:
    mov $42, %eax
    ret
#if VARIANT
    .space 48-(.-answer)
#else
    .space 16-(.-answer)
#endif
.size answer,.-answer

.local absolute_local
.set absolute_local,123+198*VARIANT

.data
    .space 8*VARIANT
.type unreferenced_local,@object
unreferenced_local:
    .long 1
.size unreferenced_local,4

#if VARIANT
.globl added_global
.type added_global,@object
added_global:
    .long 2
.size added_global,4
.type new_local_with_a_longer_name,@object
new_local_with_a_longer_name:
    .quad 3
.size new_local_with_a_longer_name,8
.irp n,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
.local extra_symbol_\n
.set extra_symbol_\n,\n
.endr
#else
.globl removed_global
.type removed_global,@object
removed_global:
    .long 2
.size removed_global,4
.type old_local,@object
old_local:
    .long 3
.size old_local,4
#endif
.globl hidden_global
.type hidden_global,@object
hidden_global:
    .long 9
.size hidden_global,4
.section .note.GNU-stack,"",@progbits
