typedef int (*Function)(int value);

static int add_hundred_impl(int value) { return value + 100; }

static void* resolve_add_hundred(void) { return add_hundred_impl; }

int add_hundred(int value) __attribute__((ifunc("resolve_add_hundred")));

// A data relocation.
Function volatile from_data = add_hundred;

// A GOT-indirect reference from code.
__attribute__((noinline)) Function from_code(void) { return add_hundred; }

// r2 is just another register here. Make sure that it doesn't happen to hold a TOC pointer.
__attribute__((noinline)) int call_with_scratch_r2(Function function, int value) {
  register long r2 __asm__("r2") = -1;
  __asm__ volatile("" : : "r"(r2));
  return function(value);
}

int call_through_address(int value) {
  Function function = from_code();
  return call_with_scratch_r2(function, value) * 10 + (function == from_data);
}
