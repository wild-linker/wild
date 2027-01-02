.section .idata$2,"dr"
.globl _head_libfoo_a
_head_libfoo_a:
.rva idata4
.long 0
.long 0
.rva __lib64_foo_a_iname
.rva idata5

.section .idata$3,"dr"
.fill 4, 1, 0xff

.section .idata$4,"dr"
idata4:
.section .idata$5,"dr"
idata5:
