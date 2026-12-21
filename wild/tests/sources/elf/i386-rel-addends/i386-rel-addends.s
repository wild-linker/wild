//#AbstractConfig:default
//#Arch:i386
//#Compiler:clang
//#RunEnabled:false

//#Config:absolute32:default
//#LinkArgs:-no-pie --no-gc-sections --defsym=base=1
//#Object:absolute32.s
//#ExpectSectionBytes:.data=0xffffffff00000080

//#Config:partial32:default
//#LinkArgs:-r
//#Object:partial32.s
//#ExpectReloc:.data offset=0,target=.text,type=1
//#ExpectSectionBytes:.data=0x03000080
//#DiffIgnore:section-diff-failed..text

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
