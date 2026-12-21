// Linked alongside the output as its own shared object. Its references to the
// symbols must not affect the bindings of the imports in the output.
extern void sym_dso_weak_main(void);
extern void sym_dso_strong_main(void) __attribute__((weak));

void dso_ref_liba(void) {
  sym_dso_weak_main();
  if (sym_dso_strong_main) {
    sym_dso_strong_main();
  }
}
