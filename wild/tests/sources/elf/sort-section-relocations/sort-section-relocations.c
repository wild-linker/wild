//#AbstractConfig:default
//#Arch:x86_64
//#Object:runtime.c
//#Shared:shared.c
//#Mode:dynamic
//#CompArgs:-fPIE -ffunction-sections -fdata-sections
//#CompSoArgs:-fPIC
//#LinkArgs:-pie -z now
//#LinkSoArgs:-no-pie
//#DiffIgnore:.dynamic.DT_NEEDED

//#Config:name:default
//#LinkArgs:--sort-section=name

//#Config:name-relr:name
//#LinkArgs:-z pack-relative-relocs
//#RelrCount:6

//#Config:script:default
//#LinkArgs:--no-gc-sections
//#LinkerScript:sort.ld
//#DiffIgnore:segment.INTERP.alignment

//#Config:script-relr:script
//#LinkArgs:-z pack-relative-relocs
//#RelrCount:6

#include "../common/runtime.h"

extern int external_value(void);

static int local_value = 42;

int* pointers[]
    __attribute__((section(".data.sorted"))) = {&local_value, &local_value, &local_value};

int* pointers2[]
    __attribute__((section(".data.sorted2"))) = {&local_value, &local_value, &local_value};

int (*function_pointer)(void) = external_value;

static void init(void) {}

void (*unsorted_pointer)(void) __attribute__((section(".init_array"))) = init;

void _start(void) {
  runtime_init();
  for (int i = 0; i < 3; ++i) {
    if (*pointers[i] != 42) exit_syscall(1);
    if (*pointers2[i] != 42) exit_syscall(3);
  }
  if (function_pointer() != 42) exit_syscall(2);
  unsorted_pointer();
  exit_syscall(42);
}
