//#Config:default
// musl resolves versioned references to the default version.
//#RequiresGlibc:true
//#Arch:x86_64
//#IncrementalReserve:0:0
//#Mode:dynamic
//#CompArgs:-fno-PIE
//#CompSoArgs:-fPIC
//#LinkArgs:-no-pie --strip-all --no-gc-sections --no-relax --build-id=none
//#LinkSoArgs:--version-script=./versions.map
//#Object:answer.S
//#Shared:shared.s
//#DiffEnabled:false
//#Incremental:answer.S:-DVARIANT=2
//#IncrementalExpectExit:43

//#IncrementalBatch:default-version
//#Incremental:answer.S:-DVARIANT=0
//#IncrementalExpectExit:43

//#IncrementalBatch:reset
//#Incremental:answer.S

//#Config:default-unretained-version:default
//#IncrementalBatch:unretained-version
//#Incremental:answer.S:-DVARIANT=3
//#IncrementalExpectError:No retained resolution for `choice@V3`

//#Config:symtab:default
// BFD retains the version suffix in .symtab; LLD emits the unversioned name.
//#ReferenceLinkers:bfd
//#LinkArgs:--strip-debug
//#ExpectSym:answer@@LOCAL_VERSION binding=global,size=32

.section .text,"ax",@progbits
.globl _start
_start:
    call answer
    mov %eax, %edi
    mov $60, %eax
    syscall

.symver choice_v2,choice@V2
retained:
    call choice_v2@PLT
    ret
.section .note.GNU-stack,"",@progbits
