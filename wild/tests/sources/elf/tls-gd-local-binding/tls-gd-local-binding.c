//#AbstractConfig:default
//#Arch:x86_64,riscv64
//#RequiresGlibc:true
//#LinkerDriver:gcc
//#CompSoArgs:-fPIC -ftls-model=global-dynamic
//#LinkArgs:-Wl,-z,now -pie
//#Shared:tls-gd-local-binding-lib.c
//#ReferenceLinkers:bfd,lld
//#DiffIgnore:.dynamic.DT_NEEDED
//#DiffIgnore:.dynamic.DT_RELA*
//#DiffIgnore:section.rodata

//#Config:protected:default
//#CompSoArgs:-DPROTECTED=1
//#CompArgs:-fPIE

//#Config:symbolic:default
//#LinkSoArgs:-Wl,-Bsymbolic
//#DiffIgnore:.dynamic.DT_FLAGS.SYMBOLIC
//#CompArgs:-fPIE

//#Config:protected-loongarch64:protected
//#Arch:loongarch64
//#CompSoArgs:-mtls-dialect=trad

//#Config:symbolic-loongarch64:symbolic
//#Arch:loongarch64
//#CompSoArgs:-mtls-dialect=trad

// LLD doesn't support traditional AArch64 TLSGD relocations.
//#Config:protected-aarch64:protected
//#Arch:aarch64
//#CompSoArgs:-mtls-dialect=trad
//#ReferenceLinkers:bfd

//#Config:symbolic-aarch64:symbolic
//#Arch:aarch64
//#CompSoArgs:-mtls-dialect=trad
//#ReferenceLinkers:bfd
//#DiffIgnore:.dynamic.DT_SYMBOLIC

// GNU ld keeps symbolic TLSDESC relocations under -Bsymbolic instead of binding them locally.
//#AbstractConfig:symbolic-desc:symbolic
//#CompArgs:-DINTERPOSE
//#LinkArgs:-rdynamic
//#ExpectDynSym:second
//#ReferenceLinkers:lld

//#Config:symbolic-desc-x86_64:symbolic-desc
//#Arch:x86_64
//#CompSoArgs:-mtls-dialect=gnu2

//#Config:symbolic-desc-aarch64:symbolic-desc
//#Arch:aarch64
//#CompSoArgs:-mtls-dialect=desc

#ifdef INTERPOSE
// The DSO must use its own second, including its nonzero TLS offset.
__thread int second = 99;
#endif

int entry(void);

int main(void) { return entry(); }
