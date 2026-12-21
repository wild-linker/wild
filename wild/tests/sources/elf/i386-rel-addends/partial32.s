// The first object's four bytes of .text push the section addend past INT32_MAX.
.text
    ret

.data
    .long .text+0x7fffffff
