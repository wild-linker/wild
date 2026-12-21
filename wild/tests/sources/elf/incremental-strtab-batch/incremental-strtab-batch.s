//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-debug --no-gc-sections --build-id=none
//#IncrementalReserve:0:0
//#Object:one.S
//#Object:two.S
//#DiffEnabled:false

//#Incremental:one.S:-DCOUNT=60
//#Incremental:two.S:-DCOUNT=1
//#IncrementalExpectSym:one_local_59 address=59,binding=local
//#IncrementalNoSym:two_local_59

//#IncrementalBatch:restore
//#Incremental:one.S
//#Incremental:two.S
//#IncrementalNoSym:one_local_59
//#IncrementalExpectSym:two_local_59 address=59,binding=local

.globl _start
.text
_start:
    mov $42, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
