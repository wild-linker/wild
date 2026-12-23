//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:callee.c
//#CompArgs:-fPIE
// lld branches to the global entry point of `add_one`, which computes r2 from r12. A direct call
// doesn't set r12.
//#ReferenceLinkers:bfd

//#Config:defsym:default
//#LinkArgs:-pie -Wl,--defsym=add_one_alias=add_one

// A call to an alias of a function has to use the local entry point of that function, just like a
// call to the function itself.

extern long add_one_alias(long value);

int main(void) { return add_one_alias(41); }
