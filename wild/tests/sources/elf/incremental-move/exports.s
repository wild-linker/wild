.text
.globl exported_call
.type exported_call,@function
exported_call:
    jmp answer@PLT
.size exported_call,.-exported_call
.section .note.GNU-stack,"",@progbits
