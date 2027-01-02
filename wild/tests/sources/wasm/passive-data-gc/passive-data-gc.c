// The primary source is C because the test harness passes `--export-all` for `.wat` tests, which
// would keep `dead` alive.
//#Object:dead-segment.wat
//#ReferenceLinkers:
//#RunEnabled:false
//#NoSection:Data
//#NoSection:DataCount
//#DoesNotContain:UNREFERENCED_PASSIVE_SEGMENT

void _start(void) {}
