//#AbstractConfig:base
//#Arch:x86_64
//#IncrementalReserve:0:0
//#CompArgs:-fno-PIE -fno-asynchronous-unwind-tables -fno-stack-protector -fcf-protection=none
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:answer.c:-DBASE=40
//#DiffEnabled:false
//#ExpectSection:.text flags=AX
//#ExpectSection:.data flags=WA,size=4
//#Incremental:incremental-c.c:-DADJUSTMENT=3
//#IncrementalExpectExit:43

//#Config:updates:base
//#IncrementalBatch:object-flags
//#Incremental:answer.c:-DEXTRA=4
//#IncrementalExpectExit:47

//#IncrementalBatch:reset-main
//#Incremental:incremental-c.c
//#IncrementalExpectExit:46

//#IncrementalBatch:reset-other
//#Incremental:answer.c

//#Config:debug:updates
//#CompArgs:-g
//#NoSection:.debug_info
//#NoSection:.debug_line
//#NoSection:.debug_str

//#Config:compressed-debug:debug
//#CompArgs:-gz=zlib
//#RequiresCompilerFlags:-gz=zlib

#ifndef ADJUSTMENT
#define ADJUSTMENT 2
#endif

int adjustment = ADJUSTMENT;
int answer(void);

void _start(void) {
  long status = answer() + adjustment;
  __asm__ volatile("syscall" : : "a"(60L), "D"(status) : "rcx", "r11", "memory");
  __builtin_unreachable();
}
