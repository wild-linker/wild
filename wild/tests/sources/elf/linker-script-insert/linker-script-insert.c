//#AbstractConfig:runtime
//#Object:runtime.c
//#CompArgs:-fPIE
//#LinkArgs:-no-pie --gc-sections

//#Config:default:runtime
//#LinkerScript:linker-script-insert-after.ld
//#LinkerScript:linker-script-insert-before.ld
//#CompArgs:-ffunction-sections -fdata-sections

//#Config:progbits-after-bss:runtime
// GNU ld keeps .bss and .data.after_bss in one PT_LOAD instead of splitting.
//#ReferenceLinkers:lld
//#LinkerScript:progbits-after-bss.ld
//#CompArgs:-DTEST_AFTER_BSS
//#ExpectProgramHeader:LOAD flags=RW,sections=[.bss,*],file-size=0
//#ExpectProgramHeader:LOAD flags=RW,sections=[.data.after_bss,*]

//#Config:tbss-after-bss:runtime
// GNU ld keeps .bss and .data.after_bss in one PT_LOAD; LLD splits them.
//#ReferenceLinkers:lld
//#LinkerScript:tbss-after-bss.ld
//#CompArgs:-DTEST_AFTER_BSS -DTEST_TBSS
//#LinkArgs:--no-gc-sections
//#ExpectProgramHeader:LOAD flags=RW,sections=[.bss,*],file-size=0
//#ExpectProgramHeader:LOAD flags=RW,sections=[.data.after_bss,*]
//#ExpectProgramHeader:TLS sections=[.tbss,*]

//#Config:tbss-before-relro:runtime
//#ReferenceLinkers:lld
//#LinkerScript:progbits-after-bss.ld
//#CompArgs:-DTEST_AFTER_BSS -DTEST_TBSS
//#LinkArgs:-z relro --no-gc-sections
//#ExpectProgramHeader:LOAD flags=RW,sections=[.bss,*],file-size=0
//#ExpectProgramHeader:LOAD flags=RW,sections=[.data.after_bss,*]
//#ExpectProgramHeader:TLS sections=[.tbss,*]

//#Config:empty-bss:runtime
// GNU ld differs on empty .bss segment grouping; LLD keeps .data and .data.after_bss together.
//#ReferenceLinkers:lld
//#LinkerScript:progbits-after-bss.ld
//#CompArgs:-DTEST_EMPTY_BSS
//#ExpectProgramHeader:LOAD flags=RW,sections=[.data,.data.after_bss,*]

//#AbstractConfig:relro
//#Mode:dynamic
//#Object:runtime.c
//#Object:init.c
//#CompArgs:-fPIE -DTEST_RELRO
//#LinkArgs:-pie --gc-sections

//#Config:builtin-init-array:relro
// GNU ld fails constructor execution when .init_array is redefined via INSERT.
//#ReferenceLinkers:lld
//#LinkerScript:builtin-init-array.ld
//#CompArgs:-DREORDER_INIT
//#LinkArgs:-z norelro
//#ExpectDynamic:DT_INIT_ARRAY
//#ExpectDynamic:DT_INIT_ARRAYSZ
//#ExpectDynamic:DT_FINI_ARRAY
//#ExpectDynamic:DT_FINI_ARRAYSZ
//#NoProgramHeader:GNU_RELRO

//#Config:split-relro:relro
// LLD drops relocated .init_array out of PT_GNU_RELRO; Wild rejects split PT_GNU_RELRO.
//#ReferenceLinkers:
//#LinkerScript:builtin-init-array.ld
//#CompArgs:-DREORDER_INIT
//#LinkArgs:-z relro
//#ExpectErrorWild:Multiple PT_GNU_RELRO segments are not supported

//#Config:writable-before-relro:relro
// LLD places .writable on a page protected by RELRO (faults at runtime); GNU ld merges RWX or
// drops PT_GNU_RELRO depending on target/configuration.
//#ReferenceLinkers:
//#LinkerScript:writable-before-relro.ld
//#LinkArgs:-z relro
//#ExpectProgramHeader:GNU_RELRO flags=R,sections=[*]
//#ExpectProgramHeader:LOAD flags=RW,sections=[.writable,*]

//#Config:writable-before-relro-norelro:relro
// GNU ld merges .writable into the RWE segment with .text; LLD and Wild group it with .init_array.
//#ReferenceLinkers:lld
//#LinkerScript:writable-before-relro.ld
//#LinkArgs:-z norelro
//#NoProgramHeader:GNU_RELRO
//#ExpectProgramHeader:LOAD flags=RW,sections=[.writable,.init_array,*]

