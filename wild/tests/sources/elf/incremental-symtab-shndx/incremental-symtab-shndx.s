//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-debug --no-gc-sections --build-id=none
//#Object:sections.s
//#Object:provider.S
//#DiffEnabled:false
//#ExpectSym:value section="last",binding=global
//#ExpectSym:local_value section="last",binding=local
//#Incremental:provider.S:-DEXTRA
//#IncrementalExpectSym:extra_local section="last",binding=local
//#IncrementalExpectSym:value section="last",binding=global
//#IncrementalBatch:restore
//#Incremental:provider.S
//#IncrementalNoSym:extra_local
//#IncrementalExpectSym:local_value section="last",binding=local

.file "entry.c"
.text
.globl _start
_start:
    mov value(%rip), %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
