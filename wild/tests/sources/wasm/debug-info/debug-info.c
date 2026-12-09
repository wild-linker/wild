//#AbstractConfig:base
//#RunEnabled:false
//#CompArgs:-g -O0
//#ExpectSection:.debug_info
//#ExpectSection:.debug_line
//#ExpectSection:.debug_str
//#ExpectSection:.debug_abbrev

//#Config:default:base
//#LinkArgs:--export=used_func --export=func_with_locals --export=large_func
//#ExpectSym:_start line=79
//#ExpectSym:used_func line=38
//#ExpectSym:func_with_locals line=40
//#ExpectSym:large_func line=47

//#Config:multi-object:base
//#Object:debug-info-2.c
//#LinkArgs:--export=second_func
//#ExpectSym:_start line=79
//#ExpectSym:second_func line=1
//#Contains:second_func
//#Contains:debug-info-2.c

//#Config:gc:base
//#LinkArgs:--gc-sections --export=live_func
//#ExpectSym:live_func line=72
//#NoSym:dead_func

//#Config:shared-memory:base
//#CompArgs:-matomics -mbulk-memory
//#LinkArgs:--shared-memory --max-memory=131072 --export=shared_func
//#ExpectSharedMemory:true
//#ExpectSym:shared_func line=76
//#ExpectSym:_start line=79

volatile int global_value = 7;

__attribute__((noinline)) int used_func(int x) { return x + global_value; }

__attribute__((noinline)) int func_with_locals(int x) {
  int a = x + 1;
  long long b = (long long)x * 3;
  int c = (int)b;
  return a + c;
}

__attribute__((noinline)) int large_func(int x) {
  volatile int a0 = x + 0;
  volatile int a1 = x + 1;
  volatile int a2 = x + 2;
  volatile int a3 = x + 3;
  volatile int a4 = x + 4;
  volatile int a5 = x + 5;
  volatile int a6 = x + 6;
  volatile int a7 = x + 7;
  volatile int a8 = x + 8;
  volatile int a9 = x + 9;
  volatile int a10 = x + 10;
  volatile int a11 = x + 11;
  volatile int a12 = x + 12;
  volatile int a13 = x + 13;
  volatile int a14 = x + 14;
  volatile int a15 = x + 15;
  volatile int a16 = x + 16;
  volatile int a17 = x + 17;
  volatile int a18 = x + 18;
  volatile int a19 = x + 19;
  return a0 + a1 + a2 + a3 + a4 + a5 + a6 + a7 + a8 + a9 + a10 + a11 + a12 + a13 + a14 + a15 + a16 +
         a17 + a18 + a19;
}

__attribute__((noinline)) int live_func(void) { return global_value; }

__attribute__((noinline)) int dead_func(void) { return 123; }

__attribute__((noinline)) int shared_func(void) { return global_value; }

void _start(void) {
  if (used_func(1) != 8) {
    __builtin_trap();
  }
}
