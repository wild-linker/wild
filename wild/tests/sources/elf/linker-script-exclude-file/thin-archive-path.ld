SECTIONS {
  . = 0x10000;
  .text : { *(.text*) }
  .custom_out : { KEEP(*(EXCLUDE_FILE(*.a:*/linker-script-exclude-file-2.c.o) .custom_in)) }
  .custom_rest : { KEEP(*(.custom_in)) }
}
