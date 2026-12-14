INPUT(objects/excluded.o other/excluded.o)

SECTIONS {
  .text : { *(.text*) }
  .custom_out : {
    KEEP(*(EXCLUDE_FILE(objects/excluded.o) .custom_in))
  }
  .custom_rest : {
    KEEP(*(.custom_in))
  }
  /DISCARD/ : { *(EXCLUDE_FILE(objects/excluded.o) .discard_in) }
  .protected : { KEEP(*(.discard_in)) }
}
