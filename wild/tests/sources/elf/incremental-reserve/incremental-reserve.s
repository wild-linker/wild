//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:provider.S
//#Object:guard.s
//#DiffEnabled:false

//#AbstractConfig:updates:base
//#Incremental:provider.S:-DSIZE=128

//#IncrementalBatch:shrink
//#Incremental:provider.S

//#IncrementalBatch:regrow
//#Incremental:provider.S:-DSIZE=256

//#Config:default:updates

//#Config:parallel:updates
//#WildExtraLinkArgs:--threads=4

//#Config:crel:updates
//#Compiler:clang
//#CompArgs:-Wa,--crel,--allow-experimental-crel
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
//#ReferenceLinkers:lld

//#Config:exhausted:updates
//#IncrementalBatch:overflow
//#Incremental:provider.S:-DSIZE=272
//#IncrementalExpectError:No compatible free range

//#Config:disabled:base
//#IncrementalReserve:0:0
//#Incremental:provider.S:-DSIZE=128
//#IncrementalExpectError:No compatible free range

// One percent of 48 bytes rounds up to one byte, then to the part's 16-byte alignment.
//#Config:percent:base
//#IncrementalReserve:1:0
//#Incremental:provider.S:-DSIZE=48
//#Incremental:guard.s

//#IncrementalBatch:overflow
//#Incremental:provider.S:-DSIZE=64
//#Incremental:guard.s
//#IncrementalExpectError:No compatible free range

//#Config:minimum:base
//#IncrementalReserve:0:17
//#Incremental:provider.S:-DSIZE=64
//#Incremental:guard.s

//#IncrementalBatch:overflow
//#Incremental:provider.S:-DSIZE=80
//#Incremental:guard.s
//#IncrementalExpectError:No compatible free range

//#Config:large:base
//#IncrementalReserve:0:8192
//#Incremental:provider.S:-DSIZE=4096

//#Config:new-alignment:base
//#Incremental:provider.S:-DALIGN=6
//#IncrementalExpectError:No compatible free range

.section .text.start,"ax",@progbits
.p2align 4
.globl _start
_start:
    cmpb $7, guard_data(%rip)
    jne .Lbad
    cmpb $9, guard_constant(%rip)
    jne .Lbad
    cmpl $0, guard_bss(%rip)
    jne .Lbad
    call guard
    test %eax, %eax
    jne .Lbad
    call answer
    jmp .Lexit
.Lbad:
    mov $99, %eax
.Lexit:
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
