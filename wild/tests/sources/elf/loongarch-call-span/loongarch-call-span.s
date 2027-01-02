/*
 * R_LARCH_CALL36 rewrites a pair of instructions (pcaddu18i + jirl), so needs 8 bytes. A malformed
 * object can place it where only 4 bytes remain. We used to panic in that case. We should report an
 * error instead.
//#AbstractConfig:base
//#Arch:loongarch64
//#CompArgs:-fno-pie
//#LinkArgs:-nostdlib -static
//#ReferenceLinkers:
//#RunEnabled:false
//#DiffEnabled:false

//#Config:complete-pair:base
//#Object:call.S:-DCOMPLETE=1

//#Config:truncated-pair:base
//#Object:call.S:-DCOMPLETE=0
//#ExpectErrorWild:Relocation outside of bounds of section
*/

.text
.globl _start
_start:
    # Reference the section with the relocation so that it isn't garbage collected.
    b call_test
