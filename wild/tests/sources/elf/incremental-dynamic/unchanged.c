__thread int tls_value = 1;
__thread int tls_zero;
int shared_value(void);

int unchanged(void) { return tls_value + tls_zero + shared_value(); }
