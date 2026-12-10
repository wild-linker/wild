//#Arch:x86_64
//#IncrementalReserve:0:0
//#Mode:dynamic
//#CompSoArgs:-fPIC -fcf-protection=none
//#CompArgs:-fno-PIE -fcf-protection=none
//#LinkArgs:-no-pie --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:unchanged.c
//#Object:answer.S
//#Shared:shared.c
//#DiffEnabled:false
//#ExpectSection:.tdata flags=WAT
//#ExpectSection:.tbss flags=WAT
//#ExpectSection:.dynamic
//#Incremental:answer.S:-DVALUE=43
//#IncrementalExpectExit:45

//#IncrementalBatch:dynamic-reference
//#Incremental:answer.S:-DREFERENCE_DYNAMIC
//#IncrementalExpectExit:3

//#IncrementalBatch:tls-reference
//#Incremental:answer.S:-DREFERENCE_TLS
//#IncrementalExpectExit:3

//#IncrementalBatch:reset
//#Incremental:answer.S

.section .text,"ax",@progbits
.globl _start
_start:
    call answer
    mov %eax, %ebx
    call unchanged
    add %ebx, %eax
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
