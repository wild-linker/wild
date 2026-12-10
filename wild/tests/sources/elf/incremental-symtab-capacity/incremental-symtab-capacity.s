//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-debug --no-gc-sections --build-id=none
//#Object:symbols.S
//#DiffEnabled:false

//#AbstractConfig:updates:base
//#IncrementalReserve:0:4096
//#Incremental:symbols.S:-DCOUNT=32
//#IncrementalExpectSym:extra_31 address=31,binding=local
//#IncrementalExpectSym:extra_global address=32,binding=global
//#IncrementalExpectSym:retained address=99,binding=local
//#IncrementalBatch:empty
//#Incremental:symbols.S:-DCOUNT=0
//#IncrementalNoSym:extra_0
//#IncrementalNoSym:extra_global
//#IncrementalExpectSym:retained address=99,binding=local
//#IncrementalBatch:regrow
//#Incremental:symbols.S:-DCOUNT=64
//#IncrementalExpectSym:extra_63 address=63,binding=local
//#IncrementalExpectSym:extra_global address=64,binding=global
//#IncrementalExpectSym:retained address=99,binding=local

//#Config:reserved:updates

//#Config:symtab-full:base
//#IncrementalReserve:0:256
//#Incremental:symbols.S:-DCOUNT=24
//#IncrementalExpectError:Incremental .symtab capacity exhausted

//#Config:strtab-full:base
//#IncrementalReserve:0:0
//#Incremental:symbols.S:-DLONG_NAME
//#IncrementalExpectError:Incremental .strtab capacity exhausted

//#Config:transient-growth:base
//#CompArgs:-DGLOBALS=24
//#IncrementalReserve:0:0
//#Incremental:symbols.S:-DCOUNT=24 -UGLOBALS -DGLOBALS=0
//#IncrementalExpectSym:extra_23 address=23,binding=local
//#IncrementalNoSym:global_extra_0
//#IncrementalExpectSym:retained address=99,binding=local
//#IncrementalBatch:restore
//#Incremental:symbols.S
//#IncrementalExpectSym:global_extra_23 address=23,binding=global
//#IncrementalNoSym:extra_23

.file "entry.c"
.local retained
.set retained,99
.text
.globl _start
_start:
    mov $42, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
