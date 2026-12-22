/*
 * An R_RISCV_ALIGN relocation claims that there are `addend` bytes of padding at its offset. A
 * malformed object could claim more than the section has room for. We used to panic when applying
 * such a relocation. We should report an error instead.
 *
 * The section in `align.S` is 12 bytes: a 4-byte instruction followed by 8 bytes of padding, with
 * the relocation at offset 4. So 8 is the largest addend that fits.
//#AbstractConfig:base
//#Arch:riscv64
//#CompArgs:-fno-pie
//#LinkArgs:-nostdlib -static
//#ReferenceLinkers:
//#RunEnabled:false
//#DiffEnabled:false

 * The padding exactly fills the rest of the section, so this is fine.
//#Config:exact-fit:base
//#Object:align.S:-DADDEND=8

//#Config:one-byte-too-many:base
//#Object:align.S:-DADDEND=9
//#ExpectErrorWild:Alignment relocation at offset 0x4 claims 9 bytes of padding

//#Config:large-addend:base
//#Object:align.S:-DADDEND=76
//#ExpectErrorWild:Alignment relocation at offset 0x4 claims 76 bytes of padding

 * A negative addend is huge when interpreted as an unsigned number.
//#Config:negative-addend:base
//#Object:align.S:-DADDEND=-1
//#ExpectErrorWild:Alignment relocation at offset 0x4 claims 18446744073709551615 bytes of padding
*/

.text
.globl _start
_start:
    # Reference the section with the relocation so that it isn't garbage collected.
    jal x0, align_test
