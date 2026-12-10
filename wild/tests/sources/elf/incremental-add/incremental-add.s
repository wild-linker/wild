//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --build-id=none
//#Object:caller.S
//#Object:provider.S
//#Archive:archive.s
//#DiffEnabled:false

//#AbstractConfig:updates:base
//#Incremental:caller.S:-DADDED
//#Incremental:provider.S:-DADDED
//#IncrementalExpectExit:48

//#IncrementalBatch:move-new-definitions
//#Incremental:provider.S:-DADDED -DPADDING=16 -DNOPS=3 -DVALUE=31 -DDATA=13
//#IncrementalExpectExit:53

//#IncrementalBatch:replace-caller
//#Incremental:caller.S:-DADDED -DEXTRA=2
//#IncrementalExpectExit:55

//#IncrementalBatch:move-again
//#Incremental:provider.S:-DADDED -DPADDING=8 -DNOPS=1 -DVALUE=33 -DDATA=14
//#IncrementalExpectExit:56

//#Config:default:updates

//#Config:versioned:updates
//#CompArgs:-DVERSIONED
// LLD does not resolve the explicit version to the default definition in this static link.
//#ReferenceLinkers:bfd

//#Config:weak:updates
//#CompArgs:-DWEAK

//#Config:additional-version:updates
//#CompArgs:-DVERSIONED
//#Object:version-provider.s
//#Object:version-reference.s
// LLD does not resolve the explicit version to the default definition in this static link.
//#ReferenceLinkers:bfd

//#Config:crel:updates
//#Compiler:clang
//#CompArgs:-Wa,--crel,--allow-experimental-crel
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
//#ReferenceLinkers:lld

//#Config:removed:updates
//#IncrementalBatch:remove-added-definition
//#Incremental:provider.S
//#IncrementalExpectError:Cannot remove .*: referenced by section

//#Config:remove-readd:updates
//#IncrementalBatch:remove-definitions-and-callers
//#Incremental:provider.S
//#Incremental:caller.S

//#IncrementalBatch:readd-definitions
//#Incremental:provider.S:-DADDED
//#Incremental:caller.S:-DADDED
//#IncrementalExpectExit:48

//#Config:versioned-remove-readd:remove-readd
//#CompArgs:-DVERSIONED
// LLD does not resolve the explicit version to the default definition in this static link.
//#ReferenceLinkers:bfd

//#Config:attributes:updates
//#IncrementalBatch:change-added-binding
//#Incremental:provider.S:-DADDED -DWEAK
//#IncrementalExpectError:Global symbol `helper` changed attributes

//#Config:retained-conflict:base
//#Incremental:provider.S:-DADDED -Dhelper=caller
//#IncrementalExpectError:New global `caller` conflicts with a retained symbol

//#Config:archive-conflict:base
//#Incremental:provider.S:-DADDED -Dhelper=archived
//#IncrementalExpectError:New global `archived` conflicts with a retained symbol

//#Config:batch-conflict:base
//#Incremental:caller.S:-DDUPLICATE
//#Incremental:provider.S:-DADDED
//#IncrementalExpectError:New global `helper` conflicts with a retained symbol

//#Config:default-version-conflict:base
//#Incremental:provider.S:-DADDED -DVERSIONED -DALIAS=caller
//#IncrementalExpectError:New global `caller@@V1` conflicts with a retained symbol

//#Config:weak-reference-conflict:base
//#Object:weak.s
//#Incremental:provider.S:-DADDED -Dhelper=weak_missing
//#IncrementalExpectError:New global `weak_missing` conflicts with a retained undefined reference

//#Config:weak-reference-other-version:base
//#Object:weak.s
//#Incremental:provider.S:-DADDED -DNONDEFAULT_VERSION -DALIAS=weak_missing

//#Config:weak-reference-default-version:base
//#Object:weak.s
//#Incremental:provider.S:-DADDED -DVERSIONED -DALIAS=weak_missing
//#IncrementalExpectError:New global `weak_missing@@V1` conflicts with a retained undefined reference

//#Config:weak-reference-removed:base
//#Object:weak.s
//#Incremental:weak.s:-DOMIT_REFERENCE
//#Incremental:provider.S:-DADDED -Dhelper=weak_missing

//#Config:weak-reference-still-retained:base
//#Object:weak.s
//#Object:weak-again.s
//#Incremental:weak.s:-DOMIT_REFERENCE
//#Incremental:provider.S:-DADDED -Dhelper=weak_missing
//#IncrementalExpectError:New global `weak_missing` conflicts with a retained undefined reference

//#Config:new-got:base
//#LinkArgs:--no-relax
//#Incremental:caller.S:-DADDED -DUSE_GOT
//#Incremental:provider.S:-DADDED
//#IncrementalExpectError:GOT capacity exhausted for `added_data`

.section .text,"ax",@progbits
.globl _start
_start:
    call caller
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
