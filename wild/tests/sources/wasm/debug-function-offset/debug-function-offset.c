//#CompArgs:-g -O0
//#LinkArgs:--no-entry --export=only_func
//#RunEnabled:false
//#ExpectDwarf:only_func address=0x2

// With one function and `--no-entry`, the CODE payload offset is the function-count LEB (1 byte)
// plus the body-size LEB (1 byte), i.e. 2. DWARF function offsets point at the locals
// declaration, matching wasm-ld. The single-function shape keeps the expected offset independent
// of the compiler's generated body sizes.
__attribute__((noinline)) int only_func(void) {
  volatile int x = 7;
  return x;
}
