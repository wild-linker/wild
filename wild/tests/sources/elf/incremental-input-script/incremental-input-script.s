//#Arch:x86_64
//#Mode:dynamic
//#CompArgs:-fPIE
//#CompSoArgs:-fPIC
//#LinkArgs:-pie --strip-all --no-gc-sections --no-relax --build-id=none
//#LinkSoArgs:-no-pie
//#LinkArgs:-L$OUT_DIR -rpath $OUT_DIR
//#Copy:libraries.ld:libraries.ld
//#Copy:value-wrapper.ld:value-wrapper.ld
//#PostLinkArgs:$OUT_DIR/libraries.ld
//#Object:answer.S
//#Shared:as(libvalue.so),noadd:shared.s
//#SoSingleLinker:lld
//#DiffEnabled:false
//#Incremental:answer.S:-DVALUE=-43
//#IncrementalExpectExit:43

//#IncrementalBatch:restore
//#Incremental:answer.S

.text
.globl _start
_start:
    call answer
    mov %eax, %edi
    call absolute@PLT
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
