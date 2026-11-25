//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --build-id=none
//#Object:caller.S
//#Object:provider.S
//#DiffEnabled:false

//#AbstractConfig:updates:base
//#Incremental:caller.S:-DCALL=0
//#Incremental:provider.S:-DREMOVE

//#IncrementalBatch:readd
//#Incremental:provider.S:-DVALUE=31 -DDATA=13
//#Incremental:caller.S
//#IncrementalExpectExit:50

//#IncrementalBatch:move-readded
//#Incremental:provider.S:-DPADDING=16 -DNOPS=3 -DVALUE=32 -DDATA=14
//#IncrementalExpectExit:55

//#IncrementalBatch:remove-calls
//#Incremental:caller.S:-DCALL=0

//#IncrementalBatch:remove-again
//#Incremental:provider.S:-DREMOVE

//#IncrementalBatch:restore-again
//#Incremental:provider.S
//#Incremental:caller.S

//#Config:default:updates

//#Config:crel:updates
//#Compiler:clang
//#CompArgs:-Wa,--crel,--allow-experimental-crel
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
//#ReferenceLinkers:lld

//#Config:versioned:updates
//#CompArgs:-DVERSIONED
// LLD does not resolve the explicit version to the default definition in this static link.
//#ReferenceLinkers:bfd

//#Config:partial-version:base
//#CompArgs:-DVERSIONED
//#ReferenceLinkers:bfd
//#Incremental:provider.S:-DDROP_EXTRA_VERSION

//#IncrementalBatch:restore-version
//#Incremental:provider.S

//#Config:unused:base
//#CompArgs:-DCALL=0
//#Incremental:provider.S:-DREMOVE

//#Config:local:base
//#Incremental:caller.S:-DCALL=0
//#Incremental:provider.S:-DLOCAL

//#Config:got:base
//#CompArgs:-DGOT
//#LinkArgs:--no-relax
//#Incremental:caller.S:-DCALL=0
//#Incremental:provider.S:-DREMOVE

//#Config:got-reuse:got
//#IncrementalReserve:0:0
//#IncrementalBatch:readd
//#Incremental:provider.S
//#Incremental:caller.S

//#Config:got-reuse-symtab:got-reuse
//#LinkArgs:--strip-debug

//#Config:referenced:base
//#Incremental:provider.S:-DREMOVE
//#IncrementalExpectError:Cannot remove `(helper|datum)`: referenced by section `.text` in
//#IncrementalExpectError:caller.S.o

//#Config:multiple-references:base
//#Object:second-caller.S
//#Incremental:caller.S:-DCALL=0
//#Incremental:provider.S:-DREMOVE
//#IncrementalExpectError:Cannot remove `helper`: referenced by section `.text` in
//#IncrementalExpectError:second-caller.S.o

//#Config:updated-references:base
//#Object:second-caller.S
//#Incremental:caller.S:-DCALL=0
//#Incremental:second-caller.S:-DCALL=0
//#Incremental:provider.S:-DREMOVE

//#IncrementalBatch:restore-reference
//#Incremental:provider.S
//#Incremental:second-caller.S

//#IncrementalBatch:remove-referenced
//#Incremental:provider.S:-DREMOVE
//#IncrementalExpectError:Cannot remove `helper`: referenced by section `.text` in
//#IncrementalExpectError:second-caller.S.o

//#Config:replacement-reference:base
//#Incremental:provider.S:-DREMOVE
//#Incremental:caller.S
//#IncrementalExpectError:Cannot remove `helper`: referenced by section `.text` in
//#IncrementalExpectError:caller.S.o

//#Config:weak-reference:referenced
//#CompArgs:-DWEAK

//#Config:archive-reference:base
//#CompArgs:-Wa,--defsym,ARCHIVE_REFERENCE=1
//#Archive:retained.s
//#Incremental:provider.S:-DREMOVE
//#Incremental:caller.S:-DCALL=0
//#IncrementalExpectError:Cannot remove `helper`: referenced by section `.text` in
//#IncrementalExpectError:retained.s

//#Config:archive-fallback:referenced
//#Archive:fallback.s

//#Config:transfer:base
//#Incremental:provider.S:-DREMOVE
//#Incremental:caller.S:-DTRANSFER
//#IncrementalExpectError:New global .* conflicts with a retained symbol

//#Config:later-transfer:base
//#Incremental:provider.S:-DREMOVE
//#Incremental:caller.S:-DCALL=0

//#IncrementalBatch:define-in-other-object
//#Incremental:caller.S:-DTRANSFER

//#Config:entry:base
//#Incremental:incremental-remove.s:-Wa,--defsym,REMOVE_ENTRY=1
//#IncrementalExpectError:Cannot remove `_start`: symbol is the entry point

//#Config:stale-definition:base
//#Incremental:provider.S:-DREMOVE
//#Incremental:caller.S:-DCALL=0

//#IncrementalBatch:reference-removed
//#Incremental:caller.S
//#IncrementalExpectError:No retained resolution for `helper`

//#Config:stale-default-version:base
//#CompArgs:-DVERSIONED
//#ReferenceLinkers:bfd
//#Incremental:provider.S:-DREMOVE
//#Incremental:caller.S:-DCALL=0

//#IncrementalBatch:reference-removed
//#Incremental:caller.S:-DDEFAULT_VERSION_ONLY
//#IncrementalExpectError:No retained resolution for `versioned_helper`

//#Config:stale-explicit-version:base
//#CompArgs:-DVERSIONED
//#ReferenceLinkers:bfd
//#Incremental:provider.S:-DREMOVE
//#Incremental:caller.S:-DCALL=0

//#IncrementalBatch:reference-removed
//#Incremental:caller.S
//#IncrementalExpectError:No retained resolution for `versioned_helper@V1`

.section .text,"ax",@progbits
.ifndef REMOVE_ENTRY
.globl _start
.endif
_start:
.ifdef ARCHIVE_REFERENCE
    call archived
.endif
    call caller
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
