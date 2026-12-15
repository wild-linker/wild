// COMMON symbol sizes comes from the input file. If they're so large that the total size of .bss
// can't be represented, we used to panic in debug builds and, in release builds, wrap around and
// produce a tiny .bss whose symbols described storage outside of it. We should report an error.
//
// The sizes are added up separately for each group of input files and then across groups, so we
// check that both are handled.
//#AbstractConfig:default
//#Arch:x86_64
//#CompArgs:-fPIC
//#LinkArgs:-shared
//#ReferenceLinkers:
//#RunEnabled:false
//#DiffEnabled:false
//#ExpectErrorWild:is too large
//#Object:huge.s

//#Config:single-thread:default
//#WildExtraLinkArgs:--threads=1

//#Config:multi-thread:default
//#WildExtraLinkArgs:--threads=2

// Two COMMON symbols whose sizes add up to more than fits in 64 bits.
.comm small, 32, 8
