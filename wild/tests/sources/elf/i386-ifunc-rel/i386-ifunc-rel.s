//#Arch:i386
//#Compiler:clang
//#Mode:dynamic
//#LinkArgs:-pie
//#DiffIgnore:.dynamic.DT_NEEDED
//#DiffIgnore:rel.referent-mismatch
//#DiffIgnore:rel.extra-got-plt-got

.text
.globl _start
_start:
    call .Lpic
.Lpic:
    popl %ebx
    addl $_GLOBAL_OFFSET_TABLE_ + (. - .Lpic), %ebx

    call *ifunc_1@GOT(%ebx)
    cmpl $20, %eax
    jne fail
    call *ifunc_ptr@GOTOFF(%ebx)
    cmpl $22, %eax
    jne fail
    movl $42, %ebx
    jmp exit
fail:
    movl $1, %ebx
exit:
    movl $1, %eax
    int $0x80

.globl ifunc_1
.type ifunc_1,@gnu_indirect_function
ifunc_1:
    call .Lpic1
.Lpic1:
    popl %eax
    addl $(target_20 - .Lpic1), %eax
    ret

.globl ifunc_1_data
.type ifunc_1_data,@gnu_indirect_function
ifunc_1_data:
    call .Lpic2
.Lpic2:
    popl %eax
    addl $(target_22 - .Lpic2), %eax
    ret

target_20:
    movl $20, %eax
    ret

target_22:
    movl $22, %eax
    ret

.data
.globl ifunc_ptr
ifunc_ptr:
    .long ifunc_1_data
