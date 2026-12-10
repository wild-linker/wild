//#Config:default
//#Arch:x86_64
//#IncrementalReserve:0:0
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:answer.S
//#Object:value.S
//#DiffEnabled:false
//#IncrementalBatch:other-object
//#Incremental:value.S:-DVALUE=43
//#IncrementalExpectExit:43

//#Config:default-rejected-update:default
//#IncrementalBatch:rejected-update
//#Incremental:answer.S:-DDIRECT
//#IncrementalExpectError:Object .* cannot be replaced
//#IncrementalExpectError:Local symbol `local_pointer` has retained GOT/PLT entries

//#Config:global-got:default
//#CompArgs:-DGLOBAL_GOT
//#IncrementalBatch:replace-original
//#Incremental:answer.S:-DDIRECT
//#IncrementalExpectExit:43

//#Config:weak-reference:default
//#CompArgs:-DWEAK_REFERENCE
//#IncrementalBatch:remove-weak-reference
//#Incremental:answer.S:-DDIRECT
//#IncrementalExpectExit:43

.section .text,"ax",@progbits
.globl _start
_start:
    call answer
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
