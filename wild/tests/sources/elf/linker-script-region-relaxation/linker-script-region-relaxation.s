.option relax

.section .text,"ax",@progbits
.global _start
.type _start, @function
_start:
    call relax_target
    call relax_target
    call relax_target
    call relax_target

.type relax_target, @function
relax_target:
    ret

.section .data,"aw",@progbits
.global relax_data
.type relax_data, @object
relax_data:
    .word 1
.size relax_data, 4
