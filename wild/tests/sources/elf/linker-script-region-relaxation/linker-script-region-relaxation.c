// Checks that recomputing the layout after relaxation starts each memory region from its origin.
// ROM is large enough for .text both before and after relaxation, but not for both added together.
//#Arch:riscv64,riscv32
//#LinkerScript:regions.ld
//#ReferenceLinkers:bfd,lld
//#Object:linker-script-region-relaxation.s
//#RunEnabled:false
//#CompArgs:-fPIE
//#LinkArgs:-no-pie --no-gc-sections
//#ExpectSym:_start section=".text",address=0x500000
//#ExpectSym:relax_data section=".data",address=0x800000
