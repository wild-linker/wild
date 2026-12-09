// With `-r --gc-sections`, everything that a kept section refers to via a relocation must be kept
// too, and the relocations themselves must be written to the output. We used to garbage collect the
// relocation's target, and also to leave out the relocation section of the section that referred
// to it. The result was a relocatable object that linked without any error, but with a call that
// went nowhere.
//
// `feature_value` is kept by `-u`. It refers to a function and a data object that are defined in
// another input file, and to a static function in its own file, each of which is in its own
// section. `dead_feature` and `dead_data` aren't referenced and so should be collected.
//
// This can't be a run test using `//#Relocatable:`. The harness always appends `-r` after the
// configured arguments, and Wild's `-r` turns off `--gc-sections` if that came earlier, so Wild
// wouldn't be garbage collecting in the intermediate link and the test would pass regardless.

//#Config:default
//#ReferenceLinkers:bfd,lld
//#CompArgs:-fPIE -ffunction-sections -fdata-sections
//#Object:partial-link-gc-relocation-target-left.c
//#Object:partial-link-gc-relocation-target-right.c
//#RunEnabled:false
// We don't write .eh_frame or debug info when garbage collecting with -r, so there's no point in
// diffing against the other linkers.
//#DiffEnabled:false
//#LinkArgs:-r --gc-sections -u feature_value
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

int feature_value(void);

void _start(void) { feature_value(); }
