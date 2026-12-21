//#AbstractConfig:base
//#Arch:ppc64le
//#Compiler:clang
//#LinkArgs:-no-pie -z now
//#RunEnabled:false

//#Config:object:base
//#Mode:static
//#Object:provider.s
//#ExpectSym:_savegpr0_14 section=.provided
//#ExpectSym:_savegpr0_15 section=.text

//#Config:shared:base
//#Mode:dynamic
# Wild would hide _savegpr0_14 in the input DSO.
//#SoSingleLinker:ld
//#NoDynSym:_savegpr0_14
//#Shared:provider.s
//#ExpectSym:_savegpr0_14 section=.text

.abiversion 2
.text
.globl _start
.type _start, @function
_start:
  mflr 0
  bl _savegpr0_14
  stdu 1, -208(1)
  blr
.size _start, .-_start

.section .note.GNU-stack,"",@progbits
