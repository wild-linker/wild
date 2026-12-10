//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-debug --no-gc-sections --build-id=none
//#Object:provider.S
//#Object:retained.S
//#DiffEnabled:false
//#IncrementalReserve:10:512
//#ExpectSym:_start binding=global,section=".text"
//#ExpectSym:unreferenced_local binding=local,type=object,size=4,section=".data"
//#ExpectSym:absolute_local binding=local,is_abs=true
//#ExpectSym:answer binding=global,type=func,section=".text"
//#ExpectSym:hidden_global type=object,size=4
//#Incremental:provider.S:-DVARIANT=1
//#IncrementalExpectSym:answer size=48
//#IncrementalExpectSym:unreferenced_local section=".data",offset-in-section=8
//#IncrementalExpectSym:absolute_local address=321
//#IncrementalExpectSym:added_global binding=global,size=4,section=".data"
//#IncrementalExpectSym:new_local_with_a_longer_name binding=local,size=8,section=".data"
//#IncrementalNoSym:old_local
//#IncrementalNoSym:removed_global

//#IncrementalBatch:shrink
//#Incremental:provider.S
//#IncrementalExpectSym:answer size=16
//#IncrementalExpectSym:unreferenced_local section=".data",offset-in-section=0
//#IncrementalExpectSym:absolute_local address=123
//#IncrementalExpectSym:old_local binding=local,size=4,section=".data"
//#IncrementalExpectSym:removed_global binding=global,size=4,section=".data"
//#IncrementalNoSym:added_global
//#IncrementalNoSym:new_local_with_a_longer_name

//#IncrementalBatch:regrow
//#Incremental:provider.S:-DVARIANT=1
//#IncrementalExpectSym:answer size=48
//#IncrementalExpectSym:unreferenced_local section=".data",offset-in-section=8
//#IncrementalExpectSym:absolute_local address=321
//#IncrementalExpectSym:added_global binding=global,size=4
//#IncrementalNoSym:removed_global

//#IncrementalBatch:both
//#Incremental:provider.S
//#Incremental:retained.S:-DVARIANT=1
//#IncrementalExpectSym:retained_local address=101
//#IncrementalExpectSym:retained_global address=102
//#IncrementalNoSym:retained_extra
//#IncrementalExpectSym:old_local size=4

//#IncrementalBatch:both-back
//#Incremental:provider.S:-DVARIANT=1
//#Incremental:retained.S
//#IncrementalExpectSym:retained_local address=1
//#IncrementalExpectSym:retained_global address=2
//#IncrementalExpectSym:retained_extra address=3

//#Config:omit-file-symbols:base
// File-symbol omission is specific to Wild's incremental mode.
//#ReferenceLinkers:
//#NoSym:provider.c
//#NoSym:retained.c
//#ExpectSym:retained_local source-file=""
//#IncrementalBatch:check-files
//#Incremental:provider.S
//#IncrementalExpectSym:unreferenced_local source-file=""
//#IncrementalExpectSym:retained_local source-file=""
//#IncrementalNoSym:provider.c
//#IncrementalNoSym:retained.c

//#Config:single-group:base
//#WildExtraLinkArgs:--threads=1

//#Config:parallel:base
//#WildExtraLinkArgs:--threads=4

//#Config:hidden-binding:base
// LLD localizes merged hidden visibility like Wild; BFD preserves global binding.
//#ReferenceLinkers:lld
//#ExpectSym:hidden_global binding=local

.text
.hidden hidden_global
.globl _start
_start:
    lea hidden_global(%rip), %r10
    call answer
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
