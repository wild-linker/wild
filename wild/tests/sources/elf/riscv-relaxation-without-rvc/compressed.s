.option rvc
.section .text, "ax", @progbits
.globl load_value_compressed
.type load_value_compressed, @function
load_value_compressed:
    lui a0, %hi(value)
    lw a0, %lo(value)(a0)
    ret
.size load_value_compressed, .-load_value_compressed
