// A symbol defined as thread-local in one object and as a (common)non-TLS variable in another
// can't be merged. error like GNU ld and lld, rather than silently picking one
// definition and having code disagree about whether the variable is per-thread.

//#AbstractConfig:base
//#CompArgs:-fPIE
//#LinkArgs:-pie
//#ExpectErrorWild:sig, TLS definition in .*tls\.c\.o mismatches non-TLS definition in .*common\.c\.o

//#Config:tls-first:base
//#Object:tls.c
//#Object:common.c:-fcommon

//#Config:common-first:base
//#Object:common.c:-fcommon
//#Object:tls.c

int tls_set_and_read(void);
int regular_read(void);

int main(void) { return tls_set_and_read() + regular_read(); }
