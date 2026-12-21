//#AbstractConfig:base
//#Arch:x86_64
//#IncrementalReserve:0:0
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:answer.S
//#Object:neighbour.S
//#DiffEnabled:false
//#Incremental:answer.S:-DVARIANT=1
//#IncrementalExpectExit:52

//#IncrementalBatch:shrink
//#Incremental:answer.S:-DVARIANT=2
//#IncrementalExpectExit:62

//#IncrementalBatch:regrow
//#Incremental:answer.S:-DVARIANT=1
//#IncrementalExpectExit:52

//#IncrementalBatch:two-objects
//#Incremental:answer.S:-DVARIANT=1
//#Incremental:neighbour.S:-DNEIGHBOUR=3
//#IncrementalExpectExit:53

//#IncrementalBatch:reset
//#Incremental:answer.S
//#Incremental:neighbour.S

//#Config:single-group:base
//#WildExtraLinkArgs:--threads=1

//#Config:parallel:base
//#WildExtraLinkArgs:--threads=4

//#Config:base-overflow:base
//#IncrementalBatch:overflow
//#Incremental:answer.S:-DVARIANT=1 -DOVERFLOW
//#IncrementalExpectError:No compatible free range

//#Config:base-new-alignment:base
//#IncrementalBatch:new-alignment
//#Incremental:answer.S:-DVARIANT=1 -DNEW_ALIGNMENT
//#IncrementalExpectError:No compatible free range

//#Config:base-new-output-section:base
//#IncrementalBatch:new-output-section
//#Incremental:answer.S:-DVARIANT=1 -DNEW_SECTION
//#IncrementalExpectError:No retained output section

.text
.p2align 4
.globl _start
_start:
    call answer
    add neighbour(%rip), %eax
    lea __start_retained_data(%rip), %rcx
    lea __stop_retained_data(%rip), %rsi
.Lsum:
    cmp %rsi, %rcx
    je .Lexit
    movzbl (%rcx), %edx
    add %edx, %eax
    inc %rcx
    jmp .Lsum
.Lexit:
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
