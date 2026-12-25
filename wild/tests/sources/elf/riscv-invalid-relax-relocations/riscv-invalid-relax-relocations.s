/*
// Relaxation relocations that would have us delete the same bytes twice, or bytes outside of the
// section, are reported as errors.
//#AbstractConfig:default
//#Arch: riscv64
//#Mode: static
//#LinkArgs: -nostdlib -static --relax
//#ReferenceLinkers:
//#RunEnabled: false
//#DiffEnabled: false
//#ExpectErrorWild:Invalid relaxation relocations in section `.text`

//#Config:duplicate:default
//#CompArgs: -march=rv64gc -Wa,--defsym,DUPLICATE=1

//#Config:align-overlap:default
//#CompArgs: -march=rv64gc -Wa,--defsym,ALIGN_OVERLAP=1

//#Config:past-end:default
//#CompArgs: -march=rv64gc -Wa,--defsym,PAST_END=1
*/

.option norelax
.option norvc

.section .text, "ax", @progbits

.globl _start
_start:
.ifdef PAST_END
    ret
    .4byte 0x00000097 /* auipc ra, 0 with no following jalr */
    .reloc _start + 4, R_RISCV_CALL, _start
    .reloc _start + 4, R_RISCV_RELAX, 0
.else
    .4byte 0x00000097 /* auipc ra, 0 */
    .4byte 0x000080e7 /* jalr ra, 0(ra) */
    .4byte 0x00000013, 0x00000013 /* nop */
    ret
    .reloc _start, R_RISCV_CALL, _start
    .reloc _start, R_RISCV_RELAX, 0
.endif

.ifdef DUPLICATE
    .reloc _start, R_RISCV_CALL, _start
    .reloc _start, R_RISCV_RELAX, 0
.endif

.ifdef ALIGN_OVERLAP
    .reloc _start + 4, R_RISCV_ALIGN, 12
.endif
