//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:plt.s
//#Shared:callee.c
//#CompArgs:-fPIE
//#CompSoArgs:-fPIC
//#LinkArgs:-pie
// GNU ld accepts this, so there is no reference linker to compare with.
//#ReferenceLinkers:
//#ExpectErrorWild:R_PPC64_PLT16_HA with non-zero addend 8 is not supported

// GNU ld gives a `@plt` relocation with an addend its own PLT entry, with a JMP_SLOT relocation
// for `callee + 8`. We don't support that, so we must report an error rather than read a
// neighbouring entry.

extern long call_plt16_addend(void);

int main(void) { return (int)call_plt16_addend(); }
