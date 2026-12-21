//#LinkArgs:-z now -pie --export-dynamic --exclude-libs ALL
//#Mode:dynamic
//#RunEnabled:false
//#Archive:exclude-libs-all-export-dynamic-1.c
//#ExpectDynSym:exported_fn
//#NoDynSym:archive_fn
//#CompArgs:-fPIE

// --exclude-libs ALL should make symbols from archive members hidden, so --export-dynamic must not
// put them in .dynsym. Symbols from ordinary objects are still exported.
int archive_fn(void);

int exported_fn(void) { return 1; }

void _start(void) { archive_fn(); }
