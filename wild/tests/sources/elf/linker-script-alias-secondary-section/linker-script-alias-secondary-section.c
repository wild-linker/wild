//#CompArgs:-fPIC
//#LinkArgs:-shared
//#RunEnabled:false
//#LinkerScript:alias-secondary.ld
//#ExpectSym:alias_primary type=object,section=".bar"
//#ExpectSym:alias_secondary type=object,section=".bar"
//#ExpectSym:alias_chain type=object,section=".bar"
//#ExpectSym:alias_provide type=object,section=".bar"

int target_primary __attribute__((used, section(".data.foo"))) = 1;

int target_secondary __attribute__((used, section(".data.baz"))) = 2;

extern char alias_provide[];

char get(void) { return alias_provide[0]; }
