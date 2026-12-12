.text
.p2align 2
.globl padding2_anchor
.type padding2_anchor, %function
// Differs from padding1.s so that the two don't get folded together.
padding2_anchor:
    ret
    .space 0x04000000
