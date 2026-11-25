//#AbstractConfig:base
//#Arch:x86_64
//#IncrementalReserve:0:0
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:b.S
//#Object:guard.s
//#Object:a.S
//#DiffEnabled:false

//#AbstractConfig:exchange:base
// B is allocated first and must use space released by A in the same batch.
//#Incremental:b.S:-DSIZE=24
//#Incremental:a.S:-DSIZE=8

//#IncrementalBatch:shrink-b
//#Incremental:b.S

//#IncrementalBatch:grow-a
//#Incremental:a.S:-DSIZE=24

//#IncrementalBatch:split-a
//#Incremental:a.S:-DSIZE=24 -DEXTRA=8 -DEXTRA_VALUE=3
//#IncrementalExpectExit:45

//#IncrementalBatch:replace-scattered-a
//#Incremental:a.S:-DSIZE=24 -DEXTRA=8 -DEXTRA_VALUE=5
//#IncrementalExpectExit:47

//#IncrementalBatch:coalesce
//#Incremental:b.S:-DSIZE=32
//#Incremental:a.S:-DSIZE=8

//#Config:single-group:exchange
//#WildExtraLinkArgs:--threads=1

//#Config:parallel:exchange
//#WildExtraLinkArgs:--threads=4

//#Config:crel:exchange
//#Compiler:clang
//#CompArgs:-Wa,--crel,--allow-experimental-crel
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
//#ReferenceLinkers:lld

//#Config:persistent:base
//#Incremental:a.S:-DSIZE=8 -DBSS_SIZE=8

//#IncrementalBatch:reuse-later
//#Incremental:b.S:-DSIZE=24 -DBSS_SIZE=16

//#IncrementalBatch:release-b
//#Incremental:b.S

//#IncrementalBatch:regrow-a
//#Incremental:a.S:-DSIZE=16

//#Config:fragmentation:base
//#Incremental:a.S:-DSIZE=8

//#IncrementalBatch:grow-b
//#Incremental:b.S:-DSIZE=24

// There are 32 free bytes after releasing B, separated by live A and guard.
//#IncrementalBatch:fragmented
//#Incremental:b.S:-DSIZE=32
//#IncrementalExpectError:No compatible free range.*pool.*32 bytes required

//#Config:consumed-capacity:exchange
//#IncrementalReserve:10:256
//#IncrementalBatch:regrow-a
//#Incremental:a.S
//#IncrementalExpectError:No compatible free range

.section .text,"ax",@progbits
.globl _start
_start:
    cmpb $10, a(%rip)
    jne .Lbad
    cmpb $20, b(%rip)
    jne .Lbad
    call b_check
    lea __start_pool(%rip), %rcx
    lea __stop_pool(%rip), %rsi
.Lsum:
    cmp %rsi, %rcx
    je .Lexit
    movzbl (%rcx), %edx
    add %edx, %eax
    inc %rcx
    jmp .Lsum
.Lbad:
    mov $99, %eax
.Lexit:
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
