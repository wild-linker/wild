    .section .rodata.b,"S",@
    .globl duplicate
duplicate:
    .asciz "foobar"
    .size duplicate, 7

    # Both copies must stay in place in a segment with stricter alignment.
    .section .rodata.aligned,"S",@
    .p2align 2
    .asciz "bar"
    .globl aligned
aligned:
    .asciz "bar"
    .size aligned, 4

    .section .data.ptr,"",@
    .globl pointers
pointers:
    .int32 whole+3
    .int32 middle-3
    .size pointers, 8
