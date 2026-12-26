.section .text.call_test,"ax",@progbits
.globl call_test
call_test:
    .reloc ., R_LARCH_CALL36, target
    .word 0x1e000001
#if COMPLETE
    .word 0x4c000021
#endif

.section .text.target,"ax",@progbits
target:
    .word 0x4c000020
