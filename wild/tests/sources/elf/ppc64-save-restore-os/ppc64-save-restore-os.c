// Verifies that Wild synthesizes the ELFv2 out-of-line GPR save/restore helpers
// (`_savegpr0_*` / `_restgpr0_*`) that GCC emits calls to under `-Os` when a
// function preserves many callee-saved registers across calls.

//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#CompArgs:-Os -fPIE
//#LinkArgs:-Wl,-z,now

//#Config:pie:default
//#LinkArgs:-pie

//#Config:static:default
//#LinkArgs:-static

__attribute__((noinline)) long sink(long a, long b, long c, long d) { return a ^ b ^ c ^ d; }

__attribute__((noinline)) long spill_gprs(long base) {
  long v0 = base + 1;
  long v1 = base + 2;
  long v2 = base + 3;
  long v3 = base + 4;
  long v4 = base + 5;
  long v5 = base + 6;
  long v6 = base + 7;
  long v7 = base + 8;
  long v8 = base + 9;
  long v9 = base + 10;
  long v10 = base + 11;
  long v11 = base + 12;
  long r = sink(v0, v1, v2, v3) ^ sink(v4, v5, v6, v7) ^ sink(v8, v9, v10, v11);
  return (v0 + v1 + v2 + v3 + v4 + v5 + v6 + v7 + v8 + v9 + v10 + v11) - r + r;
}

int main(void) {
  // sum(1..=12) = 78. 78 - 36 = 42.
  return (int)(spill_gprs(0) - 36);
}
