//#Arch:x86_64
//#LinkArgs:-static --no-relax
//#WildExtraLinkArgs:--got-plt-syms
//#ExpectSectionBytes:.symtab=0x000000000000000000000000000000000000000000000000 0..24
//#ExpectSectionBytes:.strtab=0x00 0..1

.text
.globl _start
_start:
    mov __ehdr_start@GOTPCREL(%rip), %rax
    mov $42, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
