//#AbstractConfig:base
//#LinkArgs: -z stack-size=65536 --export=__stack_low --export=__stack_high

//#Config:stack-first:base
//#LinkArgs: --stack-first
//#ExpectSym: __stack_low address=0
//#ExpectSym: __stack_high address=65536

//#Config:no-stack-first:base
//#LinkArgs: --no-stack-first
//#RequiresLinkerFlags: --no-stack-first
//#ExpectSym: __stack_low
//#ExpectSym: __stack_high

extern char __stack_low;
extern char __stack_high;
extern char __data_end;

int data = 1;

void _start(void) {
  volatile char local = 0;
  unsigned long low = (unsigned long)&__stack_low;
  unsigned long high = (unsigned long)&__stack_high;
  unsigned long local_addr = (unsigned long)&local;

  if (high - low != 65536) {
    __builtin_trap();
  }
  if (local_addr < low || local_addr >= high) {
    __builtin_trap();
  }
  // The stack is either below or above static data.
  if (low != 0 && low < (unsigned long)&__data_end) {
    __builtin_trap();
  }
  if (data != 1) {
    __builtin_trap();
  }
}
