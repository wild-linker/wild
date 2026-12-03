//#LinkerDriver:g++
// LLD does not fold .gcc_except_table sections under --icf=all.
//#ReferenceLinkers:
//#DiffEnabled:false
//#CompArgs:-fPIE -ffunction-sections -fdata-sections -O2 -fno-ipa-icf
//#LinkArgs:-pie -Wl,--icf=all -Wl,--eh-frame-hdr

#include <cstdint>

struct ErrA {};
struct ErrB {};

int which;

__attribute__((noinline)) static uintptr_t fn_addr(void* p) {
  void* volatile v = p;
  return reinterpret_cast<uintptr_t>(v);
}

__attribute__((noinline)) void do_throw() {
  if (which) {
    throw ErrB();
  }
  throw ErrA();
}

__attribute__((noinline)) int catch_a1() {
  try {
    do_throw();
  } catch (ErrA&) {
    return 1;
  }
  return 0;
}

__attribute__((noinline)) int catch_a2() {
  try {
    do_throw();
  } catch (ErrA&) {
    return 1;
  }
  return 0;
}

// Identical machine code to catch_a1 and catch_a2, differing only in LSDA catch type.
__attribute__((noinline)) int catch_b() {
  try {
    do_throw();
  } catch (ErrB&) {
    return 1;
  }
  return 0;
}

int main() {
  if (fn_addr(reinterpret_cast<void*>(catch_a1)) != fn_addr(reinterpret_cast<void*>(catch_a2))) {
    return 10;
  }
  if (fn_addr(reinterpret_cast<void*>(catch_a1)) == fn_addr(reinterpret_cast<void*>(catch_b))) {
    return 11;
  }
  which = 0;
  if (catch_a1() != 1 || catch_a2() != 1) {
    return 12;
  }
  which = 1;
  if (catch_b() != 1) {
    return 13;
  }
  return 42;
}
