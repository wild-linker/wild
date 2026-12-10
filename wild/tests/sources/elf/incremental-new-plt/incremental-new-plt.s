//#AbstractConfig:base
//#Arch:x86_64
//#Mode:dynamic
//#CompArgs:-fno-PIE
//#CompSoArgs:-fPIC
//#LinkArgs:-no-pie --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:provider.S
//#Object:retained.S
//#Shared:shared.c
//#DiffEnabled:false

//#Config:updates:base
//#Incremental:provider.S:-DGOT
//#IncrementalBatch:plt
//#Incremental:provider.S:-DUSE_PLT
//#IncrementalBatch:got-call
//#Incremental:provider.S:-DGOT_CALL
//#IncrementalBatch:reset
//#Incremental:provider.S
//#IncrementalBatch:reuse
//#Incremental:provider.S:-DUSE_PLT

//#Config:symtab:updates
//#LinkArgs:--strip-debug

//#Config:pie:updates
//#CompArgs:-fPIE
//#LinkArgs:-pie

//#Config:exhausted-got:base
//#IncrementalReserve:0:0
//#Incremental:provider.S:-DGOT
//#IncrementalExpectError:GOT capacity exhausted

//#Config:exhausted-plt:base
//#CompArgs:-fno-PIE -DWITH_GOT
//#IncrementalReserve:0:0
//#Incremental:provider.S:-DUSE_PLT
//#IncrementalExpectError:PLT capacity exhausted

//#Config:synthetic-symbols:base
//#LinkArgs:--strip-debug
//#WildExtraLinkArgs:--got-plt-syms
//#Incremental:provider.S:-DGOT
//#IncrementalExpectError:Missing retained allocation

.text
.globl _start
_start:
    call answer
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
