//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:toc-callee.s
//#Object:pcrel-callee.c
//#Object:ifunc-callee.c
//#Object:scratch-r2.s
// lld doesn't know these relocations. GNU ld turns the call to `add_one_toc` into a branch to its
// local entry point, which needs an r2 that this caller doesn't set, so its output fails.
//#ReferenceLinkers:

//#Config:pie:default
//#CompArgs:-mcpu=power10 -fno-plt -fPIE
//#LinkArgs:-pie
//#Shared:shared-callee.c
//#CompSoArgs:-fPIC

//#Config:no-pie:default
//#CompArgs:-mcpu=power10 -fno-plt -fno-pie
//#LinkArgs:-no-pie
//#Shared:shared-callee.c
//#CompSoArgs:-fPIC

//#Config:static:default
//#CompArgs:-mcpu=power10 -fno-plt -fno-pie -DNO_SHARED
//#LinkArgs:-static

// With -fno-plt, code for POWER10 loads the address of a function with R_PPC64_PLT_PCREL34_NOTOC
// and calls it through r12. That works whatever kind of function it is.

extern long add_one_toc(long value);
extern long add_one_pcrel(long value);
extern long add_one_ifunc(long value);
extern void scratch_r2(void);

#ifdef NO_SHARED
static long add_one_shared(long value) { return value + 1; }
#else
extern long add_one_shared(long value);
#endif

int main(void) {
  // r2 is just another register here. Make sure that none of the calls relies on it.
  scratch_r2();
  long total = add_one_toc(9);
  scratch_r2();
  total += add_one_pcrel(9);
  scratch_r2();
  total += add_one_ifunc(9);
  scratch_r2();
  total += add_one_shared(11);
  return total;
}
