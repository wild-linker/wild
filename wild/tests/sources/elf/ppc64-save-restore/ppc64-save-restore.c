//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#Object:helpers.s
// LLD does not synthesize `_savefpr_*` / `_restfpr_*`.
//#ReferenceLinkers:bfd
//#LinkArgs:-Wl,-z,now

//#Config:pie:default
//#CompArgs:-fPIE -O2
//#LinkArgs:-pie

//#Config:static:default
//#CompArgs:-fPIE -O2
//#LinkArgs:-static

//#Config:shared:default
//#CompArgs:-fPIC -O2
//#LinkArgs:-shared
//#RunEnabled:false
//#NoDynSym:_savegpr0_14
//#NoDynSym:_restgpr0_14
//#NoDynSym:_restgpr0_30
//#NoDynSym:_restgpr0_31
//#NoDynSym:_savegpr1_14
//#NoDynSym:_restgpr1_14
//#NoDynSym:_savefpr_14
//#NoDynSym:_restfpr_14
//#NoDynSym:_restfpr_30
//#NoDynSym:_restfpr_31

extern void exercise_gpr0_all(void);
extern void exercise_gpr0_30(void);
extern void exercise_gpr0_31(void);
extern void exercise_gpr1_all(void);
extern void exercise_fpr_all(void);
extern void exercise_fpr_30(void);
extern void exercise_fpr_31(void);

__attribute__((noinline)) int check_preserved(long a, long b, double x, double y) {
  exercise_gpr0_all();
  exercise_gpr0_30();
  exercise_gpr0_31();
  exercise_gpr1_all();
  exercise_fpr_all();
  exercise_fpr_30();
  exercise_fpr_31();
  return (int)(a + b + (long)x + (long)y);
}

int main(void) { return check_preserved(10, 12, 9.0, 11.0); }
