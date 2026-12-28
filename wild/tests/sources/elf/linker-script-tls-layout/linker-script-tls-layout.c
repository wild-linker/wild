//#AbstractConfig:default
//#CompArgs:-fPIE
//#LinkArgs:-no-pie --no-gc-sections

//#Config:split:default
// LLD creates a single TLS segment spanning the gap.
//#ReferenceLinkers:
//#LinkerScript:split.ld
//#ExpectErrorWild:Multiple PT_TLS segments are not supported

//#Config:empty-tail:split
//#CompArgs:-DEMPTY_TAIL

//#Config:adjacent:default
//#LinkerScript:adjacent.ld
//#RunEnabled:false
//#ExpectProgramHeader:TLS file-size=4,mem-size=8

//#Config:section-start:default
//#ReferenceLinkers:
//#CompArgs:-DCUSTOM
//#LinkArgs:--section-start=.my_tls=0x600000
//#ExpectErrorWild:Multiple PT_TLS segments are not supported

//#Config:single:default
//#ReferenceLinkers:
//#CompArgs:-DCUSTOM -DSINGLE
//#LinkArgs:--section-start=.my_tls=0x600000
//#RunEnabled:false
//#ExpectProgramHeader:TLS file-size=4,mem-size=4

//#Config:explicit:default
//#ReferenceLinkers:
//#LinkerScript:two.ld
//#ExpectErrorWild:Multiple PT_TLS segments are not supported

//#Config:insert-unmatched:default
//#ReferenceLinkers:lld
//#LinkerScript:insert-unmatched.ld
//#RunEnabled:false
//#ExpectProgramHeader:TLS file-size=4,mem-size=8

//#Config:insert-split:default
//#ReferenceLinkers:
//#LinkerScript:insert-split.ld
//#ExpectErrorWild:Multiple PT_TLS segments are not supported

#ifdef CUSTOM
__thread int custom __attribute__((section(".my_tls"))) = 3;
#endif
#ifndef SINGLE
__thread int initialized = 1;
#ifdef EMPTY_TAIL
__thread int zeroed[0];
#else
__thread int zeroed;
#endif
__attribute__((section(".gap"))) int gap = 2;

#endif

void _start(void) {}
