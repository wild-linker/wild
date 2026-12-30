//#AbstractConfig:base
//#Arch:x86_64
//#ReferenceLinkers:lld
//#CompArgs:-fPIC
//#LinkArgs:-shared
//#RunDynSym:check_value
//#DiffEnabled:false
//#ExpectSym:absolute_value is_abs=true,address=0x1234

//#Config:relax:base
//#AugmentLinkerScript:absolute.ld

//#Config:no-relax:relax
//#LinkArgs:--no-relax

//#Config:override:base
//#AugmentLinkerScript:override.ld
//#CompArgs:-DDEFINE_ABSOLUTE_VALUE
//#ExpectDynSym:absolute_value_ptr

//#Config:override-no-relax:override
//#LinkArgs:--no-relax

//#Config:override-alias:base
//#AugmentLinkerScript:alias.ld
//#CompArgs:-DDEFINE_ABSOLUTE_VALUE
//#ExpectDynSym:absolute_value_ptr

#include <stdint.h>

#ifdef DEFINE_ABSOLUTE_VALUE
int absolute_value = 1;
int* absolute_value_ptr = &absolute_value;
#endif

int check_value(void) {
  uintptr_t value;
  __asm__("mov absolute_value@GOTPCREL(%%rip), %0" : "=r"(value));
  if (value != 0x1234) {
    return 1;
  }
#ifdef DEFINE_ABSOLUTE_VALUE
  if ((uintptr_t)absolute_value_ptr != 0x1234) {
    return 2;
  }
#endif
  return 42;
}
