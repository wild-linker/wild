//#AbstractConfig:default
//#Mode:dynamic
//#RunEnabled:false
//#CompArgs:-fPIE -fPIC
//#DiffIgnore:section.got
// Skip the .custom section, since it is forcefully excluded from any segments.
//#DiffIgnore:section-diff-failed..custom

//#AbstractConfig:nophdrs-base:default
//#ExpectProgramHeader:LOAD flags=RX,sections=[.text]
//#ExpectProgramHeader:DYNAMIC flags=RW,sections=[.dynamic,*]
//#ExpectProgramHeader:LOAD flags=RW,sections=[.bss,*]
//#ExpectProgramHeader:LOAD flags=R,sections=[.rodata,.dynamic,*]
//#ExpectProgramHeader:LOAD sections=[]
//#NoProgramHeader:PHDR
//#NoProgramHeader:NOTE
//#NoProgramHeader:GNU_STACK
//#NoProgramHeader:GNU_RELRO
//#NoProgramHeader:GNU_PROPERTY
//#SkipArch:riscv64,riscv32

//#Config:nophdrs:nophdrs-base
//#LinkArgs:-shared -z now -T ./linker-script-phdrs.ld --defsym=is_riscv=0 --defsym=is_64_bit=1

//#AbstractConfig:riscv:nophdrs-base
//#ReferenceLinkers:bfd,lld
//#ExpectProgramHeader:RISCV_ATTRIBUTES flags=R,sections=[.riscv.attributes]
//#LinkerScript:linker-script-phdrs.ld

//#Config:riscv64:riscv
//#Arch:riscv64
//#LinkArgs:-shared -z now --defsym=is_riscv=1 --defsym=is_64_bit=1

//#Config:riscv32:riscv
//#Arch:riscv32
//#DiffMatchAny:true
//#LinkArgs:-shared -z now --defsym=is_riscv=1 --defsym=is_64_bit=0

//#Config:single-load:default
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-single-load.ld
//#ExpectProgramHeader:LOAD flags=RWX,sections=[.text,.rodata,.dynamic,*]
//#ExpectWarningWild:has a LOAD segment with RWX permissions

//#Config:single-load-with-flag:default
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-single-load-with-flag.ld
//#ExpectProgramHeader:LOAD flags=RX,sections=[.text,.rodata,.dynamic,*]

//#Config:ro-rwx:default
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-ro-rwx.ld
//#ExpectProgramHeader:LOAD flags=R,sections=[.rodata,*]
//#ExpectProgramHeader:LOAD flags=RWX,sections=[.text,.bss,*]
//#ExpectWarningWild:has a LOAD segment with RWX permissions

//#Config:non-alloc:default
//#ReferenceLinkers:bfd
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-non-alloc.ld
//#ExpectProgramHeader:LOAD flags=RX,sections=[.text,*]
//#ExpectProgramHeader:LOAD flags=RW,sections=[*]
//#ExpectSection:.comment

//#Config:no-load:default
// This configuration checks GNU PHDRS validation that LLD does not implement.
//#ReferenceLinkers:bfd
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-no-load.ld
//#ExpectErrorWild:Missing LOAD PHDR in linker script

//#Config:with-pt-phdr:default
//#SkipArch:riscv64,riscv32
// If the linker script intentionally emits overlapping segments, we need to skip the overlap check.
//#SkipOverlapSegmentsCheck:true
//#ExpectProgramHeader:PHDR sections=[],offset=0x0,mem-size=0x40
//#ExpectProgramHeader:PHDR sections=[],offset=0x40,mem-size=0x1c0
//#ExpectProgramHeader:LOAD sections=[],offset=0x0,mem-size=0x200
//#ExpectProgramHeader:LOAD flags=RX,sections=[.text,*],offset=0x0
//#ExpectProgramHeader:LOAD flags=RW,sections=[.bss,*],offset=0x0
//#ExpectProgramHeader:TLS flags=R,sections=[],offset=0x0,mem-size=0x200
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-with-pt-phdr.ld

//#Config:hdr-only-load:default
//#SkipArch:riscv64,riscv32
//#ExpectProgramHeader:LOAD flags=R,sections=[],offset=0x0,mem-size=0x190
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-hdr-only-load.ld

//#Config:discontinuous-hdr:default
// This configuration checks GNU PHDRS validation that LLD does not implement.
//#ReferenceLinkers:bfd
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-discontinuous-hdr.ld
//#ExpectError:PHDRS and FILEHDR are not supported when prior PT_LOAD headers lack them

//#Config:non-load-with-headers:default
// This configuration checks GNU PHDRS validation that LLD does not implement.
//#ReferenceLinkers:bfd
//#LinkArgs:-shared -z now -T ./linker-script-phdrs-non-load-hdr.ld
//#ExpectError:(?i-u)non-load segment [0-9]+ includes file header and/or program header

const char message[] = "Hello PHDRS";
char message2[10];

int foo(void) { return message2[0] + 42; }

const char* bar() { return &message[0]; }

__attribute__((used, section(".custom"))) int baz() { return 42; }
