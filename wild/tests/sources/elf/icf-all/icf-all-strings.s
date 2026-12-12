.section .rodata.icf_str1,"aMS",@progbits,1
.balign 1
.globl icf_str_shared_1
.hidden icf_str_shared_1
icf_str_shared_1:
  .asciz "shared icf literal"

.section .rodata.icf_str2,"aMS",@progbits,1
.balign 1
.globl icf_str_shared_2
.hidden icf_str_shared_2
icf_str_shared_2:
  .asciz "shared icf literal"

.section .rodata.icf_str3,"aMS",@progbits,1
.balign 1
.globl icf_str_other_2
.hidden icf_str_other_2
icf_str_other_2:
  .asciz "different icf literal"
