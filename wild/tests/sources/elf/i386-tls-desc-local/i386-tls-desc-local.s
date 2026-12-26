//#Arch:i386
//#Compiler:clang
//#Mode:dynamic
//#LinkArgs:-no-pie
//#Shared:shared.s
//#DiffIgnore:.dynamic.DT_NEEDED

.text
.globl _start
_start:
    call *get_value@GOT
    movl %eax, %ebx
    movl $1, %eax
    int $0x80
