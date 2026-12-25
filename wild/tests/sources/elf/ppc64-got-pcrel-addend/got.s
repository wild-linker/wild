.abiversion 2
.machine power10

.text

.globl load_got_pcrel_addend
.type load_got_pcrel_addend, @function
load_got_pcrel_addend:
  pld 3, pair+8@got@pcrel
  ld 3, 0(3)
  blr
.size load_got_pcrel_addend, .-load_got_pcrel_addend

.section .note.GNU-stack,"",@progbits
