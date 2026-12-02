  .globl archive_unused
archive_unused:
  .functype archive_unused () -> ()
  end_function

  .section .custom_section.from_unused_archive,"",@
  .ascii "unused_payload"
