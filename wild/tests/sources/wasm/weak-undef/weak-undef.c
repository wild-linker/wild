//#Object:weak-undef2.c
//#DoesNotContain: env
// Wild names the stub for an undefined weak function after the symbol, `wasm-ld`
// `undefined_weak:{symbol}`.
//#DiffIgnore:wasm.name.function.extra.foo
//#DiffIgnore:wasm.name.function.extra.optional_foo
//#DiffIgnore:wasm.name.function.missing.undefined_weak:*

__attribute__((weak)) int foo(int x);

extern int other_uses_foo(void);

void _start(void) {
  if (foo) {
    if (foo(1) != 2) {
      __builtin_trap();
    }
  }
  if (other_uses_foo() != 0) {
    __builtin_trap();
  }
}
