.abiversion 2
.section .provided,"ax",@progbits
.globl _savegpr0_14
.type _savegpr0_14, @function
_savegpr0_14:
  std 14, -144(1)
  b _savegpr0_15
.size _savegpr0_14, .-_savegpr0_14

.section .note.GNU-stack,"",@progbits
