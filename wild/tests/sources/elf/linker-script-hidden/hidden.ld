HIDDEN(top_hidden = 0x42);
from_script = 1;
HIDDEN(from_script = 0x43);
HIDDEN(from_script_rev = 0x45);
from_script_rev = 0x46;
HIDDEN(from_object = 0x44);
HIDDEN(from_weak_object = 0x47);
PROVIDE(public_data = 0x49);
PROVIDE_HIDDEN(unused_provide = 0x42);
SECTIONS {
  .data : {
    HIDDEN(data_start = .);
    *(.data .data.*)
    HIDDEN(inner_abs = ABSOLUTE(0x30));
  }
  HIDDEN(data_end = .);
  plain_object = 0x48;
  . = ALIGN(16);
  aligned = .;
  HIDDEN(aligned_hidden = .);
  .other : {
    HIDDEN(section_object = .);
    *(.other)
  }
}
