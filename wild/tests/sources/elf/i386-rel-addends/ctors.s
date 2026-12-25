.text
first:
    ret
second:
    ret

.section .ctors,"aw"
    .long first
    .long second
