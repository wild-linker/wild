//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:provider.S
//#DiffEnabled:false
//#IncrementalReserve:0:1024
//#Incremental:provider.S:-DGROW=128 -DLETTER=120 -DVALUE=36

//#IncrementalBatch:reset
//#Incremental:provider.S

//#IncrementalBatch:regrow
//#Incremental:provider.S:-DGROW=256 -DLETTER=121 -DVALUE=37

//#Config:default:base

//#Config:symbols:base
//#LinkArgs:-static --strip-debug --no-gc-sections --no-relax --build-id=none

//#Config:parallel:base
//#WildExtraLinkArgs:--threads=4

.text
.globl _start
_start:
    cmpb $98, .Lretained+1(%rip)
    jne .Lbad
    cmpl $35, .Lconstant(%rip)
    jne .Lbad
    cmpb $99, named_string+2(%rip)
    jne .Lbad
    call answer
    cmp %edx, named_constant(%rip)
    jne .Lbad
    mov %eax, %edi
    jmp .Lexit
.Lbad:
    mov $99, %edi
.Lexit:
    mov $60, %eax
    syscall

.section .rodata.str1.1,"aMS",@progbits,1
.Lretained:
    .asciz "abc"

.section .rodata.cst4,"aM",@progbits,4
.Lconstant:
    .long 35

.section .note.GNU-stack,"",@progbits
