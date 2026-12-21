// Object with global (strong) undefined references to functions defined by
// the shared object.

extern void sym_weak_def_strong_ref(void);
extern void sym_strong_def_strong_ref(void);
extern void sym_weak_def_mixed_ref(void);
extern void sym_strong_def_mixed_ref(void);

__attribute__((visibility("default"))) void call_all_strong(void) {
  sym_weak_def_strong_ref();
  sym_strong_def_strong_ref();
  sym_weak_def_mixed_ref();
  sym_strong_def_mixed_ref();
}
