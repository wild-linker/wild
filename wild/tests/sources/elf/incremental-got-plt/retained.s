.section .text,"ax",@progbits
    mov local_data@GOTPCREL(%rip), %rax
    mov missing_got(%rip), %eax
    mov shared_data@GOTPCREL(%rip), %rax
    call shared_func@PLT
    mov shared_func@GOTPCREL(%rip), %rax
    mov canonical_func@GOTPCREL(%rip), %rax
    mov high_address@GOTPCREL(%rip), %rax

.globl high_address
.set high_address,0x100000000

.section .rodata,"a",@progbits
    .quad canonical_func
    .quad canonical_without_got

.section .data,"aw",@progbits
.globl local_data
.type local_data,@object
local_data:
    .long 42
.size local_data,4
.globl missing_got
.type missing_got,@object
missing_got:
    .long 42
.size missing_got,4
.section .note.GNU-stack,"",@progbits
