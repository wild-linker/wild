//#Object:runtime.c
//#ReferenceLinkers:
//#Archive:as(libfoo.a):s0.s,h.s,t.s
//#ExpectSectionBytes:.idata=0x0000000000000000000000000000000000000000 20..40
//#ExpectSectionBytes:.idata=0xffffffff 40..44
//#ExpectSym:idata4 section=".idata",offset-in-section=44

__declspec(dllimport) int IsDebuggerPresent(void);

int main() {
  IsDebuggerPresent();
  return 42;
}
