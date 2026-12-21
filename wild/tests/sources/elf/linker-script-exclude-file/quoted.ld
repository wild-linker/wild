INPUT("excluded file.o")

SECTIONS {
  .text : { *(.text*) }
  .custom_out : {
    KEEP(*(EXCLUDE_FILE("excluded file.o") .custom_in))
  }
  .custom_rest : {
    KEEP(*(.custom_in))
  }
}
