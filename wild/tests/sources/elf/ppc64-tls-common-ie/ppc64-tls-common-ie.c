//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
// LLD does not support TLS common symbols.
//#ReferenceLinkers:bfd
//#CompArgs:-fPIE
//#LinkArgs:-pie
//#ExpectProgramHeader:TLS file-size=0,mem-size=4

// Initial-exec accesses to a TLS COMMON symbol get relaxed to local-exec. The first instruction of
// each access becomes a `nop`, which no longer needs anything from the symbol.

__thread int tvar __attribute__((common, tls_model("initial-exec")));

int main(void) {
  tvar += 42;
  return tvar;
}
