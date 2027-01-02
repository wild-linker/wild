//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#CompArgs:-mcpu=power10 -fPIE
//#LinkArgs:-pie

// The callee is also built for POWER10, so it doesn't need the TOC pointer either.
//#Config:pcrel-callee:default
//#Object:pcrel-callee.c

// The callee has a single entry point and preserves r2.
//#Config:leaf-callee:default
//#Object:leaf-callee.s

// GNU ld routes the call through a stub that puts the address of the callee's global entry point
// in r12. We don't support that yet. GNU ld accepts this, so there is no reference linker to
// compare with.
//#Config:toc-callee:default
//#Object:toc-callee.s
//#ReferenceLinkers:
//#ExpectErrorWild:call to `add_one`, which needs the TOC pointer

// An alias made on the command line has the entry points of the function that it refers to.
//#Config:toc-callee-alias:default
//#Object:toc-callee.s
//#CompArgs:-mcpu=power10 -fPIE -Dadd_one=add_one_alias
//#LinkArgs:-pie -Wl,--defsym=add_one_alias=add_one
//#ReferenceLinkers:
//#ExpectErrorWild:call to `add_one_alias`, which needs the TOC pointer

// The call goes through the entry point of the PLT stub that finds the callee's address
// PC-relatively.
//#Config:shared-callee:default
//#Shared:pcrel-callee.c
//#CompSoArgs:-fPIC

// A caller that maintains r2 calls the same function, so both entry points of the stub get used.
//#Config:shared-callee-mixed:default
//#Shared:pcrel-callee.c
//#CompSoArgs:-fPIC
//#Object:toc-caller.s
//#CompArgs:-mcpu=power10 -fPIE -DMIXED_CALLERS

// The executable interposes `adjust`. If the shared object calls its own definition,
// `add_one(41)` returns 41.
//#Config:exported-callee:default
//#Shared:exported-callee.c
//#CompSoArgs:-mcpu=power10 -fPIC
//#CompArgs:-mcpu=power10 -fPIE -DINTERPOSE

//#Config:ifunc-callee:default
//#Object:ifunc-callee.c

// This caller may run on a CPU that lacks prefixed instructions, which our stub uses. GNU ld gives
// it a longer stub.
//#Config:p9notoc-shared-callee:default
//#Shared:pcrel-callee.c
//#CompSoArgs:-fPIC
//#Object:p9notoc-caller.s
//#CompArgs:-mcpu=power10 -fPIE -DP9NOTOC_CALLER
//#ReferenceLinkers:
//#ExpectErrorWild:call to `add_one` through the PLT.*can't use prefixed instructions

// Code for POWER10 doesn't maintain the TOC pointer in r2, so its calls use R_PPC64_REL24_NOTOC
// rather than R_PPC64_REL24.

extern long add_one(long value);

#ifdef INTERPOSE
long adjust(long value) { return value; }
#endif

#if defined(MIXED_CALLERS)

extern long call_add_one(long value);

// `call_add_one` has a global entry point that needs r12, which an indirect call sets.
long (*volatile toc_caller)(long value) = call_add_one;

int main(void) { return add_one(20) + toc_caller(20); }

#elif defined(P9NOTOC_CALLER)

extern long call_add_one(long value);

int main(void) { return call_add_one(41); }

#else

int main(void) { return add_one(41); }

#endif
