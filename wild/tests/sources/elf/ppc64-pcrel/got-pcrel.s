.abiversion 2
.machine power10

.text

# R_PPC64_GOT_PCREL34
.globl load_got_pcrel
.type load_got_pcrel, @function
load_got_pcrel:
  pld 3, payload@got@pcrel
  ld 3, 0(3)
  blr
.size load_got_pcrel, .-load_got_pcrel

# R_PPC64_GOT_PCREL34 + R_PPC64_PCREL_OPT, as the compiler emits them. The addend of the latter is
# the distance from the `pld` to the instruction that uses the address it loads.
.globl load_got_pcrel_opt
.type load_got_pcrel_opt, @function
load_got_pcrel_opt:
  pld 9, payload@got@pcrel
1:
  .reloc 1b-8, R_PPC64_PCREL_OPT, .-(1b-8)
  ld 3, 0(9)
  blr
.size load_got_pcrel_opt, .-load_got_pcrel_opt

.section .note.GNU-stack,"",@progbits
