//#AbstractConfig:default
//#Arch:ppc64le
//#Compiler:clang
//#LinkerDriver:gcc
// LLD does not synthesize _savefpr_* / _restfpr_*.
//#ReferenceLinkers:bfd
//#LinkArgs:-Wl,-z,now

//#Config:pie:default
//#LinkArgs:-pie

//#Config:static:default
//#LinkArgs:-static

//#Config:shared:default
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

.abiversion 2
.text

// Use distinct values on each call so stale stack slots cannot mask a missing save.
.macro check target, id
  .irp reg, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    li \reg, 100 * \id + \reg
    mtvsrd \reg, \reg
  .endr
  bl \target
  li 3, \id
  .irp reg, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    cmpdi \reg, 100 * \id + \reg
    bne .Lreturn
    mfvsrd 4, \reg
    cmpdi 4, 100 * \id + \reg
    bne .Lreturn
  .endr
.endm

.globl main
.type main, @function
main:
  mflr 0
  std 0, 16(1)
  stdu 1, -320(1)
  .irp reg, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    std \reg, 32 + 8 * (\reg - 14)(1)
    stfd \reg, 176 + 8 * (\reg - 14)(1)
  .endr

  check .Lgpr0_14, 1
  check .Lgpr0_30, 2
  check .Lgpr0_31, 3
  check .Lgpr1_14, 4
  check .Lfpr_14, 5
  check .Lfpr_30, 6
  check .Lfpr_31, 7
  li 3, 42
.Lreturn:
  .irp reg, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    ld \reg, 32 + 8 * (\reg - 14)(1)
    lfd \reg, 176 + 8 * (\reg - 14)(1)
  .endr
  addi 1, 1, 320
  ld 0, 16(1)
  mtlr 0
  blr
.size main, .-main

.macro exercise kind, first
.L\kind\()_\first:
  mflr 0
  bl _save\kind\()_\first
  .irp reg, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    .if \reg >= \first
      .ifc \kind, fpr
        xxlxor \reg, \reg, \reg
      .else
        li \reg, 0
      .endif
    .endif
  .endr
  b _rest\kind\()_\first
.endm

exercise gpr0, 14
exercise gpr0, 30
exercise gpr0, 31
exercise fpr, 14
exercise fpr, 30
exercise fpr, 31

.Lgpr1_14:
  mflr 0
  std 0, 16(1)
  stdu 1, -176(1)
  addi 12, 1, 176
  bl _savegpr1_14
  .irp reg, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    li \reg, 0
  .endr
  addi 12, 1, 176
  bl _restgpr1_14
  addi 1, 1, 176
  ld 0, 16(1)
  mtlr 0
  blr

.section .note.GNU-stack,"",@progbits
