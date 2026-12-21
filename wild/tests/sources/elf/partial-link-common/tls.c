__thread int tls_common __attribute__((common));

int use_tls(void) { return ++tls_common; }
