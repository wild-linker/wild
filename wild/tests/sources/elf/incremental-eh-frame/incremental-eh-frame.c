//#AbstractConfig:common
//#Arch:x86_64
//#CompArgs:-fno-asynchronous-unwind-tables -fno-stack-protector -fcf-protection=none
//#LinkArgs:--strip-all --no-gc-sections --no-relax --build-id=none --eh-frame-hdr
//#Object:provider.S
//#Object:retained.S
//#Object:terminator.s
//#DiffEnabled:false

//#AbstractConfig:base:common
//#Incremental:provider.S:-DEXTRA=1
//#IncrementalBatch:shrink
//#Incremental:provider.S
//#IncrementalBatch:grow
//#Incremental:provider.S:-DEXTRA=2
//#IncrementalBatch:reuse
//#Incremental:provider.S:-DEXTRA=1
//#IncrementalBatch:restore
//#Incremental:provider.S

//#Config:fixed:base
//#CompArgs:-fno-pie
//#LinkArgs:-static

//#Config:pie:base
//#Mode:dynamic
//#CompArgs:-fPIE
//#LinkArgs:-pie

//#Config:capacity:common
//#CompArgs:-fno-pie
//#LinkArgs:-static
//#IncrementalReserve:0:0
//#Incremental:provider.S:-DEXTRA=1
//#IncrementalExpectError:Incremental .eh_frame capacity exhausted

//#Config:small-gap:common
//#CompArgs:-fno-pie -DPAD
//#LinkArgs:-static
//#IncrementalReserve:0:0
//#Incremental:provider.S:-UPAD

//#Config:remove-readd:common
//#CompArgs:-fno-pie
//#LinkArgs:-static
//#IncrementalReserve:0:0
//#Incremental:provider.S:-DNO_FRAMES
//#IncrementalBatch:readd
//#Incremental:provider.S
//#IncrementalBatch:remove-all
//#Incremental:provider.S:-DNO_FRAMES -DRETAINED_FRAMES=0
//#Incremental:retained.S:-DNO_FRAMES
//#IncrementalBatch:restore-all
//#Incremental:provider.S
//#Incremental:retained.S

//#Config:crel:fixed
//#Compiler:clang
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
//#ReferenceLinkers:lld
//#CompArgs:-Wa,--crel,--allow-experimental-crel

//#Config:symtab:fixed
//#LinkArgs:--strip-debug

//#Config:header-capacity:common
//#CompArgs:-fno-pie -DPAD_LARGE
//#LinkArgs:-static
//#IncrementalReserve:0:0
//#Incremental:provider.S:-UPAD_LARGE -DEXTRA=1
//#IncrementalExpectError:Incremental .eh_frame_hdr capacity exhausted

//#Config:comdat:fixed
//#CompArgs:-DCOMDAT=1
//#Object:comdat.s
//#Object:loser.S
//#Object:as(last.o):terminator.s
//#IncrementalBatch:discarded-frame
//#Incremental:loser.S

//#Config:duplicate-pc:fixed
// Wild preserves both header entries. BFD rejects overlapping FDEs, and LLD
// retains only one header entry for each code address.
//#ReferenceLinkers:
//#CompArgs:-DDUPLICATE=2
//#Object:duplicate.S
//#IncrementalBatch:duplicate-move
//#Incremental:duplicate.S:-DEXTRA=3
//#IncrementalBatch:duplicate-restore
//#Incremental:duplicate.S

//#Config:parallel:fixed
//#WildExtraLinkArgs:--threads=4

#include <elf.h>
#include <stdint.h>

extern const Elf64_Ehdr __ehdr_start;
extern int expected_frames(void);

static const unsigned char* find_eh_frame_header(void) {
  const unsigned char* base = (const unsigned char*)&__ehdr_start;
  const Elf64_Phdr* phdr = (const void*)(base + __ehdr_start.e_phoff);
  uintptr_t bias = 0;
  const unsigned char* header = 0;

  for (unsigned i = 0; i < __ehdr_start.e_phnum; ++i) {
    if (phdr[i].p_type == PT_LOAD && phdr[i].p_offset == 0) {
      bias = (uintptr_t)base - phdr[i].p_vaddr;
    }
  }

  for (unsigned i = 0; i < __ehdr_start.e_phnum; ++i) {
    if (phdr[i].p_type == PT_GNU_EH_FRAME) {
      header = (const void*)(bias + phdr[i].p_vaddr);
    }
  }

  return header;
}

static int check_frames(void) {
  const unsigned char* header = find_eh_frame_header();

  if (!header) {
    return expected_frames() == 0 ? 42 : 1;
  }

  if (header[0] != 1 || header[1] != 0x1b || header[2] != 3 || header[3] != 0x3b) {
    return 1;
  }

  const unsigned char* frame = header + 4 + *(const int32_t*)(header + 4);
  unsigned count = *(const uint32_t*)(header + 8);
  const int32_t* table = (const void*)(header + 12);

  if (count != (unsigned)expected_frames()) {
    return 2;
  }

  unsigned found = 0;
  for (unsigned records = 0; records < 1000; ++records) {
    uint32_t length = *(const uint32_t*)frame;
    if (length == 0) {
      return found == count ? 42 : 3;
    }
    if (length < 4 || length > 100000) {
      return 4;
    }
    uint32_t cie = *(const uint32_t*)(frame + 4);
    if (cie == 0) {
      if (frame[8] != 1) {
        return 5;
      }
      if (frame[9] == 'z' && frame[10] == 'P') {
        if (frame[11] != 'R' || frame[12] != 0 || frame[17] != 0x1b ||
            frame + 18 + *(const int32_t*)(frame + 18) != (const unsigned char*)expected_frames) {
          return 11;
        }
      }
    } else {
      const unsigned char* cie_record = frame + 4 - cie;
      if (*(const uint32_t*)(cie_record + 4) != 0) {
        return 6;
      }
      unsigned matches = 0;
      for (unsigned i = 0; i < count; ++i) {
        if (i && table[2 * i] < table[2 * i - 2]) {
          return 7;
        }
        if (header + table[2 * i + 1] == frame) {
          if (header + table[2 * i] != frame + 8 + *(const int32_t*)(frame + 8)) {
            return 8;
          }
          ++matches;
        }
      }
      if (matches != 1) {
        return 9;
      }
      ++found;
    }
    frame += 4 + length;
  }
  return 10;
}

void _start(void) {
  long status = check_frames();
  __asm__ volatile("syscall" : : "a"(60L), "D"(status) : "rcx", "r11", "memory");
  __builtin_unreachable();
}
