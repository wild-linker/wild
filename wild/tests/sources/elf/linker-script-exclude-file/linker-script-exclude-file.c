//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-pie
//#LinkArgs:--gc-sections -no-pie -e main
//#RunEnabled:false
//#ExpectSection:.custom_out
//#ExpectSym:included_fn section=".custom_out"

//#AbstractConfig:default:base
//#ExpectSym:excluded_fn section=".custom_rest"

//#Config:plain:default
//#Object:linker-script-exclude-file-2.c
//#LinkerScript:linker-script-exclude-file.ld

//#Config:quoted:default
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(excluded file.o),noadd:linker-script-exclude-file-2.c
//#LinkerScript:quoted.ld

//#Config:path:default
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#Object:as(other/excluded.o),noadd:linker-script-exclude-file-3.c
//#LinkerScript:path.ld
//#ExpectSym:other_fn section=".custom_out"
//#ExpectSym:protected_fn section=".protected"
//#NoSym:other_protected_fn

// Like LLD, resolve inputs beside the absolute script, so relative patterns do not match.
//#Config:script-local-absolute:base
//#ReferenceLinkers:lld
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#Object:as(other/excluded.o),noadd:linker-script-exclude-file-3.c
//#LinkerScript:as(path.ld):path.ld
//#ExpectSym:other_fn section=".custom_out"
//#ExpectSym:excluded_fn section=".custom_out"
//#NoSym:protected_fn
//#NoSym:other_protected_fn

//#Config:searched-input:default
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#PostLinkArgs:-Lobjects
//#LinkerScript:searched-input.ld
//#ExpectSym:protected_fn section=".protected"

//#Config:searched-explicit-script:default
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#LinkerScript:as(objects/input.ld),noadd:searched-input.ld
//#PostLinkArgs:-Lobjects -Tobjects/input.ld
//#ExpectSym:protected_fn section=".protected"

// BFD doesn't search beside a -T script when the input isn't on the search path.
//#Config:explicit-script-fallback:default
//#ReferenceLinkers:lld
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#LinkerScript:as(objects/input.ld),noadd:searched-input.ld
//#PostLinkArgs:-Tobjects/input.ld
//#ExpectSym:protected_fn section=".protected"

// BFD checks the working directory first for -T scripts. LLD prefers the script directory.
//#Config:explicit-script-cwd:default
//#ReferenceLinkers:lld
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(excluded.o),noadd:linker-script-exclude-file-3.c
//#Object:as(objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#LinkerScript:as(objects/input.ld),noadd:searched-input.ld
//#PostLinkArgs:-Lobjects -Tobjects/input.ld
//#ExpectSym:protected_fn section=".protected"

//#Config:script-subdirectory:default
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#LinkerScript:as(objects/input.ld),noadd:searched-input.ld
//#PostLinkArgs:objects/input.ld
//#ExpectSym:protected_fn section=".protected"

//#Config:script-local:default
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#Object:as(other/excluded.o),noadd:linker-script-exclude-file-3.c
//#LinkerScript:as(path.ld),noadd:path.ld
//#PostLinkArgs:-Tpath.ld
//#ExpectSym:other_fn section=".custom_out"
//#ExpectSym:protected_fn section=".protected"
//#NoSym:other_protected_fn

//#Config:archive:default
//#LinkerScript:archive.ld
//#ExpectSym:other_fn section=".custom_out"
//#Archive:as(libs/excluded.a),template(--whole-archive $O --no-whole-archive):linker-script-exclude-file-2.c
//#Archive:as(libs/included.a),template(--whole-archive $O --no-whole-archive):linker-script-exclude-file-3.c

//#Config:searched-archive:default
//#LinkerWorkingDirectory:$OUT_DIR
//#LinkerScript:searched-archive.ld
//#Archive:as(libs/libexcluded.a),noadd:linker-script-exclude-file-2.c
//#PostLinkArgs:-Llibs --whole-archive -lexcluded --no-whole-archive
//#ExpectSym:protected_fn section=".protected"

