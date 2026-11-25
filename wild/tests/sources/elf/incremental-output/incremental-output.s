//#AbstractConfig:base
//#Arch:x86_64
//#IncrementalReserve:0:0
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:answer.S
//#Object:value.S
//#DiffEnabled:false
//#Incremental:value.S:-DVALUE=3
//#IncrementalExpectExit:43

//#IncrementalBatch:answer
//#Incremental:answer.S:-DANSWER=50
//#IncrementalExpectExit:53

//#IncrementalBatch:value
//#Incremental:value.S:-DVALUE=4
//#IncrementalExpectExit:54

//#IncrementalBatch:reset-answer
//#Incremental:answer.S
//#IncrementalExpectExit:44

//#Config:in-place:base

//#Config:hard-linked:base
//#TestHardLinks:true

//#Config:reject-hard-linked:hard-linked
//#IncrementalBatch:reject
//#Incremental:value.S:-DGROW
//#IncrementalExpectError:No compatible free range

.section .text,"ax",@progbits
.globl _start
_start:
    call answer
    add value(%rip), %eax
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
