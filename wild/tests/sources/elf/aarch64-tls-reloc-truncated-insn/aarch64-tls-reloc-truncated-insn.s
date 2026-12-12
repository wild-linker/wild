// A malformed object can place a relocation so that the instruction it applies to extends past the
// end of its section. Here, a TLS relocation sits at offset zero of a one-byte executable section.
// TLS relocations in executables are normally relaxed by rewriting the 4-byte instruction in place.
// We used to try that unconditionally and panic. We should report an error instead.
//#AbstractConfig:base
//#Arch:aarch64
//#LinkerDriver:gcc
//#CompArgs:-fno-pie
//#LinkArgs:-nostdlib -static
//#ReferenceLinkers:
//#RunEnabled:false
//#DiffEnabled:false

//#Config:tlsdesc-adr-page21:base
//#Object:truncated.S:-DRELOC=R_AARCH64_TLSDESC_ADR_PAGE21
//#ExpectErrorWild:Relocation outside of bounds of section

//#Config:tlsdesc-ld64-lo12:base
//#Object:truncated.S:-DRELOC=R_AARCH64_TLSDESC_LD64_LO12
//#ExpectErrorWild:Relocation outside of bounds of section

//#Config:tlsdesc-add-lo12:base
//#Object:truncated.S:-DRELOC=R_AARCH64_TLSDESC_ADD_LO12
//#ExpectErrorWild:Relocation outside of bounds of section

// This one doesn't write anything itself, but it's relaxed by rewriting the instruction, so we
// don't relax it. Without relaxation, a static executable can't have a TLS descriptor.
//#Config:tlsdesc-call:base
//#Object:truncated.S:-DRELOC=R_AARCH64_TLSDESC_CALL
//#ExpectErrorWild:Cannot create dynamic TLSDESC relocation

//#Config:tlsie-adr-gottprel-page21:base
//#Object:truncated.S:-DRELOC=R_AARCH64_TLSIE_ADR_GOTTPREL_PAGE21
//#ExpectErrorWild:Relocation outside of bounds of section

//#Config:tlsie-ld64-gottprel-lo12-nc:base
//#Object:truncated.S:-DRELOC=R_AARCH64_TLSIE_LD64_GOTTPREL_LO12_NC
//#ExpectErrorWild:Relocation outside of bounds of section

// Reference the malformed section so that it isn't garbage collected.
.text
.globl _start
.type _start,%function
_start:
    bl truncated
    ret
