//#AbstractConfig:base
//#Arch:x86_64
//#Cross:false
//#TestRunningOutput:true
//#LinkerDriver:gcc
//#CompArgs:-fPIE
//#LinkArgs:-pie -Wl,--build-id=none

//#Config:mmap:base
//#WildExtraLinkArgs:-Wl,--mmap-output-file

//#Config:buffered:base
//#WildExtraLinkArgs:-Wl,--no-mmap-output-file

//#Config:replace-mmap:mmap
//#WildExtraLinkArgs:-Wl,--no-update-in-place,--mmap-output-file

//#Config:replace-buffered:buffered
//#WildExtraLinkArgs:-Wl,--no-update-in-place,--no-mmap-output-file

#include <unistd.h>

int main(int argc, char** argv) {
  if (argc > 1) {
    char byte;
    if (read(STDIN_FILENO, &byte, 1) != 0) {
      return 1;
    }
  }
  return 42;
}
