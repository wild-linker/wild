//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:got.s
//#CompArgs:-fPIE
//#LinkArgs:-pie
// GNU ld accepts this, so there is no reference linker to compare with.
//#ReferenceLinkers:
//#ExpectErrorWild:R_PPC64_GOT_PCREL34 with non-zero addend 8 is not supported

// As with `R_PPC64_GOT16*`, a `@got@pcrel` relocation with an addend needs its own GOT entry
// holding `S + A`. We don't support that, so we must report an error rather than read a
// neighbouring GOT entry.

extern long load_got_pcrel_addend(void);

long pair[2] = {41, 42};

int main(void) { return (int)load_got_pcrel_addend(); }
