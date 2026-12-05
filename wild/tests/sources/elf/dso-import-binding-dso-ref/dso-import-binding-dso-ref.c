//#Config:default
//#Mode:dynamic
//#LinkArgs:-shared --no-gc-sections
//#CompArgs:-fPIC
//#CompSoArgs:-fPIC
//#ReferenceLinkers:lld
//#RunEnabled:false
//#Shared:dso-import-binding-dso-ref-provider.c
//#Shared:dso-import-binding-dso-ref-liba.c
// We're linking a differently-named .so for each linker, so this is expected.
//#DiffIgnore:.dynamic.DT_NEEDED
//#ExpectDynSym:sym_dso_weak_main binding=weak
//#ExpectDynSym:sym_dso_strong_main binding=global

// A reference that originates from another linked shared object describes how
// that DSO resolves the symbol for itself at run time, not how strongly this
// output wants it. lld and GNU ld ignore such references when computing import
// bindings (verified empirically), so here where this object only weakly
// references sym_dso_weak_main while liba strongly references it, the import
// must stay WEAK; the other symbol is the converse control where this object's
// own strong reference (plus liba's weak one) gives GLOBAL.

extern void sym_dso_weak_main(void) __attribute__((weak));
extern void sym_dso_strong_main(void);

void dso_ref_caller(void) {
  if (sym_dso_weak_main) {
    sym_dso_weak_main();
  }
  sym_dso_strong_main();
}
