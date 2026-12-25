SECTIONS {
  . = 0x10000;
  .custom_out : { KEEP(*(EXCLUDE_FILE(/libs/libexcluded.a:* /objects/excluded.o) .custom_in)) }
  .custom_rest : { KEEP(*(.custom_in)) }
  /DISCARD/ : { *(EXCLUDE_FILE(/libs/libexcluded.a:* /objects/excluded.o) .discard_in) }
  .protected : { KEEP(*(.discard_in)) }
}
