//#AbstractConfig:default
//#Mode:dynamic
//#LinkArgs:-shared --no-gc-sections
//#CompArgs:-fPIC
//#CompSoArgs:-fPIC
//#ReferenceLinkers:lld
//#RunEnabled:false
//#Shared:dso-import-binding-provider.c
// We're linking a differently-named .so for each linker, so this is expected.
//#DiffIgnore:.dynamic.DT_NEEDED
// We put a GLOB_DAT in .rela.dyn, other linkers use a JUMP_SLOT in .rela.plt.
//#DiffIgnore:.dynamic.DT_RELA
//#DiffIgnore:.dynamic.DT_RELAENT
//#ExpectDynSym:sym_weak_def_strong_ref binding=global
//#ExpectDynSym:sym_strong_def_strong_ref binding=global
//#ExpectDynSym:sym_weak_def_weak_ref binding=weak
//#ExpectDynSym:sym_strong_def_weak_ref binding=weak
//#ExpectDynSym:sym_weak_def_mixed_ref binding=global
//#ExpectDynSym:sym_strong_def_mixed_ref binding=global

//#Config:strong-first:default
//#Object:dso-import-binding-strong.c
//#Object:dso-import-binding-weak.c

//#Config:weak-first:default
//#Object:dso-import-binding-weak.c
//#Object:dso-import-binding-strong.c

// The binding of an undefined symbol in .dynsym (an import) must be derived
// from the referencing objects, not from the definition in the shared object.
// A global reference to a weak definition in a DSO must produce a GLOBAL
// import (a missing global symbol fails loudly at load time), while a weak
// reference must produce a WEAK import even if the DSO defines the symbol
// strongly. This matches ld.lld and GNU ld. See value_flags.rs for where the
// reference bindings are recorded.

// Primary source: deliberately doesn't reference the symbols under test so
// that the two referencing objects can be linked in either order.
int dso_import_binding_placeholder;
