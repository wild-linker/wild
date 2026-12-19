//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:got.s
//#CompArgs:-fPIE
//#LinkArgs:-pie
// GNU ld accepts this, so there is no reference linker to compare with.
//#ReferenceLinkers:
//#ExpectErrorWild:R_PPC64_GOT16_HA with non-zero addend 8 is not supported

// The psABI gives a `@got` relocation with an addend its own GOT entry holding `S + A`. We don't
// support that, so we must report an error rather than read a neighbouring GOT entry.

extern long load_got16_addend(void);

long pair[2] = {41, 42};

int main(void) { return (int)load_got16_addend(); }
