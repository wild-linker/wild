HIDDEN(top_hidden = 0x42);
PROVIDE_HIDDEN(unused_provide = 0x42);
SECTIONS {
  .data : {
    HIDDEN(data_start = .);
    *(.data .data.*)
    HIDDEN(inner_abs = ABSOLUTE(0x30));
  }
  HIDDEN(data_end = .);
}
