.section .text.pre_func, "ax", @progbits
.globl pre_func
.p2align 0
pre_func:
  nop
  ret

.section .text.unaligned_fn, "ax", @progbits
.globl unaligned_fn
.p2align 0
unaligned_fn:
  ret

.section .text.aligned_fn, "ax", @progbits
.globl aligned_fn
.p2align 4
aligned_fn:
  ret
