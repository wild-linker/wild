//#AbstractConfig:default
//#Object:runtime.c
//#LinkArgs:--gc-sections

//#Config:progbits-after-bss:default
// GNU ld keeps .bss and .data.after_bss in one PT_LOAD instead of splitting.
//#ReferenceLinkers:lld
//#LinkerScript:progbits-after-bss.ld
//#CompArgs:-fPIE -DTEST_PROGBITS_AFTER_BSS
//#LinkArgs:-no-pie
//#ExpectProgramHeader:LOAD flags=RW,sections=[.bss,*],file-size=0
//#ExpectProgramHeader:LOAD flags=RW,sections=[.data.after_bss,*]

//#AbstractConfig:init-array:default
//#Mode:dynamic
//#LinkerScript:builtin-init-array.ld
//#Object:init.c
//#CompArgs:-fPIE -DTEST_BUILTIN_INIT_ARRAY
//#LinkArgs:-pie

//#Config:builtin-init-array:init-array
// GNU ld fails the constructor check when .init_array is redefined via INSERT.
//#ReferenceLinkers:lld
//#ExpectDynamic:DT_INIT_ARRAY
//#ExpectDynamic:DT_INIT_ARRAYSZ
//#ExpectDynamic:DT_FINI_ARRAY
//#ExpectDynamic:DT_FINI_ARRAYSZ
//#LinkArgs:-z norelro
//#NoProgramHeader:GNU_RELRO

//#Config:split-relro:init-array
//#ReferenceLinkers:
//#LinkArgs:-z relro
//#ExpectErrorWild:INSERT makes RELRO sections non-contiguous

//#Config:split-tls:default
//#ReferenceLinkers:
//#LinkerScript:split-tls.ld
//#CompArgs:-fPIE -DTEST_SPLIT_TLS
//#LinkArgs:-no-pie -z norelro
//#ExpectErrorWild:INSERT makes TLS sections non-contiguous

//#Config:reversed-tls:default
//#ReferenceLinkers:
//#LinkerScript:reversed-tls.ld
//#CompArgs:-fPIE -DTEST_SPLIT_TLS
//#LinkArgs:-no-pie -z norelro
//#ExpectErrorWild:INSERT places initialized TLS after uninitialized TLS

//#Config:duplicate-and-leading-dot:default
// lld errors on INSERT AFTER .rodata when no input .rodata section is present.
//#ReferenceLinkers:bfd
//#LinkerScript:duplicate-and-leading-dot.ld
//#CompArgs:-fPIE -DTEST_DUP_AND_DOT
//#LinkArgs:-no-pie

//#Config:chained-dot:default
// lld moves .second separately from its leading symbol assignment.
//#ReferenceLinkers:bfd
//#LinkerScript:chained-dot.ld
//#CompArgs:-fPIE -DTEST_CHAINED_DOT
//#LinkArgs:-no-pie

#include <stddef.h>
#include <stdint.h>

#include "../common/runtime.h"

#ifdef TEST_PROGBITS_AFTER_BSS

uint8_t reg_bss[257];
__attribute__((section(".data.after_bss"), used)) static uint64_t after_bss_val =
    0x1122334455667788ULL;

void _start(void) {
  runtime_init();

  for (size_t i = 0; i < sizeof(reg_bss); i++) {
    if (reg_bss[i] != 0) {
      exit_syscall(1);
    }
  }
  if (after_bss_val != 0x1122334455667788ULL) {
    exit_syscall(2);
  }
  if ((uintptr_t)&after_bss_val <= (uintptr_t)reg_bss) {
    exit_syscall(3);
  }
  reg_bss[0] = 0xAA;
  after_bss_val = 0x55;
  if (reg_bss[0] != 0xAA || after_bss_val != 0x55) {
    exit_syscall(4);
  }

  exit_syscall(42);
}

#elif defined(TEST_SPLIT_TLS)

__thread int initialized = 1;
__thread int zeroed;
__attribute__((section(".data.gap"))) int gap = 2;

void _start(void) { exit_syscall(initialized + zeroed + gap); }

#elif defined(TEST_BUILTIN_INIT_ARRAY)

#include "../common/init.h"

extern void (*__init_array_start[])(void);
static int regular_data = 10;
static int ctor_ran = 0;

__attribute__((constructor)) static void test_ctor(void) { ctor_ran = 1; }
// Populate .fini_array for the dynamic tag checks.
__attribute__((destructor)) static void test_dtor(void) {}

void _start(void) {
  runtime_init();
  call_init_functions();

  if (ctor_ran != 1) {
    exit_syscall(1);
  }
  if ((uintptr_t)__init_array_start <= (uintptr_t)&regular_data) {
    exit_syscall(2);
  }

  exit_syscall(42);
}

#elif defined(TEST_DUP_AND_DOT)

int regular_data = 1;
const int regular_ro = 2;

__attribute__((section(".foo.1"), used)) static uint64_t foo_1 = 11;
__attribute__((section(".foo.2"), used)) static uint64_t foo_2 = 22;
__attribute__((section(".data.aligned"), used)) static uint64_t aligned_val = 33;
__attribute__((section(".ro.custom"), used)) static const uint8_t ro_val = 44;

extern char __before_aligned[];
extern char __after_aligned[];
static volatile char padding[256];
extern char __before_ro[];

void _start(void) {
  runtime_init();

  if (regular_data != 1 || regular_ro != 2 || foo_1 != 11 || foo_2 != 22 || aligned_val != 33 ||
      ro_val != 44) {
    exit_syscall(1);
  }
  if (((uintptr_t)&aligned_val & 63) != 0) {
    exit_syscall(2);
  }
  if ((uintptr_t)__before_aligned != (uintptr_t)&aligned_val) {
    exit_syscall(3);
  }
  if ((uintptr_t)__before_ro != (uintptr_t)&ro_val) {
    exit_syscall(4);
  }
  padding[0] = 1;
  if ((uintptr_t)__after_aligned != (((uintptr_t)(&aligned_val + 1) + 63) & ~(uintptr_t)63)) {
    exit_syscall(5);
  }
  if ((uintptr_t)(&foo_1 + 1) != (uintptr_t)&foo_2) {
    exit_syscall(6);
  }

  exit_syscall(42);
}

#elif defined(TEST_CHAINED_DOT)

int data = 1;
__attribute__((section(".data.first"), aligned(16), used)) static uint64_t first[2] = {2, 0};
__attribute__((section(".data.second"), used)) static uint64_t second = 3;
extern char __end_first[];
extern char __start_second[];

void _start(void) {
  runtime_init();
  if (data != 1 || second != 3 ||
      (uintptr_t)__end_first != (((uintptr_t)(&second + 1) + 63) & ~(uintptr_t)63) ||
      (uintptr_t)__start_second != (uintptr_t)(&first + 1) + 8 ||
      (uintptr_t)__start_second != (uintptr_t)&second) {
    exit_syscall(1);
  }
  exit_syscall(42);
}

#endif
