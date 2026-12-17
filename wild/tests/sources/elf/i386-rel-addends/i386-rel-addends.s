//#AbstractConfig:default
//#Arch:i386
//#Compiler:clang
//#RunEnabled:false

//#Config:ctors:default
// LLD keeps .ctors instead of reversing it into .init_array.
//#ReferenceLinkers:bfd
//#LinkArgs:-no-pie -Ttext=0x500000
//#Object:ctors.s
//#ExpectSectionBytes:.init_array=0x0500500004005000
//#DiffIgnore:section.init_array.alignment

//#Config:script:default
//#Mode:dynamic
//#LinkArgs:-pie --no-gc-sections
//#LinkerScript:marker.ld
//#Object:script.s
//#ExpectReloc:.rel.dyn at=ptr,target="",type=8
//#ExpectSectionBytes:.data=0x04000100
//#DiffIgnore:.dynamic.DT_RELCOUNT
//#DiffIgnore:dynsym.marker.section

.text
.globl _start
_start:
    .space 4
