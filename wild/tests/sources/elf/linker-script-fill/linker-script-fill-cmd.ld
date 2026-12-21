SECTIONS {
    .fill1 : {
        FILL(0x90) /* comment */ ;
        *(.fill1.first)
        *(.fill1.second)
    }

    .fill2 : {
        FILL(0x11)
        *(.fill2.first)
        *(.fill2.middle)
        FILL(0x90)
        *(.fill2.second)
    }

    .fill3 : {
        FILL(0x90909090)
        *(.fill3.first)
        *(.fill3.second)
    }

    .fill4 : {
        FILL(0x11111111)
        *(.fill4.first)
        *(.fill4.second)
    } =0x0090
}
