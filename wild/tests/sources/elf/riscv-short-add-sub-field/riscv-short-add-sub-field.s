/*
// An ADD or SUB relocation whose field extends past the end of its section is an error, rather than
// a panic when reading the existing value.
//#AbstractConfig:default
//#Arch: riscv64
//#Mode: static
//#LinkArgs: -nostdlib -static --no-gc-sections
//#ReferenceLinkers:
//#RunEnabled: false
//#DiffEnabled: false
//#ExpectErrorWild:Relocation outside of bounds of section

//#Config:add16:default
//#CompArgs: -march=rv64gc -Wa,--defsym,ADD16=1

//#Config:sub64:default
//#CompArgs: -march=rv64gc -Wa,--defsym,SUB64=1
*/

.section .text, "ax", @progbits
.globl _start
_start:
    ret

.section .data, "aw", @progbits
field:
.ifdef ADD16
    .space 1, 0 /* One byte short of a 16-bit field. */
    .reloc field, R_RISCV_ADD16, _start
.endif
.ifdef SUB64
    .space 7, 0 /* One byte short of a 64-bit field. */
    .reloc field, R_RISCV_SUB64, _start
.endif
