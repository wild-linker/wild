//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false

//#Config:pie:default
//#Object:got.s
//#CompArgs:-fPIE
//#LinkArgs:-pie

//#Config:static:default
//#Object:got.s
//#CompArgs:-fno-pie
//#LinkArgs:-static

// The accessors live in a shared object and `payload` is defined by the executable, so the shared
// object's GOT entry is filled in by a dynamic relocation.
//#Config:shared:default
//#Shared:got.s
//#CompArgs:-fPIE
//#LinkArgs:-pie

// Hand-written assembly reaches data through `@got` relocations (`R_PPC64_GOT16*`) rather than a
// compiler-generated `.toc` entry. glibc's static `__longjmp` does this.

extern long load_got16_ha_lo_ds(void);
extern long load_got16_hi_lo(void);
extern long load_got16_ds(void);
extern long load_got16(void);

long payload = 42;

int main(void) {
  if (load_got16_ha_lo_ds() != 42) {
    return 1;
  }
  if (load_got16_hi_lo() != 42) {
    return 2;
  }
  if (load_got16_ds() != 42) {
    return 3;
  }
  if (load_got16() != 42) {
    return 4;
  }
  return 42;
}
