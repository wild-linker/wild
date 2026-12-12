// Relocations that Wild might relax, placed so close to the start of their section that the
// instruction they would belong to doesn't fit before them. Wild should leave them as they are,
// rather than look for the instruction before the start of the section.

//#Arch:x86_64
//#LinkArgs:-no-pie
// GNU ld and LLD reject the TLSLD relocation, since a real one always follows a 3-byte lea.
//#ReferenceLinkers:

.text
.globl _start
_start:
  # Keep the sections below.
  lea gotpcrelx_probe(%rip), %rax
  lea tlsld_probe(%rip), %rax
  mov $42, %edi
  mov $60, %eax
  syscall

// One byte before a GOTPCRELX, but Wild looks at two.
.section .text.gotpcrelx,"ax",@progbits
gotpcrelx_probe:
  .byte 0x8b
  .reloc ., R_X86_64_GOTPCRELX, value - 4
  .long 0

// Two bytes before a TLSLD, but Wild looks at three.
.section .text.tlsld,"ax",@progbits
tlsld_probe:
  .byte 0x48, 0x8d
  .reloc ., R_X86_64_TLSLD, tls_value
  .long 0

.data
value:
  .long 1

.section .tbss,"awT",@nobits
tls_value:
  .zero 4

.section .note.GNU-stack,"",@progbits
