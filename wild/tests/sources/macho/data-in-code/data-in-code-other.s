// Entries from a second object, whose __text follows the first object's.
.text
.p2align 2
.globl _second_file
_second_file:
    b 1f
.data_region jt8
    .byte 0, 0, 0
.end_data_region
.p2align 2
1:
    ret
