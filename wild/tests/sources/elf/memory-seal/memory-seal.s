//#AbstractConfig:base
//#Arch:x86_64
//#Mode:static
//#RunEnabled:false
//#ReferenceLinkers:bfd
//#RequiresLinkerFlags:-z memory-seal

//#Config:default:base
//#NoSection:.note.gnu.property
//#NoProgramHeader:GNU_PROPERTY

//#Config:disabled:base
//#LinkArgs:-z memory-seal -z nomemory-seal
//#NoSection:.note.gnu.property
//#NoProgramHeader:GNU_PROPERTY

# GNU_PROPERTY_MEMORY_SEAL has type 3 and no payload.
//#Config:enabled:base
//#LinkArgs:-z memory-seal
//#ExpectProgramHeader:GNU_PROPERTY flags=R,file-size=24
//#ExpectSectionBytes:.note.gnu.property=0x040000000800000005000000474e55000300000000000000

# The seal must appear only once, before the IBT property.
//#Config:shared:base
//#LinkArgs:-shared -z ibt -z nomemory-seal -z memory-seal -z memory-seal
//#ExpectProgramHeader:GNU_PROPERTY flags=R,file-size=40
//#ExpectSectionBytes:.note.gnu.property=0x040000001800000005000000474e55000300000000000000020000c0040000000100000000000000

.globl _start
_start:
    ret
