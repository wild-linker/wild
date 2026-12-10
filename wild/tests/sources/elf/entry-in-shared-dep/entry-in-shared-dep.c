//#AbstractConfig:default
//#Shared:libstart.c
//#CompArgs:-fPIC
//#CompSoArgs:-fPIC
//#RunEnabled:false
//#Variant:0
//#Mode:dynamic
//#ExpectEntry:0
//#DiffIgnore:.dynamic.DT_NEEDED
//#DiffIgnore:.dynamic.DT_RELA*

//#Config:dso:default
//#LinkArgs:-shared

//#Config:dso-ifunc:default
//#LinkArgs:-shared
//#RequiresGlibc:true
//#Variant:1

//#Config:pie:default
//#PostLinkArgs:-pie
// LLD allows that silently
//#ReferenceLinkers:bfd
//#ExpectWarning:cannot find entry symbol `?_start`?.* not setting
//#SkipArch:ppc64le
//#DiffIgnore:section.got

int foo(void) {}
