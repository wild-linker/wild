//#AbstractConfig:base
//#ReferenceLinkers:bfd,lld
//#Object:runtime.c
//#ExpectSym:absolute_value is_abs=true,address=0x1234
//#ExpectSym:abs_outside is_abs=true,address=0x5678
//#ExpectSym:seg_start_add is_abs=true,address=0x1000
//#ExpectSym:seg_start_align is_abs=true,address=0x1000
//#ExpectSym:pre_sec_abs is_abs=true,address=0x1111
//#ExpectSym:mid_abs is_abs=true,address=0x2222
//#ExpectSym:probe_size is_abs=true,address=0x8
//#DiffIgnore:segment.INTERP.alignment
//#DiffIgnore:.dynamic.DT_RELAENT
//#DiffIgnore:.dynamic.DT_RELA
//#SkipArch:riscv64,riscv32
//#DiffIgnore:dynsym.seg_start.section

//#Config:pie:base
//#Mode:dynamic
//#CompArgs:-fPIE
//#LinkArgs:-pie
//#LinkerScript:linker-script-absolute-pie.ld

//#Config:pie-size-probe:pie
//#CompArgs:-DTEST_SIZE_PROBE
//#ExpectSym:probe_payload_size is_abs=true,address=0x4
// BFD emits R_*_RELATIVE for probe_size = . - ADDR(.size_probe) on loongarch64 and ppc64le.
//#ReferenceLinkers:lld

//#Config:pie-got-relax:pie
//#CompArgs:-DTEST_GOT
//#Arch:x86_64
//#DiffEnabled:false
// BFD incorrectly applies the load base to this absolute symbol's GOT entry.
//#ReferenceLinkers:lld

//#Config:pie-got:pie-got-relax
//#LinkArgs:--no-relax

//#Config:pie-got-relr:pie-got
//#LinkArgs:-z pack-relative-relocs

//#Config:no-pie:base
//#CompArgs:-fno-pie
//#LinkArgs:-no-pie
//#LinkerScript:linker-script-absolute-no-pie.ld

#include <stdint.h>

#include "../common/runtime.h"

extern char absolute_value;
extern char abs_outside;
extern char seg_start_add;
extern char seg_start_align;
extern char pre_sec_abs;
extern char mid_abs;
char* volatile stored_pointer = &absolute_value;
char* volatile stored_pointer_outside = &abs_outside;
char* volatile stored_pointer_seg_add = &seg_start_add;
char* volatile stored_pointer_seg_align = &seg_start_align;
char* volatile stored_pointer_pre_abs = &pre_sec_abs;
char* volatile stored_pointer_mid_abs = &mid_abs;
#ifdef TEST_SIZE_PROBE
extern char probe_size;
extern char probe_payload_size;
__attribute__((section(".size_probe"))) char* volatile stored_size = &probe_size;
char* volatile stored_payload_size = &probe_payload_size;
#else
__attribute__((section(".size_probe"), used)) char size_probe_data[8] = {1};
#endif

void _start(void) {
  runtime_init();
  if ((uintptr_t)stored_pointer != 0x1234) {
    exit_syscall(1);
  }
  if ((uintptr_t)stored_pointer_outside != 0x5678) {
    exit_syscall(2);
  }
  if ((uintptr_t)stored_pointer_seg_add != 0x1000) {
    exit_syscall(5);
  }
  if ((uintptr_t)stored_pointer_seg_align != 0x1000) {
    exit_syscall(6);
  }
  if ((uintptr_t)stored_pointer_pre_abs != 0x1111) {
    exit_syscall(7);
  }
  if ((uintptr_t)stored_pointer_mid_abs != 0x2222) {
    exit_syscall(8);
  }
#ifdef TEST_SIZE_PROBE
  if ((uintptr_t)stored_size != sizeof(stored_size)) {
    exit_syscall(9);
  }
  if ((uintptr_t)stored_payload_size != sizeof(stored_size) - 4) {
    exit_syscall(10);
  }
#endif
#ifdef TEST_GOT
  uintptr_t got_value;
  __asm__("mov absolute_value@GOTPCREL(%%rip), %0" : "=r"(got_value));
  if (got_value != 0x1234) {
    exit_syscall(3);
  }
  uintptr_t got_value_outside;
  __asm__("mov abs_outside@GOTPCREL(%%rip), %0" : "=r"(got_value_outside));
  if (got_value_outside != 0x5678) {
    exit_syscall(4);
  }
#endif
  exit_syscall(42);
}
