// An undefined symbol that is referenced both strongly and weakly must be written as global,
// whichever reference comes last. Otherwise a later link would accept the symbol being missing.

//#AbstractConfig:default
//#RunEnabled:false
//#DiffEnabled:false
//#CompArgs:-fPIC

//#Config:relocatable-strong-first:default
//#Object:strong.c
//#Object:weak.c
//#LinkArgs:-r
//#ExpectSym:missing binding=global

//#Config:relocatable-weak-first:default
//#Object:weak.c
//#Object:strong.c
//#LinkArgs:-r
//#ExpectSym:missing binding=global

//#Config:relocatable-weak-only:default
//#Object:weak.c
//#LinkArgs:-r
//#ExpectSym:missing binding=weak

//#Config:shared-strong-first:default
//#Object:strong.c
//#Object:weak.c
//#LinkArgs:-shared
//#ExpectDynSym:missing binding=global

//#Config:shared-weak-only:default
//#Object:weak.c
//#LinkArgs:-shared
//#ExpectDynSym:missing binding=weak
