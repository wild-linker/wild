.text
.globl bridge
.type bridge,@function
bridge:
    .cfi_startproc
    .cfi_personality 0x00, __gxx_personality_v0
    sub $8, %rsp
    .cfi_adjust_cfa_offset 8
    call thrower
    add $8, %rsp
    .cfi_adjust_cfa_offset -8
    ret
    .cfi_endproc
.size bridge,.-bridge
.section .note.GNU-stack,"",@progbits
