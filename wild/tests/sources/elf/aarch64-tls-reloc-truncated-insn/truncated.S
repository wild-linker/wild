// A one-byte executable section with a relocation of type RELOC at offset zero. The instruction
// that the relocation applies to would need four bytes.
.section .text.truncated,"ax",@progbits
.globl truncated
truncated:
    .byte 0
    .reloc truncated, RELOC, tlsvar

.section .tbss,"awT",@nobits
.hidden tlsvar
.type tlsvar,@tls_object
tlsvar:
    .zero 8
