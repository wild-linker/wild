.section .text
.global got32_abs_test
got32_abs_test:
    .byte 0x0f, 0xaf, 0x05    # imul disp32, %eax
.Lgot32_abs:
    .long 0

    .byte 0x0f, 0xaf, 0x05    # imul disp32, %eax
.Lgot32x_abs:
    .long 0

.reloc .Lgot32_abs, R_386_GOT32, target
.reloc .Lgot32x_abs, R_386_GOT32X, target
