.abiversion 2
.text

# Exercises _savegpr0_14 and _restgpr0_14: saves r14..r31 + LR, clobbers r14..r31, then restores
# them and returns via _restgpr0_14.
.globl exercise_gpr0_all
.type exercise_gpr0_all, @function
exercise_gpr0_all:
  mflr 0
  bl _savegpr0_14
  stdu 1, -208(1)
  li 14, 0
  li 29, 0
  li 30, 0
  li 31, 0
  addi 1, 1, 208
  b _restgpr0_14
.size exercise_gpr0_all, .-exercise_gpr0_all

# Exercises _savegpr0_30 and _restgpr0_30 (separate 30/31 restore block).
.globl exercise_gpr0_30
.type exercise_gpr0_30, @function
exercise_gpr0_30:
  mflr 0
  bl _savegpr0_30
  stdu 1, -64(1)
  li 30, 0
  li 31, 0
  addi 1, 1, 64
  b _restgpr0_30
.size exercise_gpr0_30, .-exercise_gpr0_30

# Exercises _savegpr0_31 and _restgpr0_31.
.globl exercise_gpr0_31
.type exercise_gpr0_31, @function
exercise_gpr0_31:
  mflr 0
  bl _savegpr0_31
  stdu 1, -64(1)
  li 31, 0
  addi 1, 1, 64
  b _restgpr0_31
.size exercise_gpr0_31, .-exercise_gpr0_31

# Exercises _savegpr1_14 and _restgpr1_14 using r12 as the save-area pointer.
.globl exercise_gpr1_all
.type exercise_gpr1_all, @function
exercise_gpr1_all:
  mflr 0
  std 0, 16(1)
  mr 12, 1
  bl _savegpr1_14
  stdu 1, -208(1)
  li 14, 0
  li 31, 0
  addi 1, 1, 208
  mr 12, 1
  bl _restgpr1_14
  ld 0, 16(1)
  mtlr 0
  blr
.size exercise_gpr1_all, .-exercise_gpr1_all

# Exercises _savefpr_14 and _restfpr_14.
.globl exercise_fpr_all
.type exercise_fpr_all, @function
exercise_fpr_all:
  mflr 0
  bl _savefpr_14
  stdu 1, -208(1)
  xxlxor 14, 14, 14
  xxlxor 31, 31, 31
  addi 1, 1, 208
  b _restfpr_14
.size exercise_fpr_all, .-exercise_fpr_all

# Exercises _savefpr_30 and _restfpr_30.
.globl exercise_fpr_30
.type exercise_fpr_30, @function
exercise_fpr_30:
  mflr 0
  bl _savefpr_30
  stdu 1, -64(1)
  xxlxor 30, 30, 30
  xxlxor 31, 31, 31
  addi 1, 1, 64
  b _restfpr_30
.size exercise_fpr_30, .-exercise_fpr_30

# Exercises _savefpr_31 and _restfpr_31.
.globl exercise_fpr_31
.type exercise_fpr_31, @function
exercise_fpr_31:
  mflr 0
  bl _savefpr_31
  stdu 1, -64(1)
  xxlxor 31, 31, 31
  addi 1, 1, 64
  b _restfpr_31
.size exercise_fpr_31, .-exercise_fpr_31

.section .note.GNU-stack,"",@progbits
