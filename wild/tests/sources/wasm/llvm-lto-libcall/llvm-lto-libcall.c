// Without bulk memory, LLVM lowers the copy to a `memcpy` call that no IR refers to. The only
// definition is bitcode in an archive, so it has to be loaded before LTO runs.

//#AbstractConfig:base
//#RequiresLlvmLto:true
//#CompArgs:-O2 -mcpu=mvp

//#Config:full:base
//#Object:copy.c:-flto
//#Archive:memcpy.c:-flto -ffreestanding

//#Config:thin:base
//#Object:copy.c:-flto=thin
//#Archive:memcpy.c:-flto=thin -ffreestanding

void copy(void*, const void*, unsigned long);

void _start(void) {
  static char source[1024] = {42};
  char destination[1024];
  copy(destination, source, sizeof(source));
  if (destination[0] != 42) {
    __builtin_trap();
  }
}
