//#AbstractConfig:base
//#Arch:x86_64
//#LinkArgs:-static
//#WildExtraLinkArgs:--no-warn-rwx-segments

//#Config:none:base

//#Config:all:base
//#ReferenceLinkers:lld
//#LinkArgs:--icf=all

.section .wtext,"awx",@progbits,unique,1
f:
    mov $42, %eax
    ret

.section .wtext,"awx",@progbits,unique,2
g:
    mov $42, %eax
    ret

.text
.globl _start
_start:
    // Patching the immediate in f must leave g unchanged.
    movb $11, f+1(%rip)
    call g
    mov %eax, %edi
    mov $60, %eax
    syscall

.section .note.GNU-stack,"",@progbits
