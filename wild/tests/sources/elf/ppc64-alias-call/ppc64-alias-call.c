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

// The alias gets its entry points from the symbol in the expression. GNU ld does the same, but
// its output crashes when linked with --gc-sections, so there is no linker to compare with.
//#Config:defsym-expression:default
//#LinkArgs:-pie -Wl,--defsym=add_one_alias=add_one+0
//#ReferenceLinkers:

// With more than one symbol in the expression, the alias doesn't take entry points from any of
// them. Here it gets the address of a function with a single entry point.
//#Config:defsym-two-symbols:default
//#LinkArgs:-pie -Wl,--defsym=add_one_alias=add_one-add_one+add_one_leaf
//#ReferenceLinkers:

// An object defines the alias too, as a function with a single entry point. The assignment
// replaces that definition, so its entry points no longer apply.
//#Config:override:default
//#Object:own-alias.c
//#LinkArgs:-pie -Wl,--defsym=add_one_alias=add_one

// The reverse: the object's definition has two entry points and the assigned function has one.
//#Config:override-toc:default
//#Object:own-alias.c
//#CompArgs:-fPIE -DTOC_ALIAS
//#LinkArgs:-pie -Wl,--defsym=add_one_alias=add_one_leaf

// Assigning the alias to itself leaves the object's definition, and its entry points, in place.
//#Config:self:default
//#Object:own-alias.c
//#CompArgs:-fPIE -DTOC_ALIAS -DALIAS_ADDS=1
//#LinkArgs:-pie -Wl,--defsym=add_one_alias=add_one_alias

// A call to an alias of a function has to use the local entry point of that function, just like a
// call to the function itself.

extern long add_one_alias(long value);
extern long add_one(long value);
extern long add_one_leaf(long value);

// The direct calls add nothing to the result. They keep both functions alive, which an assignment
// that replaces another definition doesn't do yet.
int main(void) { return add_one_alias(41) + add_one(-1) + add_one_leaf(-1); }
