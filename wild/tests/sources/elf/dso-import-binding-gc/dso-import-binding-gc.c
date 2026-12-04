//#Config:gc
//#Mode:dynamic
//#LinkArgs:-shared
//#CompArgs:-fPIC
//#CompSoArgs:-fPIC
//#ReferenceLinkers:lld
//#RunEnabled:false
//#Object:dso-import-binding-gc-dead.c
//#Shared:dso-import-binding-gc-provider.c
// We're linking a differently-named .so for each linker, so this is expected.
//#DiffIgnore:.dynamic.DT_NEEDED
//#ExpectDynSym:sym_gc_ref binding=global
//#ExpectDynSym:sym_gc_live_only binding=weak
//#NoSym:dead_fn

//#Config:no-gc
//#Mode:dynamic
//#LinkArgs:-shared --no-gc-sections
//#CompArgs:-fPIC
//#CompSoArgs:-fPIC
//#ReferenceLinkers:lld
//#RunEnabled:false
//#Object:dso-import-binding-gc-dead.c
//#Shared:dso-import-binding-gc-provider.c
// We're linking a differently-named .so for each linker, so this is expected.
//#DiffIgnore:.dynamic.DT_NEEDED
//#ExpectDynSym:sym_gc_ref binding=global
//#ExpectDynSym:sym_gc_live_only binding=weak

// The binding of an import must come from the strongest reference even when
// that reference sits in a section that --gc-sections discards: lld and GNU ld
// both still count references originating from discarded sections (verified
// empirically), so the strong reference inside the dead section has to keep
// forcing sym_gc_ref's import to GLOBAL. Only the live weak reference to
// sym_gc_ref survives the collection, and a weak reference on its own would
// give WEAK, which sym_gc_live_only demonstrates as the control.

extern void sym_gc_ref(void) __attribute__((weak));
extern void sym_gc_live_only(void) __attribute__((weak));

// Rooted via .init_array, so it survives --gc-sections.
__attribute__((constructor, noinline)) static void live_fn(void) {
  if (sym_gc_ref) {
    sym_gc_ref();
  }
  if (sym_gc_live_only) {
    sym_gc_live_only();
  }
}
