//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:pcrel.s

//#Config:pie:default
//#Object:got-pcrel.s
//#CompArgs:-fPIE
//#LinkArgs:-pie

//#Config:static:default
//#Object:got-pcrel.s
//#CompArgs:-fno-pie
//#LinkArgs:-static

// The absolute relocations can only be used where addresses are known at link time. lld doesn't
// support them.
//#Config:absolute:static
//#Object:d34.s
//#CompArgs:-DTEST_ABSOLUTE
//#ReferenceLinkers:bfd

// The GOT accessors live in a shared object and `payload` is defined by the executable, so the
// shared object's GOT entry is filled in by a dynamic relocation.
//#Config:shared:default
//#Shared:got-pcrel.s
//#CompArgs:-fPIE
//#LinkArgs:-pie

// GNU ld resolves the direct reference to the shared object's load address even though
// `payload` is defined outside the shared object.
//#Config:shared-external:default
//#Object:got-pcrel.s
//#CompArgs:-fPIC -fvisibility=hidden -DEXTERNAL_PAYLOAD
//#LinkArgs:-shared
//#ReferenceLinkers:lld
//#ExpectError:R_PPC64_PCREL34.*cannot be used

// GNU ld adds the PIE's load address to the absolute value of `payload`.
//#Config:pie-absolute:pie
//#CompArgs:-DABSOLUTE_PAYLOAD
//#ReferenceLinkers:lld
//#ExpectError:R_PPC64_PCREL34.*absolute

// `pair` is an alias, defined on the command line, of a symbol that has an address.
//#Config:pie-alias:pie
//#CompArgs:-Dpair=storage
//#LinkArgs:-Wl,--defsym=pair=storage

// Code for POWER10 uses prefixed instructions (`pla`, `pld`) to reach data relative to the address
// of the instruction rather than relative to the TOC pointer.

extern long load_pcrel(void);
extern long load_pcrel_addend(void);
extern long load_pcrel_negative(void);
extern long load_got_pcrel(void);
extern long load_got_pcrel_opt(void);
extern long load_d34(void);
extern long load_d34_lo(void);

#if defined(ABSOLUTE_PAYLOAD)
__asm__(".globl payload\n.set payload, 123");
#elif !defined(EXTERNAL_PAYLOAD)
long payload = 42;
#endif

long pair[2] = {41, 42};

int main(void) {
  if (load_pcrel() != 42) {
    return 1;
  }
  if (load_pcrel_addend() != 42) {
    return 2;
  }
  if (load_pcrel_negative() != 42) {
    return 3;
  }
  if (load_got_pcrel() != 42) {
    return 4;
  }
  if (load_got_pcrel_opt() != 42) {
    return 5;
  }
#ifdef TEST_ABSOLUTE
  if (load_d34() != 42) {
    return 6;
  }
  if (load_d34_lo() != 42) {
    return 7;
  }
#endif
  return 42;
}
