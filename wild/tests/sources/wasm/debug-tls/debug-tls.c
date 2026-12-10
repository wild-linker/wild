//#CompArgs:-g -O0 -matomics -mbulk-memory
//#LinkArgs:--shared-memory --max-memory=131072 --no-entry --export=read_tls
//#RunEnabled:false
//#ExpectSharedMemory:true
//#ExpectSection:.debug_info
//#ExpectDwarf:tls_second address=0x4

_Thread_local int tls_first = 1;
_Thread_local int tls_second = 2;

// Reference both so that linker GC keeps both TLS segments, making tls_second's
// offset deterministic (4).
__attribute__((noinline)) int read_tls(void) { return tls_first + tls_second; }
