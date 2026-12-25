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

// GNU ld uses a PLT stub that finds the callee's address PC-relatively. We don't support that yet.
//#Config:shared-callee:default
//#Shared:pcrel-callee.c
//#CompSoArgs:-fPIC
//#ReferenceLinkers:
//#ExpectErrorWild:call to `add_one` through the PLT

// Code for POWER10 doesn't maintain the TOC pointer in r2, so its calls use R_PPC64_REL24_NOTOC
// rather than R_PPC64_REL24.

extern long add_one(long value);

int main(void) { return add_one(41); }
