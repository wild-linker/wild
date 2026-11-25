//#AbstractConfig:base
//#Arch:x86_64
//#Mode:dynamic
//#CompArgs:-fno-PIE
//#CompSoArgs:-fPIC
//#LinkArgs:-no-pie --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:provider.S
//#Shared:shared.c
//#DiffEnabled:false

//#Config:updates:base
//#Incremental:provider.S
//#IncrementalBatch:move
//#Incremental:provider.S:-DMOVE -DADDEND=4
//#IncrementalExpectExit:43
//#IncrementalBatch:remove
//#Incremental:provider.S:-DDIRECT
//#IncrementalBatch:readd
//#Incremental:provider.S:-DADDEND=8
//#IncrementalExpectExit:44
//#IncrementalBatch:grow
//#Incremental:provider.S:-DEXTRA

//#Config:symtab:updates
//#LinkArgs:--strip-debug

//#Config:exhausted:base
//#IncrementalReserve:0:0
//#Incremental:provider.S:-DEXTRA
//#IncrementalExpectError:runtime relocation capacity exhausted

.text
.globl _start
_start:
    call answer
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
