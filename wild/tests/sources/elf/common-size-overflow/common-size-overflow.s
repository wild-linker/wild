// COMMON symbol sizes comes from the input file. If they're so large that the total size of
// .bss can't be represented, we used to panic in debug builds and, in release builds, wrap around
// and produce a tiny .bss whose symbols described storage outside of it. We should report an error.
//#Arch:x86_64
//#CompArgs:-fPIC
//#LinkArgs:-shared
//#ReferenceLinkers:
//#RunEnabled:false
//#DiffEnabled:false
//#ExpectErrorWild:The combined size of COMMON symbols is too large
//#Object:huge.s

// Two COMMON symbols whose sizes add up to more than fits in 64 bits.
.comm small, 32, 8
