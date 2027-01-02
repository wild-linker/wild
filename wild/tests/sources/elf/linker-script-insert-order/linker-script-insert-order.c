//#AbstractConfig:default
//#CompArgs:-fPIE
//#LinkArgs:-no-pie --no-gc-sections
//#RunEnabled:false

// GNU ld resolves INSERT targets differently for forward/duplicate/synthetic/empty cases;
// Wild follows LLD's sequential placement semantics.
//#AbstractConfig:lld-only:default
//#ReferenceLinkers:lld

//#Config:forward:lld-only
//#LinkerScript:forward.ld

//#Config:duplicate:lld-only
//#LinkerScript:duplicate.ld

//#Config:synthetic-target:lld-only
//#LinkerScript:synthetic-target.ld

//#Config:empty-after-text:lld-only
//#LinkerScript:empty-after-text.ld
//#ExpectSection:.er size=0,flags=A
//#ExpectSection:.end size=0,flags=WA
//#ExpectSection:.e2 size=0,flags=WA

//#Config:cycle:lld-only
//#LinkerScript:cycle.ld

//#Config:missing-target:default
//#LinkerScript:missing-target.ld
//#ExpectError:.no_such_section

//#Config:missing-builtin:lld-only
//#LinkerScript:missing-builtin.ld
//#ExpectError:.tdata

//#Config:self:lld-only
//#LinkerScript:self.ld
//#ExpectError:.data

//#Config:discard-missing:default
//#LinkerScript:discard.ld
//#ExpectError:.missing

//#Config:nonalloc-before-alloc:lld-only
//#LinkerScript:nonalloc-before-alloc.ld
//#ExpectSection:.my_nonalloc flags=''

//#Config:section-start:lld-only
//#LinkerScript:section-start.ld
//#LinkArgs:--section-start=.data=0x20000000

//#Config:nobits-before-bss:lld-only
//#LinkerScript:nobits-before-bss.ld
//#ExpectProgramHeader:LOAD flags=RW,sections=[.data,.my_bss,.bss,*]

//#Config:unkept-anchor:lld-only
//#CompArgs:-fno-asynchronous-unwind-tables -fno-unwind-tables
//#LinkerScript:unkept-anchor.ld
//#ExpectProgramHeader:LOAD flags=RW,sections=[.foo,.bar,*]

int data = 1;
int bss_var = 0;
__asm__(".section .my_bss,\"aw\",@nobits\n.zero 16\n.previous\n");
__attribute__((section(".data.first"))) int first = 2;
__attribute__((section(".data.second"))) int second = 3;
__attribute__((section(".data.third"))) int third = 4;
__asm__(".section .my_nonalloc,\"\",@progbits\n.byte 1, 2, 3, 4\n.previous\n");

void _start(void) {}
