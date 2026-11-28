ENTRY(_start)

text_start = SEGMENT_START("text", 0x10);
abs_text_start = ABSOLUTE(SEGMENT_START("text", 0x10));
rodata_start = SEGMENT_START("rodata", 0x11);
data_start = SEGMENT_START("data", 0x12);
bss_start = SEGMENT_START("bss", 0x13);
text_start_add = text_start + 0;
text_start_align = ALIGN(text_start, 16);

SECTIONS {
  . = 0x600000;
  .text : {
    local_text_start = SEGMENT_START("text", 0x10);
    *(.text .text.*)
  }
  mid_abs_text_start = ABSOLUTE(SEGMENT_START("text", 0x10));
  .rodata : { *(.rodata .rodata.*) }
  .data : { *(.data .data.*) }
  after_data_text_start = SEGMENT_START("text", 0x10);
  .bss : { *(.bss .bss.*) }
}

expr = (SEGMENT_START("text", 0x10) << 2) + rodata_start;
