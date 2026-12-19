.data

.globl values_v2, values_v3
.type values_v2,@object
.size values_v2,8
.type values_v3,@object
.size values_v3,16
values_v2:
values_v3:
  .quad 42, 2

.symver values_v2, values@V2, remove
.symver values_v3, values@V3, remove

.section .note.GNU-stack,"",@progbits
