// Object with weak undefined references to functions defined by the shared
// object.

__attribute__((weak)) extern void sym_weak_def_weak_ref(void);
__attribute__((weak)) extern void sym_strong_def_weak_ref(void);
__attribute__((weak)) extern void sym_weak_def_mixed_ref(void);
__attribute__((weak)) extern void sym_strong_def_mixed_ref(void);

__attribute__((visibility("default"))) void call_all_weak(void) {
  sym_weak_def_weak_ref();
  sym_strong_def_weak_ref();
  sym_weak_def_mixed_ref();
  sym_strong_def_mixed_ref();
}
