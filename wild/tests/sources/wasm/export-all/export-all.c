// --export-all exports every defined, non-local symbol, hidden ones included, together with the
// linker-defined symbols, and keeps them live under --gc-sections.

//#AbstractConfig:base
//#Object:export-all2.c
//#LinkArgs: --export-all
//#ExpectSym: _start
//#ExpectSym: hidden_func
//#ExpectSym: weak_func
//#ExpectSym: unreferenced_func
//#ExpectSym: other_func
//#ExpectSym: hidden_data
//#ExpectSym: unreferenced_data
//#ExpectSym: other_data
//#ExpectSym: explicit_export
//#NoSym: explicit_fn
//#NoSym: local_func
//#NoSym: local_data
//#ExpectSym: __wasm_call_ctors
//#ExpectSym: __dso_handle
//#ExpectSym: __data_end
//#ExpectSym: __stack_low
//#ExpectSym: __stack_high
//#ExpectSym: __global_base
//#ExpectSym: __heap_base
//#ExpectSym: __heap_end
//#ExpectSym: __memory_base
//#ExpectSym: __table_base
//#ExpectSym: __wasm_first_page_end
//#ExpectSym: __indirect_function_table

//#Config:default:base

//#Config:no-gc-sections:base
//#LinkArgs: --no-gc-sections

// Without `mutable-globals`, the linker-defined `__stack_pointer` isn't exported.
//#Config:mvp:base
//#CompArgs: -mcpu=mvp
//#NoSym: __stack_pointer

#define HIDDEN __attribute__((visibility("hidden")))

HIDDEN int hidden_func(int x) { return x * 2; }

static int local_func(int x) { return x - 1; }

// Also defined in export-all2.c. Only one definition is kept and exported.
HIDDEN __attribute__((weak)) int weak_func(void) { return 42; }

HIDDEN int hidden_data = 8;

static int local_data = 7;

// Exported under its export name only.
__attribute__((export_name("explicit_export"))) int explicit_fn(void) { return 1; }

HIDDEN int unreferenced_func(void) { return 99; }

HIDDEN int unreferenced_data = 100;

int other_func(void);

int (*func_ptr)(int) = hidden_func;

void _start(void) {
  int v = local_data + hidden_data;
  v = func_ptr(v);
  v = local_func(v);
  v += weak_func() + other_func();
  if (v != 76) {
    __builtin_trap();
  }
}
