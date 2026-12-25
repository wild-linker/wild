/*
//#Arch:riscv64
//#CompArgs:-march=rv64gc
//#LinkArgs:-nostdlib -static --relax
//#Object:riscv-zero-page-overflow-1.s
//#ExpectError:R_RISCV_HI20
*/

.text
.globl _start
_start:
    /* The low 32 bits of array are zero, but its address doesn't fit in a signed 12-bit
       immediate. Relaxing the load to -8(zero) would access 0xfffffffffffffff8. */
    lui a0, %hi(array)
    ld a1, %lo(array-8)(a0)
    ret
