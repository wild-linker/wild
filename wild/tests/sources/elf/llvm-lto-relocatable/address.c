extern int target;

int get2(void) {
  int x;
  asm("mov %1, %0" : "=r"(x) : "i"(&target));
  return x + target;
}
