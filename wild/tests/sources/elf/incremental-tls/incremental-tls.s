//#AbstractConfig:common
//#Arch:x86_64
//#IncrementalReserve:0:0
//#Mode:dynamic
//#CompArgs:-fno-PIE
//#CompSoArgs:-fPIC
//#LinkArgs:-no-pie --strip-all --no-gc-sections --no-relax --build-id=none
//#LinkArgs:$DYNAMIC_LINKER
//#Object:answer.S
//#Object:retained.S
//#Shared:shared.c
//#DiffEnabled:false

//#AbstractConfig:base:common
//#Incremental:answer.S:-DVARIANT=1
//#IncrementalExpectExit:43

//#IncrementalBatch:executable-initial-exec
//#Incremental:answer.S:-DVARIANT=2

//#IncrementalBatch:general-dynamic
//#Incremental:answer.S:-DVARIANT=3

//#IncrementalBatch:reset
//#Incremental:answer.S

//#Config:retained-tlsld:base
//#CompArgs:-DRETAIN_TLSLD
//#IncrementalBatch:local-dynamic
//#Incremental:answer.S:-DVARIANT=4

//#Config:relaxed:common
//#LinkArgs:--relax
//#Incremental:answer.S:-DVARIANT=3

//#IncrementalBatch:local-dynamic
//#Incremental:answer.S:-DVARIANT=4

//#IncrementalBatch:shared-initial-exec
//#Incremental:answer.S:-DVARIANT=1
//#IncrementalExpectExit:43

//#IncrementalBatch:relaxed-without-got
//#Incremental:answer.S:-DVARIANT=5
//#IncrementalExpectExit:44

//#IncrementalBatch:reset
//#Incremental:answer.S

//#Config:base-missing-got:base
//#IncrementalBatch:missing-got
//#Incremental:answer.S:-DVARIANT=5
//#IncrementalExpectError:Missing retained allocation .*GOT_TLS_OFFSET.* for `tls_missing`

//#Config:missing-tlsld:base
//#IncrementalBatch:local-dynamic
//#Incremental:answer.S:-DVARIANT=4
//#IncrementalExpectError:requires output changes beyond the replacement section

//#Config:symtab:base
//#LinkArgs:--strip-debug
//#ExpectSym:tls_value type=tls,size=4
//#ExpectSym:tls_missing type=tls,size=4

.section .text,"ax",@progbits
.globl _start
_start:
    call answer
    mov %eax, %edi
    mov $60, %eax
    syscall

.section .tdata,"awT",@progbits
.globl tls_value
.type tls_value,@tls_object
tls_value:
    .long 42
.size tls_value,4
.globl tls_missing
.type tls_missing,@tls_object
tls_missing:
    .long 44
.size tls_missing,4
.section .note.GNU-stack,"",@progbits
