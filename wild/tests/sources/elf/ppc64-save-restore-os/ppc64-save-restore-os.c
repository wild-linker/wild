//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#CompArgs:-Os -fPIE
//#LinkArgs:-Wl,-z,now

//#ExpectSym:_savegpr0_14 section=.text
//#ExpectSym:_restgpr0_14 section=.text

//#Config:pie:default
//#LinkArgs:-pie

//#Config:static:default
//#LinkArgs:-static

int main(void) {
  __asm__ volatile("" ::
                       : "lr", "r14", "r15", "r16", "r17", "r18", "r19", "r20", "r21", "r22", "r23",
                         "r24", "r25", "r26", "r27", "r28", "r29", "r30", "r31");
  return 42;
}