//#Config:script-library:default
//#LinkerWorkingDirectory:$OUT_DIR
//#LinkerScript:searched-archive.ld
//#Archive:as(libs/libexcluded.a),noadd:linker-script-exclude-file-2.c
//#Copy:library-input.ld:libs/input.ld
//#PostLinkArgs:-Llibs --whole-archive libs/input.ld --no-whole-archive
//#ExpectSym:protected_fn section=".protected"

//#Config:searched-archive-exact:default
//#LinkerWorkingDirectory:$OUT_DIR
//#LinkerScript:searched-archive.ld
//#Archive:as(libs/libexcluded.a),noadd:linker-script-exclude-file-2.c
//#PostLinkArgs:-Llibs --whole-archive -l:libexcluded.a --no-whole-archive
//#ExpectSym:protected_fn section=".protected"

// Only the relative path in input.ld matches EXCLUDE_FILE, so the order matters.
//#AbstractConfig:duplicate:base
//#ReferenceLinkers:lld
//#LinkerWorkingDirectory:$OUT_DIR
//#LinkerScript:searched-archive.ld
//#Archive:as(libs/libexcluded.a),noadd:linker-script-exclude-file-2.c
//#Copy:duplicate-input.ld:input.ld

//#Config:script-first:duplicate
//#PostLinkArgs:-u excluded_fn input.ld $OUT_DIR/libs/libexcluded.a
//#ExpectSym:excluded_fn section=".custom_rest"
//#ExpectSym:protected_fn section=".protected"

//#Config:archive-first:duplicate
//#PostLinkArgs:-u excluded_fn $OUT_DIR/libs/libexcluded.a input.ld
//#ExpectSym:excluded_fn section=".custom_out"
//#NoSym:protected_fn

//#Config:thin-archive:default
//#ThinArchive:template(--whole-archive $O --no-whole-archive):linker-script-exclude-file-2.c
//#LinkerScript:thin-archive.ld

//#Config:thin-archive-path:default
// Follow BFD and the paths reported by both ar t and llvm-ar t. LLD matches the member name stored
// in the thin archive instead.
//#ReferenceLinkers:bfd
//#ThinArchive:template(--whole-archive $O --no-whole-archive):linker-script-exclude-file-2.c
//#LinkerScript:thin-archive-path.ld

// Follow BFD for bare archive names and empty archive/member patterns.
//#Config:whole-archive:default
//#ReferenceLinkers:bfd
//#Object:linker-script-exclude-file-3.c
//#ExpectSym:other_fn section=".custom_out"
//#ExpectSym:other_protected_fn section=".protected"
//#Archive:template(--whole-archive $O --no-whole-archive):linker-script-exclude-file-2.c
//#LinkerScript:whole-archive.ld
//#ExpectSym:protected_fn section=".protected"

//#AbstractConfig:chroot
//#CompArgs:-fno-pie
//#Arch:x86_64
// LLD checks unrooted library search paths before opening inputs.
//#ReferenceLinkers:
//#AutoAddObjects:false
//#RunEnabled:false
//#Mode:static
//#LinkerWorkingDirectory:$OUT_DIR
//#Archive:as(root/libs/libexcluded.a),noadd:linker-script-exclude-file-2.c
//#Copy:chroot.ld:root/script.ld
//#LinkArgs:--chroot root -Troot/script.ld -e excluded_fn --whole-archive
//#ExpectSym:excluded_fn section=".custom_rest"
//#ExpectSym:protected_fn section=".protected"

//#Config:chroot-direct:chroot
//#ReferenceLinkers:lld
//#PostLinkArgs:/libs/libexcluded.a

//#Config:chroot-searched:chroot
//#PostLinkArgs:-L/libs -lexcluded

//#Config:chroot-exact:chroot
//#PostLinkArgs:-L/libs -l:libexcluded.a

//#Config:chroot-absolute-root:chroot
//#PostLinkArgs:--chroot $OUT_DIR/root -L/libs -lexcluded

//#Config:chroot-searched-input:chroot
//#Object:as(root/objects/excluded.o),noadd:linker-script-exclude-file-2.c
//#Copy:chroot-input.ld:root/input.ld
//#PostLinkArgs:-L/objects root/input.ld

__attribute__((section(".custom_in"))) int included_fn(void) { return 1; }

int main(void) { return 0; }
