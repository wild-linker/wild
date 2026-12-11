_Thread_local int sig = 7;

int tls_set_and_read(void) {
  sig = 11;
  return sig;
}
