//#AbstractConfig:default
//#Arch:x86_64
//#Compiler:gcc
//#LinkArgs:--no-relax -z noexecstack
//#ReferenceLinkers:bfd,lld

//#Config:fixed:default
//#LinkArgs:-no-pie

//#Config:pie:default
//#Mode:dynamic
//#LinkArgs:-pie

// GOTPC32 and GOTPC64 need no copy relocation even when value is preemptible.
//#Config:shared:default
//#LinkArgs:-shared
//#RunEnabled:false

.text
.globl _start
_start:
    // Force a GOT entry and get the GOT base through a named relocation.
    mov value@GOTPCREL(%rip), %r8
    lea _GLOBAL_OFFSET_TABLE_(%rip), %rdi

    // GOT + A - P is independent of the relocation's symbol.
    .irp sym, 0, _GLOBAL_OFFSET_TABLE_, value
    lea 1f(%rip), %rax
1:
    movabs $0, %rcx
    .reloc 1b+2, R_X86_64_GOTPC64, \sym+2
    add %rcx, %rax
    cmp %rdi, %rax
    jne failed

    lea 0(%rip), %rax
    .reloc .-4, R_X86_64_GOTPC32, \sym-4
    cmp %rdi, %rax
    jne failed
    .endr

    mov $42, %edi
    jmp exit
failed:
    mov $43, %edi
exit:
    mov $60, %eax
    syscall

.data
.globl value
value: .quad 0
.section .note.GNU-stack,"",@progbits
