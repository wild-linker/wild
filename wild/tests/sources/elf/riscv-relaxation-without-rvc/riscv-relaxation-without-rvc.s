/*
//#AbstractConfig:default
LLD does not perform the HI20 relaxation checked for the compressed object.
//#ReferenceLinkers:bfd
//#LinkArgs: -nostdlib -static --relax
//#Object:compressed.s
//#ExpectSym:_start size=20
//#ExpectSym:load_value size=12
//#ExpectSym:load_value_compressed size=8

//#Config:riscv64:default
//#Arch: riscv64
//#CompArgs: -march=rv64g

//#Config:riscv32:default
//#Arch: riscv32
//#CompArgs: -march=rv32g

//#AbstractConfig:undefined-weak
//#ReferenceLinkers:
//#LinkArgs: -nostdlib -static --relax
//#RunEnabled:false
//#ExpectInstructions:.text 0 nop

//#Config:undefined-weak-riscv64:undefined-weak
//#Arch: riscv64
//#CompArgs: -march=rv64g -Wa,--defsym,UNDEFINED_WEAK=1

//#Config:undefined-weak-riscv32:undefined-weak
//#Arch: riscv32
//#CompArgs: -march=rv32g -Wa,--defsym,UNDEFINED_WEAK=1
*/

.section .text, "ax", @progbits
.globl _start
.type _start, @function
_start:
.ifdef UNDEFINED_WEAK
    .weak undefined
    call undefined
.else
    call load_value
    mv s0, a0
    call load_value_compressed
.endif
    li a7, 93
    ecall
.size _start, .-_start

.type load_value, @function
load_value:
    lui a0, %hi(value)
    lw a0, %lo(value)(a0)
    ret
.size load_value, .-load_value

.section .data, "aw", @progbits
.globl value
value:
    .word 42
