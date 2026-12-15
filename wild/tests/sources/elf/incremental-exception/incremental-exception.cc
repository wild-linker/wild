// Note, this test uses --wild-incremental-batch as a way to invoke incremental linking when using a
// linker driver. This isn't ideal, since it only tests the end state. TODO: Replace this when we
// have some other way to do incremental linking when using a linker driver.

//#AbstractConfig:base
//#Arch:x86_64
//#LinkerDriver:g++
//#CompArgs:-fPIE -ffunction-sections -fcf-protection=none
//#LinkArgs:-pie -fno-use-linker-plugin -Wl,--strip-all,--no-gc-sections,--build-id=none
//#Object:retained.cc
//#Object:as(grow.o),noadd:grow.cc
//#Object:as(small.o),noadd:small.cc
//#DiffEnabled:false

//#Config:grow:base
//#Object:as(original.o):provider.cc
//#WildExtraLinkArgs:-Wl,--wild-incremental-batch=$OUT_DIR/original.o=$OUT_DIR/grow.o

//#Config:shrink:base
//#Object:as(original.o):provider.cc:-DEXTRA=2
//#WildExtraLinkArgs:-Wl,--wild-incremental-batch=$OUT_DIR/original.o=$OUT_DIR/small.o

//#Config:reuse:grow
//#WildExtraLinkArgs:-Wl,--wild-incremental-batch=$OUT_DIR/original.o=$OUT_DIR/grow.o,--wild-incremental-batch=$OUT_DIR/grow.o=$OUT_DIR/small.o,--wild-incremental-batch=$OUT_DIR/small.o=$OUT_DIR/grow.o

//#Config:fixed:reuse
//#LinkArgs:-no-pie

//#Config:absolute-personality:reuse
// musl cannot relocate read-only pointers in a PIE loaded by the kernel.
//#RequiresGlibc:true
// LLD 22 leaves the absolute personality address unrelocated in PIE output.
//#ReferenceLinkers:bfd
//#CompArgs:-DABS_PERSONALITY
//#Object:bridge.S
//#LinkArgs:-Wl,-z,notext

//#Config:linear:reuse
//#RequiresGlibc:true
//#CompArgs:-DREGISTER_FRAMES
//#LinkArgs:-Wl,--no-eh-frame-hdr

#ifdef REGISTER_FRAMES
#include <elf.h>
#include <fcntl.h>
#include <link.h>
#include <string.h>
#include <unistd.h>

extern "C" void __register_frame(const void*);

static int executable_base(dl_phdr_info* info, size_t, void* result) {
  if (!info->dlpi_name[0]) {
    *(uintptr_t*)result = info->dlpi_addr;
    return 1;
  }
  return 0;
}

static bool register_frames() {
  int fd = open("/proc/self/exe", O_RDONLY);
  Elf64_Ehdr elf;
  Elf64_Shdr strings;
  if (fd < 0 || pread(fd, &elf, sizeof(elf), 0) != sizeof(elf) ||
      pread(fd, &strings, sizeof(strings), elf.e_shoff + elf.e_shstrndx * sizeof(strings)) !=
          sizeof(strings)) {
    return false;
  }

  uintptr_t base = 0;
  dl_iterate_phdr(executable_base, &base);

  for (unsigned i = 0; i < elf.e_shnum; ++i) {
    Elf64_Shdr section;
    char name[16];
    if (pread(fd, &section, sizeof(section), elf.e_shoff + i * sizeof(section)) !=
            sizeof(section) ||
        pread(fd, name, sizeof(name), strings.sh_offset + section.sh_name) != sizeof(name)) {
      return false;
    }
    if (memcmp(name, ".eh_frame\0", 10) == 0) {
      __register_frame((const void*)(base + section.sh_addr));
      close(fd);
      return true;
    }
  }
  close(fd);
  return false;
}
#endif

extern "C" void thrower();
extern "C" void bridge();
extern "C" void retained();

int destroyed;

struct Guard {
  ~Guard() { ++destroyed; }
};

int main() {
#ifdef REGISTER_FRAMES
  if (!register_frames()) {
    return 3;
  }
#endif

  try {
    retained();
  } catch (int value) {
    if (value != 17) {
      return 1;
    }
  }

  try {
    Guard guard;
#ifdef ABS_PERSONALITY
    bridge();
#else
    thrower();
#endif
  } catch (int value) {
    return destroyed == 1 ? value : 4;
  }

  return 2;
}
