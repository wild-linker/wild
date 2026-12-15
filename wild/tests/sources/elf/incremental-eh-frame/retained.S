.text
.type retained,@function
retained:
#ifndef NO_FRAMES
.cfi_startproc
.cfi_personality 0x1b, expected_frames
#endif
    ret
#ifndef NO_FRAMES
.cfi_endproc
#endif
.size retained, .-retained
.section .note.GNU-stack,"",@progbits
