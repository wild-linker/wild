  .globl archive_exported
archive_exported:
  .functype archive_exported () -> ()
  end_function

  .section .custom_section.my_custom_section,"",@
  .ascii "_archive"

  .section .custom_section.from_used_archive,"",@
  .ascii "used_payload"
