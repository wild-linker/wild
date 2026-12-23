.abiversion 2
.machine power10

.text

# Data that comes before the code that refers to it, so that the displacement is negative.
.balign 8
before:
  .quad 42

# R_PPC64_PCREL34 on `pla`.
.globl load_pcrel
.type load_pcrel, @function
load_pcrel:
  pla 3, payload@pcrel
  ld 3, 0(3)
  blr
.size load_pcrel, .-load_pcrel

# R_PPC64_PCREL34 on `pld`, with an addend.
.globl load_pcrel_addend
.type load_pcrel_addend, @function
load_pcrel_addend:
  pld 3, pair+8@pcrel
  blr
.size load_pcrel_addend, .-load_pcrel_addend

# R_PPC64_PCREL34 with a negative displacement. The function is in a separate section from `before`
# so that the assembler can't compute the displacement itself and has to emit a relocation.
.section .text.load_pcrel_negative, "ax", @progbits
.globl load_pcrel_negative
.type load_pcrel_negative, @function
load_pcrel_negative:
  pld 3, before@pcrel
  blr
.size load_pcrel_negative, .-load_pcrel_negative

.section .note.GNU-stack,"",@progbits
