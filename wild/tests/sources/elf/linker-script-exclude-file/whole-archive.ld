SECTIONS {
  . = 0x10000;
  .text : { *(.text*) }
  .custom_out : {
    KEEP(*(EXCLUDE_FILE(*linker-script-exclude-file-2.a) .custom_in))
  }
  .custom_rest : { KEEP(*(.custom_in)) }
  /DISCARD/ : {
    *(EXCLUDE_FILE(*linker-script-exclude-file-2.a: :*linker-script-exclude-file-3.c.o) .discard_in)
  }
  .protected : { KEEP(*(.discard_in)) }
}
