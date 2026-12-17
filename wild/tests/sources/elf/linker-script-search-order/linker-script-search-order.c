//#AbstractConfig:default
//#Arch:x86_64
//#CompArgs:-fno-pie
//#LinkerWorkingDirectory:$OUT_DIR
//#LinkArgs:-no-pie -e main
//#RunEnabled:false
//#ExpectSym:foo section=".selected"

// Follow LLD so INPUT searches the script directory first even with -T. BFD skips it unless on -L.
//#Config:explicit:default
//#ReferenceLinkers:lld
//#Object:as(foo.o),noadd:other.c
//#Object:as(libs/foo.o),noadd:other.c
//#Object:as(scripts/foo.o),noadd:selected.c
//#Copy:object.ld:scripts/input.ld
//#PostLinkArgs:-Llibs -Tscripts/input.ld

//#Config:implicit:default
//#Object:as(scripts/foo.o),noadd:selected.c
//#Object:as(libs/foo.o),noadd:other.c
//#Copy:object.ld:scripts/input.ld
//#PostLinkArgs:-Llibs scripts/input.ld

//#Config:implicit-cwd:default
//#Object:as(foo.o),noadd:selected.c
//#Object:as(libs/foo.o),noadd:other.c
//#Copy:object.ld:scripts/input.ld
//#PostLinkArgs:-Llibs scripts/input.ld

//#Config:library:default
//#Archive:as(libs/libfoo.a),noadd:selected.c
//#Archive:as(scripts/libfoo.a),noadd:other.c
//#Copy:library.ld:scripts/input.ld
//#PostLinkArgs:-Llibs scripts/input.ld

//#Config:exact:default
//#Object:as(libs/foo.o),noadd:selected.c
//#Object:as(scripts/foo.o),noadd:other.c
//#Object:as(foo.o),noadd:other.c
//#Copy:exact.ld:scripts/input.ld
//#PostLinkArgs:-Llibs scripts/input.ld

//#Config:library-missing:default
//#Archive:as(scripts/libfoo.a),noadd:selected.c
//#Copy:library.ld:scripts/input.ld
//#PostLinkArgs:scripts/input.ld
//#ExpectError:(Couldn't find library `foo`|cannot find -lfoo|unable to find library -lfoo)

int foo(void);

int main(void) { return foo(); }
