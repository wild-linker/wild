//#AbstractConfig:base
//#RequiresLlvmLto:true
//#CompArgs:-flto -O2
//#Object:native.c:-fno-lto

//#Config:full:base
//#Object:answer.c

//#Config:thin:full
//#CompArgs:-flto=thin

//#Config:archive:base
//#Archive:answer.c,unused.c

//#Config:thin-archive:base
//#CompArgs:-flto=thin
//#ThinArchive:answer.c,unused.c

//#Config:opt0:full
//#LinkArgs:--lto-O0 --thinlto-jobs=1

//#Config:cache:thin
//#LinkArgs:--thinlto-cache-dir=$OUT_DIR/cache --thinlto-cache-policy=cache_size_files=100 --thinlto-jobs=1

//#Config:mixed:full
//#Object:unused.c:-flto=thin

//#Config:export:full
//#Object:retained.c
//#LinkArgs:--export=retained
//#ExpectSym:retained

//#Config:export-thin:export
//#CompArgs:-flto=thin

//#Config:export-dynamic:full
//#CompArgs:-fvisibility=default
//#Object:retained.c
//#LinkArgs:--export-dynamic
//#ExpectSym:answer
//#ExpectSym:retained

//#Config:export-all:full
//#Object:retained.c
//#LinkArgs:--export-all
//#ExpectSym:answer
//#ExpectSym:retained

//#Config:bad-opt:full
//#ReferenceLinkers:
//#LinkArgs:--lto-O=9
//#ExpectError:LTO optimization level must be between 0 and 3

int answer(void);
int native(void);

void _start(void) {
  if (answer() + native() != 42) {
    __builtin_trap();
  }
}
