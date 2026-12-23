//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:callee.s
//#CompArgs:-fPIE
//#LinkArgs:-pie

// GNU ld routes the call through a stub that saves r2 and restores it after the call. We don't
// support that, so we must report an error rather than let the callee change the caller's r2.
// GNU ld accepts this, so there is no reference linker to compare with.
//#Config:direct:default
//#ReferenceLinkers:
//#ExpectErrorWild:call to `clobber_toc`, which doesn't preserve the TOC pointer

// A call through a pointer is fine, because the caller saves and restores r2 itself.
//#Config:indirect:default
//#CompArgs:-DINDIRECT

extern long clobber_toc(void);

long payload = 42;

int main(void) {
#ifdef INDIRECT
  long (*volatile callee)(void) = clobber_toc;
  long value = callee();
#else
  long value = clobber_toc();
#endif
  // Reading a global needs r2.
  if (value != payload) {
    return 1;
  }
  return 42;
}
