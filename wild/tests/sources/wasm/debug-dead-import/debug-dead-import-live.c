__attribute__((noinline)) int live_stack_user(void) {
  volatile int y = 3;
  return y;
}

void _start(void) {
  if (live_stack_user() != 3) {
    __builtin_trap();
  }
}
