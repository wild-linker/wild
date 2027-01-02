// cblas_ddot is in libBLAS, which vecLib reexports. Accelerate reexports vecLib. Both are in
// Accelerate.tbd.
double cblas_ddot(int n, const double* x, int x_inc, const double* y, int y_inc);

int main(void) {
  const double x[] = {1.0, 2.0, 3.0};
  const double y[] = {4.0, 5.0, 6.0};
  return cblas_ddot(3, x, 1, y, 1) == 32.0 ? 42 : 1;
}