//#Config:writable-after-got:relro
// GNU ld places .writable inside PT_GNU_RELRO and LLD orphans .relro_padding onto .writable's page;
// both fault at runtime when .writable is written.
// On ppc64le, .toc is also RELRO after .got, so INSERT AFTER .got splits PT_GNU_RELRO.
//#SkipArch:ppc64le
//#ReferenceLinkers:
//#LinkerScript:writable-after-got.ld
//#LinkArgs:-z relro
//#ExpectProgramHeader:GNU_RELRO flags=R,sections=[*]
//#ExpectProgramHeader:LOAD flags=RW,sections=[.writable,*]

//#Config:comment-in-relro:relro
//#LinkerScript:comment-in-relro.ld
//#LinkArgs:-z relro
//#ExpectProgramHeader:GNU_RELRO flags=R,sections=[*]

//#Config:note-in-relro:relro
//#LinkerScript:note-in-relro.ld
//#CompArgs:-DTEST_NOTE_IN_RELRO
//#LinkArgs:-z relro
//#ExpectProgramHeader:GNU_RELRO flags=R,sections=[*]
//#ExpectSection:.my_note flags=''

#include <stddef.h>
#include <stdint.h>

#include "../common/runtime.h"

#if defined(TEST_EMPTY_BSS)
int data = 40;
__attribute__((section(".data.after_bss"))) int extra = 2;

void _start(void) {
  runtime_init();
  exit_syscall(data + extra);
}
#elif defined(TEST_AFTER_BSS)
#ifdef TEST_TBSS
__thread int tls_zero;
#endif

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
#elif defined(TEST_RELRO)
#include "../common/init.h"

extern void (*__init_array_start[])(void);
#ifdef REORDER_INIT
static int regular_data = 10;
#endif
#ifdef TEST_NOTE_IN_RELRO
__asm__(".section .my_note,\"\",@note\n.long 1, 2, 3\n.previous\n");
#endif
__attribute__((section(".writable"))) static volatile int writable = 1;
static int ctor_ran = 0;

__attribute__((constructor)) static void test_ctor(void) { ctor_ran = 1; }
// Populate .fini_array for the dynamic tag checks.
__attribute__((destructor)) static void test_dtor(void) {}

void _start(void) {
  runtime_init();
  writable = 42;
  call_init_functions();

  if (ctor_ran != 1) {
    exit_syscall(1);
  }
#ifdef REORDER_INIT
  if ((uintptr_t)__init_array_start <= (uintptr_t)&regular_data) {
    exit_syscall(2);
  }
#endif
  exit_syscall(writable);
}
#else
int regular_data = 10;
int regular_bss = 0;

__attribute__((section(".data.before_data"), used)) static uint64_t before_val = 7;
__attribute__((section(".data.hare_init_array"), used)) static uint64_t init_vals[2] = {11, 22};
__attribute__((section(".data.hare_fini_array"), used)) static uint64_t fini_val = 9;

extern const uint64_t __before_data_start[];
extern const uint64_t __before_data_end[];
extern const uint64_t __hare_init_array_start[];
extern const uint64_t __hare_init_array_end[];
extern const uint64_t __hare_fini_array_start[];
extern const uint64_t __hare_fini_array_end[];
extern const uint64_t __hare_test_array_start[];
extern const uint64_t __hare_test_array_end[];

void _start(void) {
  runtime_init();

  if (regular_data != 10 || regular_bss != 0) {
    exit_syscall(1);
  }
  if ((uintptr_t)__before_data_end - (uintptr_t)__before_data_start != sizeof(uint64_t)) {
    exit_syscall(2);
  }
  if (__before_data_start[0] != 7) {
    exit_syscall(3);
  }
  if ((uintptr_t)__hare_init_array_end - (uintptr_t)__hare_init_array_start !=
      2 * sizeof(uint64_t)) {
    exit_syscall(4);
  }
  if (__hare_init_array_start[0] != 11 || __hare_init_array_start[1] != 22) {
    exit_syscall(5);
  }
  if ((uintptr_t)__hare_fini_array_end - (uintptr_t)__hare_fini_array_start != sizeof(uint64_t)) {
    exit_syscall(6);
  }
  if (__hare_fini_array_start[0] != 9) {
    exit_syscall(7);
  }
  if ((uintptr_t)__hare_test_array_start != (uintptr_t)__hare_test_array_end) {
    exit_syscall(8);
  }
  if ((uintptr_t)__hare_test_array_start == 0 ||
      (uintptr_t)__hare_test_array_start < (uintptr_t)__hare_fini_array_end ||
      (uintptr_t)__hare_test_array_end > (uintptr_t)&regular_bss) {
    exit_syscall(9);
  }
  if ((uintptr_t)__before_data_start >= (uintptr_t)&regular_data) {
    exit_syscall(10);
  }
  if ((uintptr_t)&regular_data >= (uintptr_t)__hare_init_array_start) {
    exit_syscall(11);
  }
  if ((uintptr_t)__hare_init_array_start >= (uintptr_t)__hare_fini_array_start) {
    exit_syscall(12);
  }

  exit_syscall(42);
}
#endif
