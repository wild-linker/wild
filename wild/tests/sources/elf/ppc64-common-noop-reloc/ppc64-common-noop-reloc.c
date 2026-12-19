//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:common.s
//#CompArgs:-fPIE
//#LinkArgs:-pie
//#ExpectSym:used_common size=8

// A relocation that needs nothing from its symbol (`R_PPC64_NONE`) must not affect how much space
// we reserve for a COMMON symbol, whether or not something else also refers to that symbol.

extern long store_and_load(void);

int main(void) { return (int)store_and_load(); }
