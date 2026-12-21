/*
When the address of a symbol fits in a 12-bit immediate, the `lui` that loads its high part is
deleted. Every instruction that adds the low part then has to use the zero register instead,
wherever it is and whatever it does, and nothing else may change.

//#AbstractConfig:default
//#LinkArgs: -nostdlib -static --relax
//#Object:riscv-zero-page-relaxation-1.s
//#ExpectSym:memory size=10
//#ExpectInstructions:.text 0 lw a0, 20(zero); sw a1, 20(zero)

//#Config:riscv64:default
//#Arch: riscv64
//#CompArgs: -march=rv64gc

//#Config:riscv32:default
//#Arch: riscv32
//#CompArgs: -march=rv32gc
*/

.section .text, "ax", @progbits

/* Not run, since nothing is mapped at such a low address. */
.type memory, @function
memory:
    lui a5, %hi(small_sym)
    lw a0, %lo(small_sym)(a5)
    lui a5, %hi(small_sym)
    sw a1, %lo(small_sym)(a5)
    ret
.size memory, .-memory

.globl _start
.type _start, @function
_start:
    /* Each deleted `lui` would have overwritten a register that holds something else. */
    li a1, 0x123
    lui a1, %hi(small_sym)
    li a0, 22
    addi a1, a1, %lo(small_sym)
    add a0, a0, a1

    li a5, 0x123
    lui a5, %hi(small_sym)
    slti a2, a5, %lo(small_sym)
    li t0, 1
    bne a2, t0, .Lfail

    /* The call shrinks, but `far` isn't in the zero page, so the `addi` keeps its base. */
    lui s0, %hi(far)
    call callee
    addi s0, s0, %lo(far)
    lla t0, far
    bne s0, t0, .Lfail

    li a7, 93
    ecall
.Lfail:
    li a0, 1
    li a7, 93
    ecall
.size _start, .-_start

.type callee, @function
callee:
    ret
.size callee, .-callee

.data
far:
    .word 0
