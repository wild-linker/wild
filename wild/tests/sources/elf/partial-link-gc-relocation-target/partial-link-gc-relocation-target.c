// This can't be a run test using `//#Relocatable:`. The harness always appends `-r` after the
// configured arguments, and Wild's `-r` turns off `--gc-sections` if that came earlier, so Wild
// wouldn't be garbage collecting in the intermediate link and the test would pass regardless.

//#AbstractConfig:base
//#ReferenceLinkers:bfd,lld
//#CompArgs:-fPIE -ffunction-sections -fdata-sections
//#Object:partial-link-gc-relocation-target-left.c
//#Object:partial-link-gc-relocation-target-right.c
//#RunEnabled:false
// We don't write .eh_frame or debug info when garbage collecting with -r, so there's no point in
// diffing against the other linkers.
//#DiffEnabled:false
//#ExpectSym:feature_value
//#ExpectSym:feature_leaf
//#ExpectSym:feature_data
//#ExpectSection:.text.feature_value
//#ExpectSection:.text.feature_leaf
//#ExpectSection:.text.local_helper
//#ExpectSection:.data.feature_data
//#ExpectSection:.rela.text.feature_value
//#NoSym:dead_feature
//#NoSym:dead_data
//#NoSection:.text.dead_feature
//#NoSection:.data.dead_data

//#Config:default:base
//#LinkArgs:-r --gc-sections -u feature_value

// With --discard-locals, we additionally flag the symbols that relocations refer to, so that they
// aren't discarded. That must not stop us from loading the sections that those symbols are in. In
// particular, `feature_value` refers to `local_helper`, which is local to the object that also
// defines `feature_value`.
//#Config:discard-locals:base
//#LinkArgs:-r --gc-sections --discard-locals -u feature_value

int feature_value(void);

void _start(void) { feature_value(); }
