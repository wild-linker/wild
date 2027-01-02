//! Tests that build and run various test programs then link them and run them. Each test is linked
//! with both the system linker (ld) and with wild.
//!
//! MinGW tests use a Wine prefix under the test build directory (see WILD_TEST_BUILD_DIR).
//! Initialization is shared across test processes. The server executable is selected from
//! WINESERVER, then wineserver_path in test-config.toml, then `wineserver` on PATH.
//! Wine is loaded from the server's directory.
//!
//! The test files can contain directives that affect compilation and linking as well as assertions
//! that are tested by examining the resulting binaries. Directives have the format '//#Directive:
//! Args'. For WebAssembly Text (`.wat`), the alternate prefix `;;#Directive: Args` is accepted.
//!
//! Config:{name}[:{inherits}] Starts a new configuration with the specified name. Optionally
//! inherits from configuration with name in the second argument.
//!
//! AbstractConfig:{name}[:{inherits}] Starts an abstract configuration. This is the same as
//! `Config`, however the configuration will not be run and is only used for inheritance purposes.
//!
//! Variant:{number} Can be specified multiple times. Each specified variant is a separate test
//! which is compiled with `-DVARIANT={number}`. Only works for C/C++.
//!
//! LinkerDriver:gcc|g++|clang|clang++|none Specifies how we should invoke the linker. The default,
//! `none` means that we invoke the linker directly. For the other options, we invoke it via the
//! specified compiler. This option doesn't apply to Rust code, which always uses the Rust compiler.
//!
//! LinkArgs:... Appends arguments to pass to the linker. If using a LinkerDriver, these arguments
//! should be whatever the linker driver expects. e.g. `-Wl,--strip-all` rather than `--strip-all`.
//! `./<filename>` will be replaced with the path to the input file. `$OUT_DIR` will be replaced
//! with the path to the test's build directory. `$WASI_SYSROOT` will be replaced with the wasi-libc
//! sysroot (see RequiresWasiLibc). `$DYNAMIC_LINKER` in LinkArgs and LinkSoArgs expands to the
//! dynamic linker path for the target. These arguments are passed before input objects.
//!
//! Copy:{source}:{dest} Copies a file. Source path is relative to the test source directory.
//! Both paths can use `$OUT_DIR`. After expansion, destinations must be relative to `$OUT_DIR`.
//!
//! Symlink:{target}:{link} Creates a symbolic link. Both paths are relative to `$OUT_DIR`.
//!
//! LinkerWorkingDirectory:{path} Sets the linker working directory. Supports `$OUT_DIR`.
//!
//! PostLinkArgs:... Like LinkArgs, but appended after input objects on the final link. Useful for
//! archive libraries such as `-lc` that need to appear after objects that reference them. Not
//! applied when linking an intermediate shared object or relocatable object.
//!
//! LinkSoArgs:... Appends additional arguments when linking a shared object. Note that LinkArgs
//! is still applied. LinkSoArgs is applied after LinkArgs.
//!
//! SoSingleLinker:{linker name} If specified, we will use the named linker for liking shared
//! objects regardless of the linker under test.
//!
//! WildExtraLinkArgs:... Extra linker arguments that should only be passed to the Wild linker.
//!
//! Env:NAME=value Adds an environment variable to linker invocations.
//!
//! CompArgs:... Appends arguments to be passed to the compiler when building object files other
//! than shared-object inputs.
//!
//! CompSoArgs:... Appends arguments to be passed to the compiler when building shared objects.
//!
//! ELF C/C++ inputs must explicitly select position dependence with `-fPIE`, `-fPIC`, `-fpie`,
//! `-fpic`, or their negative forms, in CompArgs, CompSoArgs, or per-input arguments. ELF links
//! must explicitly select an output mode in LinkArgs: `-pie`, `-no-pie`, `-static`, `-static-pie`,
//! `-shared`, or `-r`. Direct links also accept the long forms and `Mode:static`. Shared and
//! relocatable dependencies select their link mode automatically.
//!
//! ExpectSym:symbol-name [Symbol properties...] Checks that the specified symbol is defined in the
//! output file. Can also assert some properties of that symbol. See Symbol properties below.
//! For Wasm modules, this checks that the name is present in the export section. The `address`
//! property, if set, is the `i32.const` initializer of a global export. The `line` property, if
//! set, reads the exported function's address from the code section and verifies it against the
//! DWARF line program. Other properties are not supported for Wasm.
//!
//! ExpectDynSym:symbol-name As for ExpectSym, but for dynamic symbols. For Mach-O, checks the
//! exports trie. `reexport=N` checks that the export forwards the same name to dylib ordinal N.
//!
//! NoSym:symbol-name Checks that the specified symbol name is not defined in either .symtab or
//! .dynsym. For Wasm modules, checks that the name is not present in the export section.
//!
//! NoDynSym:symbol-name Checks that the specified symbol name is not defined in .dynsym. For
//! Mach-O, checks the exports trie.
//!
//! ExpectLoadCommandSize:{command} {size},{size},... (Mach-O) Checks that matching load commands
//! have exactly the specified sizes in load-command order. Command must be an LC_* name.
//! May be repeated for different command types.
//!
//! ExpectFunctionStarts:{symbol-name} ... (Mach-O) Checks the complete set of LC_FUNCTION_STARTS
//! addresses against the named symbols, optionally followed by a signed decimal byte offset
//! (e.g. `_main-8`). A trailing ` ...` allows additional function starts. An empty list expects
//! an empty table; `none` expects no LC_FUNCTION_STARTS command.
//!
//! ExpectDataInCode:{symbol-name}{offset} {length} {kind}, ... (Mach-O) Checks the complete set of
//! LC_DATA_IN_CODE entries, in address order. Each entry names a symbol, optionally followed by a
//! signed decimal byte offset (e.g. `_main+8`), then the entry's length and DICE_KIND_* value. An
//! empty list expects an empty table; `none` expects no LC_DATA_IN_CODE command.
//!
//! ExpectEntry:symbol-name|address Checks that the executable entry point refers to the specified
//! symbol or numeric address. Symbols are supported for ELF and Mach-O. Numeric addresses are
//! supported for ELF.
//!
//! ExpectDynamic:tag-name Checks that the specified dynamic entry (e.g. DT_RUNPATH, DT_FLAGS) is
//! present in the .dynamic section. An optional `count=N` asserts the exact number of entries.
//!
//! ExpectPltMarking:true|false Checks x86-64 PLT tags and JUMP_SLOT addends against the original
//! indirect jumps in the output file, before the loader can rewrite them.
//!
//! NoDynamic:tag-name Checks that the specified dynamic entry (e.g. DT_RPATH, DT_BIND_NOW) is
//! absent from the .dynamic section.
//!
//! ExpectLoadDylib:{install-name} [properties] Checks for exactly one Mach-O LC_LOAD_DYLIB with
//! this name. Optional comma-separated properties are `current_version` and
//! `compatibility_version`, each using the full major.minor.patch form. For example:
//! `ExpectLoadDylib:@rpath/libfoo.dylib current_version=3.2.1,compatibility_version=1.0.0`.
//!
//! ExpectIdDylib:{install-name} [properties] Checks the Mach-O dylib identity and install name,
//! with the same optional version properties as ExpectLoadDylib.
//!
//! ExpectComment: Checks that the comment in the .comment section is equal to the supplied
//! argument. If no ExpectComment directives are given then .comment isn't checked. The argument may
//! end with '*' which matches anything.
//!
//! ExpectLoadAlignment:{alignment} {alignment} ... Checks that the first N PT_LOAD segments in the
//! output binary have the specified alignment.
//!
//! ExpectProgramHeader:{type} [Program Header properties] Checks that the output binary contains a
//! program header of the specified type. See Program Header properties below.
//!
//! NoProgramHeader:{type} Checks that the output binary contains no program headers of the
//! specified type.
//!
//! DoesNotContain:{string} Checks that the output binary doesn't contain the specified string.
//!
//! Contains:{string} Checks that the output binary does contain the specified string.
//!
//! MaxFileSize:{bytes} Checks that the output binary is no larger than the specified number of
//! bytes.
//!
//! ExpectFuncImport:{module}/{name}={count} (Wasm) Asserts that the import section has exactly
//! {count} function imports with the given module and field name.
//!
//! ExpectFuncImportCount:{count} (Wasm) Asserts the total number of function imports.
//!
//! ExpectSharedMemory:{bool} (Wasm) When true, asserts that the output module defines a shared
//! linear memory with a maximum.
//!
//! ExpectMemoryImport:{module}/{name} [properties] (Wasm) Asserts that the output module
//! imports a linear memory with the given module and field name. Optional properties:
//!   initial=M: Asserts the memory has the specified initial size.
//!   max=N: Asserts the memory has the specified maximum size.
//!   shared=true|false: Asserts the memory is shared.
//!
//! ExpectFuncTypeCount:{count} (Wasm) Asserts the type section has exactly {count} function types.
//!
//! ExpectTable:max=initial|max=none (Wasm) Asserts the output has one defined funcref table.
//! max=initial requires its maximum to equal its initial size. max=none requires no maximum.
//!
//! ExpectTableImport:{module}/{name} [properties] (Wasm) Asserts the output imports exactly one
//! funcref table, with this module and field name. Optional comma-separated properties:
//!   initial=N: Asserts the table minimum.
//!   max=N: Asserts the table maximum.
//!   max=none: Asserts the table has no maximum.
//!
//! ExpectModuleName:{name} (Wasm) Asserts the `name` section's module name. `$OUTPUT` is the
//! output file's filename, which is used when `--soname` is omitted or empty.
//!
//! ExpectDataSegmentCount:{count} (Wasm) Asserts the data section has exactly {count} segments.
//!
//! ExpectTagCount:{count} (Wasm) Asserts the tag section defines exactly {count} tags.
//!
//! ExpectDataSegmentName:{index}={name} (Wasm) Asserts the `name` section's data segment name at
//! {index} is {name}. May be repeated.
//!
//! ExpectWasmReloc:{section} {type} [{symbol}[+{addend}]] (Wasm) Asserts that the output's
//! relocations for {section} (`CODE`, `DATA` or the name of a custom section) include one with this
//! type, symbol and addend. Also checks that the bytes at the place of each relocation in the
//! output are what its symbol says. May be repeated.
//!
//! ExpectDwarf:{name} [properties] (ELF, Wasm) Asserts a value in the output's DWARF debug info for
//! the DIE named {name}. Also traverses all compilation units, line programs, address tables,
//! debug frame records, and referenced range/location lists. Optional properties, at least one
//! of which is required:
//!   address=N: For a variable or template value parameter, asserts the address in its
//!   `DW_AT_location` expression (`DW_OP_addr` or `DW_OP_addrx`). For a subprogram, asserts
//!   `DW_AT_low_pc`. Dead code is reported as `0xffffffff`.
//!   address-symbol=NAME: Asserts that the address equals the named output symbol.
//!   frame-base-global=N: For a subprogram, asserts the global index in `DW_AT_frame_base`.

//! ExpectSection:{section_name} [properties] Checks that the specified section exists in the
//! output binary. Optional properties:
//!   max_entries=N: Asserts the section has at most N entries (uses the section's sh_entsize,
//!   or 1 if sh_entsize is 0).
//!   entsize=N: Asserts the ELF section entry size.
//!   flags=WAXE: Asserts the section has the specified section flags.
//!   type=int: Asserts the section has the specified section type.
//!   address=int: Asserts the section has the specified address.
//!   index=int: Asserts the section has the specified section header index.
//!   size=N: Asserts the section has the specified size in bytes.
//!
//! RelrCount:N Checks that .relr.dyn encodes at least N total relocations (counting both address
//! entries and bitmap-encoded relocations).
//!
//! NoSection:{section_name} Checks that the specified section does not exist in the output binary.
//!
//! ExpectSectionBytes:{section_name}=0x{hex_bytes} [start_range..end_range] Checks that the
//! specified section contains exactly the given bytes.
//!
//! ExpectInstructions:{section_name} {offset} {instructions} Asserts that the section at the
//! given offset contains the supplied instructions. Instructions are assembled with the test's
//! compiler and flags. Multiple instructions can be separated by semicolons.
//!
//! ExpectGdbIndexCuCount:{count} Checks that the `.gdb_index` section contains exactly the
//! specified number of CU entries.
//!
//! ExpectGdbIndexSymbol:{name} Checks that the `.gdb_index` symbol table contains an entry for the
//! specified symbol name.
//!
//! ExpectGdbIndexDistinctAddrCus:{count} Checks that the `.gdb_index` address area references at
//! least {count} distinct CU indices.
//!
//! Mode:{mode} Set linking mode to static (default), dynamic or unspecified. Cannot be used
//! together with LinkerDriver.
//!
//! DiffIgnore:{diff-key} Add an extra linker-diff ignore directive.
//!
//! DiffEnabled:{bool} Defaults to true. Set to false to disable diffing of output files with
//! linker-diff.
//!
//! DiffMatchAny:{bool} Defaults to false. If set, diff will pass provided our output matches any of
//! the reference linker outputs.
//!
//! RunEnabled:{bool} Defaults to true. Set to false to disable execution of the resulting binary.
//!
//! RunDynSym:{string} If set and RunEnabled:true, then, instead of executing the binary normally,
//! the binary is loaded as a shared library and the function specified by the string is called. The
//! function must return an integer to indicate status (status != 42 is an error). Such run is
//! currently skipped if the shared library is cross compiled. For Wasm, wasmtime is invoked with
//! `--invoke` on the named export.
//!
//! WasmRunner:{filename} Runs a Wasm driver module instead of the linked binary. `filename` can be
//! in the test sources or the common directory. The linked binary is preloaded as module `test`, so
//! the driver can import its exports and call them with arguments in sequence. Link the tested
//! module with `--no-entry` and export the functions the driver needs. If RunDynSym is set, it
//! selects an export of the driver.
//!
//! WasmPreload:{name}={filename} Instantiates `filename` under `name` before the linked binary, so
//! the binary can import its exports. Use this to supply a shared memory and check that a store in
//! one module is visible in the other. May be repeated. `filename` is resolved like WasmRunner.
//!
//! InMemoryFileSystem:{bool} Defaults to true. Only affects linking when libwild is used directly.
//! Uses a custom FileSystem implementation. Set WILD_TEST_IN_MEMORY_FS=0 to disable this for all
//! tests.
//!
//! ReferenceLinkers:{linker-names} List of reference linkers to run this test with.
//!
//! Cross:{bool} Defaults to true. Set to false to disable cross-compilation testing for this test.
//!
//! ExpectError:{error regex} Verifies that the link fails and that the error message matches the
//! specified regex. Implies `RunEnabled:false` and `DiffEnabled:false`. May be specified multiple
//! times - all must match. Runs the linker on the real filesystem twice: with no output file, which
//! must remain absent, and with a pre-existing output file, which must be removed or left
//! unchanged.
//!
//! ExpectMessage:{message regex} Verifies that the linker prints the message matching the specified
//! regex to stdout. May be specified multiple times - all must match.
//!
//! ExpectWarning:{message regex} Verifies that the linker emits a warning matching the specified
//! regex. Warning must be written to stderr. May be specified multiple times - all must match.
//!
//! ExpectWarningWild:{message regex} As for ExpectWarning, but only checks Wild's warning output.
//!
//! ExpectErrorWild:{error regex} As for ExpectError, but only checks Wild's error output.
//!
//! Malfunction:{malfunction-id} Run with the specified malfunction enabled. Linking should still
//! succeed, but linker-diff should report a diff. That diff will be snapshot tested.
//!
//! SecEquiv:{sec-name}={sec-name} Tells linker-diff that the two section names should be considered
//! as equivalent.
//!
//! Compiler:gcc|g++|clang|clang++ Specifies what compiler should be used to compile C/C++ code.
//!
//! Arch:{arch1}[,{arch2}...] Specifies which architectures this test should be run with. Defaults
//! to all supported architectures.
//!
//! SkipArch:{arch1}[,{arch2}...] The opposite of Arch. Tests for all architectures that aren't in
//! the supplied list.
//!
//! RequiresGlibc:{bool} Defaults to false. Set to true to disable this test if we're running on a
//! system without glibc.
//!
//! RequiresGlibcVersion:{version} Specifies the minimum version of glibc required for this test.
//!
//! RequiresSFrameBacktrace:{bool} Defaults to false. Set to true to disable this test if we're
//! running on a system without sframe backtrace support.
//!
//! RequiresTransparentHugePages:{bool} If set to true, skips the test on hosts where transparent
//! huge pages aren't available. e.g. RaspberryPi OS disables them.
//!
//! RequiresNightlyRustc:{bool} Defaults to false. Set to true to disable this test if we detect
//! that the version of rustc available to us is not nightly.
//!
//! RequiresCompilerFlags:{flag} Checks if the compiler supports the specified flag(s) and skips the
//! test if it doesn't. Set WILD_VERIFY_PLATFORM_REQUIREMENTS=1 to verify that all requirements are
//! met and no tests are skipped.
//!
//! RequiresLinkerFlags:{flag} Skips the test if any enabled reference linker rejects the flag(s)
//! or emits a warning. Set WILD_VERIFY_PLATFORM_REQUIREMENTS=1 to verify that all requirements
//! are met and no tests are skipped.
//!
//! RequiresRustMusl:{bool} Defaults to false. Set to true to clarify that this test requires the
//! musl Rust toolchain.
//!
//! RequiresLlvmLto:{bool} Selects tests requiring the built-in LLVM backend to be enabled or
//! disabled.
//!
//! RequiresLinkerPlugin:{bool} Requires Wild to have linker-plugin support. When using a compiler
//! linker driver, checks that a simple C program can be linked with `-flto` and skips the test if
//! that fails. This can be used for both C and Rust tests. In the case of Rust tests, the clang
//! compiler will be checked. Also checks that wild was not statically linked.
//!
//! RequiresWasiLibc:{bool} Defaults to false. Set to true to skip this test when wasi-libc is not
//! available. When set, `$WASI_SYSROOT` in LinkArgs, PostLinkArgs, CompArgs and input templates is
//! expanded to the wasi-libc sysroot. The sysroot is taken from the `WASI_SYSROOT` environment
//! variable if set, otherwise `/usr` when `/usr/lib/wasm32-wasi/libc.a` exists.
//!
//! RequiresZstdCompression:{bool} Requires the ZSTD compression being enabled in the Wild linker.
//!
//! AutoAddObjects:{bool} Whether to automatically add input objects for the test to the command
//! line. Defaults to true.
//!
//! TestUpdateInPlace:{bool} Whether to perform additional testing of the --update-in-place flag.
//! This testing runs wild twice with the second run having the --update-in-place and the file
//! having been pre-filled with random data. It then compares the output of the two runs to verify
//! that they're the same.
//!
//! TestHardLinks:{bool} Relink Wild's output after changing some bytes and creating a hard link.
//! Verify that the hard linked alias isn't changed and the output is replaced. With Incremental
//! directives, create a hard link before each update batch instead.
//!
//! TestOutputIsInput:{bool} Relink Wild's relocatable output with -r as both input and output.
//! Checks that its inode is replaced, giving the same result as a separate output, and that
//! --update-in-place is rejected without changing it. Requires a Unix host.
//!
//! TestRunningOutput:{bool} Relink Wild's output while its previous executable is running. The
//! executable must wait for stdin EOF when argc > 1, then exit with code 42. Checks that
//! --update-in-place fails without changing the output, and that normal relinking replaces the
//! inode, preserving its old contents and the running process. Requires native ELF execution on
//! Linux.
//!
//! TestOutputToDevNull:{bool} Output via a temporary symlink to /dev/null and verify that the
//! symlink is preserved.
//!
//! TestOnlyKeepDebug:{bool} Whether to perform additional testing of the --only-keep-debug flag.
//! When true, re-links the same inputs with --strip-debug instead of --only-keep-debug and
//! compares the two outputs: symbol addresses and section addresses must match, allocatable
//! non-NOTE sections must be SHT_NOBITS, debug sections must exist and be non-empty, .symtab must
//! exist, and build IDs (if present) must match.
//!
//! TestRelinkAfterRun:{bool} Run Wild's output, relink it at the same path, then run it again.
//! Verifies that relinking replaces the output file rather than updating its inode in place.
//!
//! AssertOutputFileMatches:{filename}:{regex} Verifies that a file in the output directory contains
//! at least one line matching the specified regex. Such output files are generally written by
//! specifying a flag in LinkArgs that uses $OUT_DIR.
//!
//! MaxThunks:{count} Maximum number of range-extension thunks that should be allocated by Wild.
//! Defaults to 0. The test will fail if Wild allocates more than this many thunks. Tests that need
//! thunks must specify a sufficiently large value here.
//!
//! RemoveSection:{section-name} Remove the section with the specified name from the output binary.
//!
//! ExpectMinAllocAddress: {address} Asserts the minimum address of all sections with the alloc
//! flag.
//!
//! ExpectReloc:{section_name} [properties] Checks that the specified section contains a
//! relocation matching the properties. Properties:
//!   target=name: Asserts the relocation references the specified symbol or section.
//!   at=symbol_name: Asserts the relocation is at the address of the specified symbol.
//!   offset=int: Asserts the relocation is at the specified byte offset within the section
//!   (mutually exclusive with `at`).
//!   type=int: Asserts the ELF relocation type.
//!   addend=int: Asserts the relocation addend.
//!
//! DriverMode:{mode} Links using a non-standard mode. See Driver Modes section below.
//!
//! ## Driver Modes
//!
//! save-dir-response: Writes all arguments to a response file, passes that response file to the
//! linker driver using Wild to produce a save-dir, then replays it with the linker under test.
//! Reference linkers require a compiler driver. Original archives and framework bundles are
//! temporarily hidden during replay to check that the saved inputs are self-contained.
//!
//! ## Inputs
//!
//! The following input types support optional modifiers. This should look something like
//! `Shared:template(--push-state --as-needed $O --pop-state):filename.c` or
//! `Shared:as(lib/libfoo.so),noadd:filename.c`.
//! `$O` is replaced with the built input path. `$OUT_DIR` is replaced with the test build
//! directory (same as in `LinkArgs`). At least one of `$O` or `$OUT_DIR` must appear.
//! `as(path)` writes an Object, Archive, linker script, or Shared input to the specified path
//! relative to `$OUT_DIR`. Shared inputs using `as(path)` must also use `SoSingleLinker`. `noadd`
//! builds the input without adding it directly to the final linker command, allowing it to be found
//! via mechanisms such as `-L` and `-l` instead.
//!
//! Object:{source-filename}[:extra-compilation-args] Builds the specified filename as a regular
//! object and adds it to the link.
//!
//! IncrementalBatch:{name} Starts a named update batch. Can be omitted if only one update batch is
//! needed.
//!
//! Incremental:{source-filename}[:extra-compilation-args] Recompiles an existing direct object
//! using its original flags plus these flags.
//!
//! IncrementalReserve:{percent}:{minimum-bytes} Configures the initial per-part reserve.
//! Defaults to 10:256. Use 0:0 for tests that depend on the original allocations being full.
//! Only affects the incremental Wild link.
//!
//! IncrementalExpectSym:{symbol} Checks a symbol after the current batch, using ExpectSym
//! properties. IncrementalNoSym:{symbol} Checks that a symbol is absent after the current batch.
//!
//! IncrementalExpectExit:{code} Sets the current batch's expected exit code (default 42).
//!
//! IncrementalExpectError:{regex} Expects the current update to fail with a matching error.
//!
//! Relocatable:{source-filename}[:extra-compilation-args] Builds the specified filename as a
//! relocatable object and adds it to the link.
//!
//! Archive:{source-filename}[:extra-compilation-args] Builds the specified filename as an archive
//! and adds it to the link.
//!
//! ThinArchive:{source-filename}[:extra-compilation-args] Builds the specified filename as a thin
//! archive and adds it to the link.
//!
//! BsdArchive:{source-filename}[:extra-compilation-args] Builds the specified filename as a bsd
//! archive and adds it to the link.
//!
//! FatArchive:{source-filename}[:extra-compilation-args] Builds the specified filename as a fat
//! archive and adds it to the link.
//!
//! FatArchive64:{source-filename}[:extra-compilation-args] Builds the specified filename as a
//! fat-64 archive and adds it to the link.
//!
//! FatObject:{source-filename}[:extra-compilation-args] Builds the specified filename as a fat
//! object and adds it to the link.
//!
//! FatObject64:{source-filename}[:extra-compilation-args] Builds the specified filename as a fat-64
//! object and adds it to the link.
//!
//! FatDylib:{source-filename}[:extra-compilation-args] Builds the specified filename as a fat dylib
//! and adds it to the link.
//!
//! FatDylib64:{source-filename}[:extra-compilation-args] Builds the specified filename as a fat-64
//! dylib and adds it to the link.
//!
//! Shared:{source-filename}[:extra-compilation-args] Builds the specified filename as a shared
//! object and adds it to the link.
//!
//! LinkerScript:{source-filename} Adds a linker script, prefixed with -T. This replaces the
//! built-in linker script.
//!
//! AugmentLinkerScript:{source-filename} Adds a linker script without the -T option. This augments
//! the built-in linker-script.
//!
//! ## Symbol properties
//!
//! This describes the format of symbol properties, which can be supplied to `ExpectSym` and
//! `ExpectDynSym`.
//!
//! A comma-separated list of key value pairs. Note, commas should not have spaces after them.
//!
//! Example: `//#ExpectDynSym:start_aaa section="bar",offset-in-section=8`
//!
//! section="section-name": Type: string. Asserts the name of the section in which the symbol is
//! located.
//!
//! is_abs: Type: bool. Asserts whether the symbol is absolute. `is_abs=true` cannot be used with
//! `section`.
//!
//! is_common: Type: bool. Asserts whether the symbol is a COMMON symbol. `is_common=true` cannot be
//! used with `section`.
//!
//! segment="segment-name": Type: string. Asserts the name of the segment containing the symbol's
//! section. Requires that section is also specified.
//!
//! offset-in-section=N: Type: Integer. Asserts the offset of the symbol within the section.
//! Requires that section is also specified.
//!
//! alignment=N: Type: Integer. Asserts that the symbol's address is a multiple of N. For a COMMON
//! symbol, which doesn't have an address, asserts that its alignment is N.
//!
//! address=N: Type: Integer. Asserts the absolute address of the symbol in the binary.
//! For Wasm global exports, asserts the `i32.const` initializer.
//!
//! size=N: Type: Integer. Asserts the st_size of the symbol. Useful for verifying that
//! size-changing relaxations (e.g. RISC-V call relaxation) were applied.
//!
//! binding=local|global|weak: Type: string. Asserts the binding of the symbol (STB_LOCAL,
//! STB_GLOBAL or STB_WEAK).
//!
//! type=notype|object|func|section|file|common|tls|ifunc: Type: string. Asserts the ELF symbol
//! type. This property is only supported for ELF symbols.
//!
//! line={num} Parses debug info to check that the symbol is on the line specified. For Wasm, this
//! is supported for exported functions.
//!
//! ## Program Header properties
//!
//! This describes the format of program header properties, which can be supplied to
//! `ExpectProgramHeader`.
//!
//! A comma-separated list of key value pairs. Note, commas should not have spaces after them.
//!
//! Example: `//#ExpectProgramHeader:LOAD flags=R,sections=[.rodata,.text]`
//!
//! flags=R|W|X: Type: bitflags. Asserts the flags of the program header (PF_R, PF_W, PF_X) This can
//! also be any combination of the flags together.
//!
//! sections=["section-name", ...]: Type: string. Asserts the names of the sections which are
//! included in the program header's segment. By default, the list of sections given and the
//! sections in the segment must exactly match, unless the '*' wildcard is included, in which case
//! the segment may have more sections than what is listed.
//!
//! file-size=N: Type: Integer. Asserts the file size of the segment.
//!
//! mem-size=N: Type: Integer. Asserts the mem size of the segment.
//!
//! ## Default args (ELF)
//!
//! * --gc-sections (except for relocatable links)
//! * -znow
//! * -static unless Mode selects otherwise or a CompilerDriver is used

mod external_tests;
mod test_file_system;

use bitflags::bitflags;
use gimli::Reader as _;
use itertools::Itertools;
use libloading::Library;
use libtest_mimic::Trial;
use libwild::OsFileSystem;
use libwild::bail;
use libwild::ensure;
use libwild::error;
use libwild::error::Context as _;
use libwild::error::Error;
use object::LittleEndian;
use object::Object as _;
use object::ObjectKind;
use object::ObjectSection;
use object::ObjectSymbol as _;
use object::macho::LC_CODE_SIGNATURE;
use object::macho::LC_DATA_IN_CODE;
use object::macho::LC_DYLD_CHAINED_FIXUPS;
use object::macho::LC_DYLD_EXPORTS_TRIE;
use object::macho::LC_FUNCTION_STARTS;
use object::macho::MH_HAS_TLV_DESCRIPTORS;
use object::macho::S_THREAD_LOCAL_REGULAR;
use object::macho::S_THREAD_LOCAL_VARIABLES;
use object::macho::S_THREAD_LOCAL_ZEROFILL;
use object::macho::SEG_LINKEDIT;
use object::macho::SEG_TEXT;
use object::read::elf::Dyn as _;
use object::read::elf::ProgramHeader;
use object::read::elf::SectionHeader as _;
use object::read::macho::ExportData;
use object::read::macho::Fixup;
use object::read::macho::LoadCommandVariant;
use object::read::macho::Segment;
use regex::Regex;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fmt::Debug;
use std::fmt::Display;
use std::fmt::Write as _;
use std::hash::BuildHasher as _;
use std::hash::Hash;
use std::hash::Hasher;
use std::io::BufRead;
use std::io::BufReader;
use std::io::ErrorKind;
use std::io::IsTerminal;
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::Once;
use std::sync::OnceLock;
use std::time::Duration;
use std::time::Instant;
use strum::Display;
use strum::EnumString;
use strum::VariantNames;
use wait_timeout::ChildExt;

fn main() -> Result<std::process::ExitCode> {
    let mut args = libtest_mimic::Arguments::from_args();
    if should_emit_colour() {
        args.color = Some(libtest_mimic::ColorSetting::Always);
    }
    let filter = Filter::new(&args);
    let test_config = read_test_config()?;
    let mut tests = Vec::new();
    collect_tests(&mut tests, &filter, &test_config)?;
    external_tests::collect_tests(&mut tests, &filter, &test_config)?;
    Ok(libtest_mimic::run(&args, tests).exit_code())
}

fn collect_tests(tests: &mut Vec<Trial>, filter: &Filter, test_config: &TestConfig) -> Result {
    let host_arch = get_host_architecture();

    for platform in [
        PlatformKind::Elf,
        PlatformKind::MinGW,
        PlatformKind::MachO,
        PlatformKind::Wasm,
    ] {
        // Right now, the Mach-O provided Clang and the ld linker do not support the ELF format.
        if platform == PlatformKind::Elf && cfg!(target_os = "macos") {
            continue;
        }

        if platform == PlatformKind::MachO && !cfg!(feature = "macho") {
            continue;
        }

        if platform == PlatformKind::MinGW && !cfg!(feature = "coff") {
            continue;
        }

        if platform == PlatformKind::Wasm && !cfg!(feature = "wasm") {
            continue;
        }

        let linker_catalog = platform.linker_catalog()?;

        let platform_name = platform.to_str();

        if filter.excludes(platform_name) {
            continue;
        }

        let is_nextest = std::env::var("NEXTEST").is_ok();

        for_each_test_dir(platform_name, |base_name, path| {
            if path.ends_with("common") {
                return Ok(());
            }

            for &arch in platform.supported_architectures() {
                let name_prefix = format!("{platform_name}/{arch}/{base_name}");
                if filter.excludes(&name_prefix) {
                    continue;
                }

                let primary_source_file = identify_primary_source(&path, base_name)?;

                let configs = parse_configs(
                    &primary_source_file,
                    &Config::new(
                        base_name.to_owned(),
                        platform,
                        arch,
                        path.clone(),
                        test_config,
                        &linker_catalog,
                    ),
                )?;

                let program_inputs = ProgramInputs::new(primary_source_file);

                for config in configs {
                    if config.should_skip(arch) {
                        continue;
                    }

                    let full_name = format!("{name_prefix}/{}", config.config_name);
                    let test_config = test_config.clone();
                    let program_inputs = program_inputs.clone();

                    // Nextest spawns a process for every test, so emitting a large number of tests
                    // that we'll ignore at runtime is a bit wasteful. There are various different
                    // criteria for ignoring tests, but the biggest one is that the architecture
                    // isn't enabled. So we just filter for that and only when running under
                    // nextest. For the normal test runner, it doesn't matter much.
                    // Wasm is never the host architecture but is always runnable via wasmtime.
                    // Cross-architecture execution via qemu only makes sense for ELF. For other
                    // platforms (e.g. Mach-O), a non-host architecture can't be run on this host.
                    if is_nextest
                        && arch != host_arch
                        && platform != PlatformKind::Wasm
                        && !(platform == PlatformKind::Elf && test_config.qemu_arch.contains(&arch))
                    {
                        continue;
                    }

                    tests.push(libtest_mimic::Trial::ignorable_test(full_name, move || {
                        run_integration_test(arch, &program_inputs, config, &test_config)
                            .map_err(|e| libtest_mimic::Failed::from(e.to_string()))
                    }));
                }
            }
            Ok(())
        })?;
    }

    Ok(())
}

/// Iterates over subdirectories under `tests/sources/{platform_name}/`, calling `cb` with the
/// directory name and path for each entry.
fn for_each_test_dir(platform_name: &str, mut cb: impl FnMut(&str, PathBuf) -> Result) -> Result {
    let root = src_path(platform_name);
    if !root.exists() {
        return Ok(());
    }

    let dir = std::fs::read_dir(&root)
        .with_context(|| format!("Failed to read directory {}", root.display()))?;

    for entry in dir {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let name = path
            .file_name()
            .context("Missing filename")?
            .to_str()
            .context("Non-UTF-8 path")?
            .to_owned();

        cb(&name, path)?;
    }

    Ok(())
}

struct WasmModuleInfo {
    path: PathBuf,
    bytes: Vec<u8>,
    section_names: HashSet<String>,
    export_names: HashSet<String>,
    function_imports: Vec<(String, String)>,
    func_types: Vec<wasmparser::FuncType>,
    imported_global_count: u32,
    defined_global_i32: Vec<Option<i32>>,
    export_global_indices: HashMap<String, u32>,
    memories: Vec<wasmparser::MemoryType>,
    memory_imports: Vec<(String, String, wasmparser::MemoryType)>,
    tables: Vec<wasmparser::TableType>,
    table_imports: Vec<(String, String, wasmparser::TableType)>,
    data_segment_count: usize,
    tag_count: usize,
}

fn i32_const_from_expr(expr: &wasmparser::ConstExpr<'_>) -> Option<i32> {
    let mut reader = expr.get_operators_reader();
    match reader.read().ok()? {
        wasmparser::Operator::I32Const { value } => Some(value),
        _ => None,
    }
}

impl WasmModuleInfo {
    fn parse(path: &Path) -> Result<Self> {
        use wasmparser::CompositeInnerType;
        use wasmparser::Parser;
        use wasmparser::Payload;

        let bytes = std::fs::read(path)
            .with_context(|| format!("Failed to read Wasm file {}", path.display()))?;
        let mut section_names = HashSet::new();
        let mut export_names = HashSet::new();
        let mut function_imports = Vec::new();
        let mut func_types = Vec::new();
        let mut imported_global_count = 0u32;
        let mut defined_global_i32 = Vec::new();
        let mut export_global_indices = HashMap::new();
        let mut memories = Vec::new();
        let mut memory_imports = Vec::new();
        let mut tables = Vec::new();
        let mut table_imports = Vec::new();
        let mut data_segment_count = 0usize;
        let mut tag_count = 0usize;

        for payload in Parser::new(0).parse_all(&bytes) {
            match payload? {
                Payload::TypeSection(section) => {
                    section_names.insert("Type".to_owned());
                    for group in section {
                        for ty in group
                            .with_context(|| format!("Invalid type group in {}", path.display()))?
                            .into_types()
                        {
                            match ty.composite_type.inner {
                                CompositeInnerType::Func(func) => func_types.push(func),
                                other => bail!(
                                    "Unsupported non-function type in {}: {other:?}",
                                    path.display()
                                ),
                            }
                        }
                    }
                }
                Payload::ImportSection(section) => {
                    section_names.insert("Import".to_owned());
                    for import in section.into_imports() {
                        let import = import.with_context(|| {
                            format!("Invalid import entry in {}", path.display())
                        })?;
                        if matches!(
                            import.ty,
                            wasmparser::TypeRef::Func(_) | wasmparser::TypeRef::FuncExact(_)
                        ) {
                            function_imports
                                .push((import.module.to_owned(), import.name.to_owned()));
                        }
                        if matches!(import.ty, wasmparser::TypeRef::Global(_)) {
                            imported_global_count += 1;
                        }
                        if let wasmparser::TypeRef::Memory(memory) = import.ty {
                            memory_imports.push((
                                import.module.to_owned(),
                                import.name.to_owned(),
                                memory,
                            ));
                        }
                        if let wasmparser::TypeRef::Table(table) = import.ty {
                            table_imports.push((
                                import.module.to_owned(),
                                import.name.to_owned(),
                                table,
                            ));
                        }
                    }
                }
                Payload::FunctionSection(_) => {
                    section_names.insert("Function".to_owned());
                }
                Payload::TableSection(section) => {
                    section_names.insert("Table".to_owned());
                    for table in section {
                        tables.push(
                            table
                                .with_context(|| {
                                    format!("Invalid table entry in {}", path.display())
                                })?
                                .ty,
                        );
                    }
                }
                Payload::MemorySection(section) => {
                    section_names.insert("Memory".to_owned());
                    for memory in section {
                        memories.push(memory.with_context(|| {
                            format!("Invalid memory entry in {}", path.display())
                        })?);
                    }
                }
                Payload::GlobalSection(section) => {
                    section_names.insert("Global".to_owned());
                    for global in section {
                        let global = global.with_context(|| {
                            format!("Invalid global entry in {}", path.display())
                        })?;
                        defined_global_i32.push(i32_const_from_expr(&global.init_expr));
                    }
                }
                Payload::TagSection(section) => {
                    section_names.insert("Tag".to_owned());
                    tag_count += section.count() as usize;
                }
                Payload::ExportSection(section) => {
                    section_names.insert("Export".to_owned());
                    for export in section {
                        let export = export.with_context(|| {
                            format!("Invalid export entry in {}", path.display())
                        })?;
                        export_names.insert(export.name.to_owned());
                        if matches!(export.kind, wasmparser::ExternalKind::Global) {
                            export_global_indices.insert(export.name.to_owned(), export.index);
                        }
                    }
                }
                Payload::StartSection { .. } => {
                    section_names.insert("Start".to_owned());
                }
                Payload::ElementSection(_) => {
                    section_names.insert("Element".to_owned());
                }
                Payload::CodeSectionStart { .. } => {
                    section_names.insert("Code".to_owned());
                }
                Payload::DataSection(section) => {
                    section_names.insert("Data".to_owned());
                    data_segment_count += section.count() as usize;
                }
                Payload::DataCountSection { .. } => {
                    section_names.insert("DataCount".to_owned());
                }
                Payload::CustomSection(reader) => {
                    section_names.insert(reader.name().to_owned());
                }
                _ => {}
            }
        }

        Ok(Self {
            path: path.to_owned(),
            bytes,
            section_names,
            export_names,
            function_imports,
            func_types,
            imported_global_count,
            defined_global_i32,
            export_global_indices,
            memories,
            memory_imports,
            tables,
            table_imports,
            data_segment_count,
            tag_count,
        })
    }

    fn exported_global_i32(&self, name: &str) -> Option<i32> {
        let index = *self.export_global_indices.get(name)?;
        let defined = index.checked_sub(self.imported_global_count)?;
        self.defined_global_i32.get(defined as usize).copied()?
    }

    fn format_sorted(names: &HashSet<String>) -> String {
        let mut sorted: Vec<_> = names.iter().cloned().collect();
        sorted.sort();
        sorted.join(", ")
    }

    fn ensure_sections(&self, expected: &[String], linker_name: &str) -> Result {
        for section_name in expected {
            ensure!(
                self.section_names.contains(section_name),
                "Expected section `{section_name}` in {linker_name} output ({}), found: {}",
                self.path.display(),
                Self::format_sorted(&self.section_names)
            );
        }
        Ok(())
    }

    fn ensure_absent_sections(&self, absent: &[String], linker_name: &str) -> Result {
        for name in absent {
            ensure!(
                !self.section_names.contains(name),
                "Section `{name}` should not exist but was found in {linker_name} output ({})",
                self.path.display()
            );
        }
        Ok(())
    }

    fn ensure_func_imports(
        &self,
        expected: &[(String, String, usize)],
        total_count: Option<usize>,
        linker_name: &str,
    ) -> Result {
        if let Some(total) = total_count {
            ensure!(
                self.function_imports.len() == total,
                "Expected {total} function import(s) in {linker_name} output ({}), found {}: {:?}",
                self.path.display(),
                self.function_imports.len(),
                self.function_imports
            );
        }
        for (module, name, count) in expected {
            let actual = self
                .function_imports
                .iter()
                .filter(|(m, n)| m == module && n == name)
                .count();
            ensure!(
                actual == *count,
                "Expected function import `{module}/{name}` count {count} in {linker_name} \
                 output ({}), found {actual} (all: {:?})",
                self.path.display(),
                self.function_imports
            );
        }
        Ok(())
    }

    fn ensure_exports(
        &self,
        expected: &[ExpectedSymtabEntry],
        absent: &HashSet<String>,
        linker_name: &str,
    ) -> Result {
        for exp in expected {
            let wasm_supported = SymtabAssertions {
                absolute_address: exp.assertions.absolute_address,
                line: exp.assertions.line,
                ..Default::default()
            };
            ensure!(
                exp.assertions == wasm_supported,
                "Symbol property assertions other than `address` and `line` are not supported for \
                 Wasm (on `{}`)",
                exp.name
            );
        }

        let found = || Self::format_sorted(&self.export_names);
        for exp in expected {
            ensure!(
                self.export_names.contains(&exp.name),
                "Expected export `{}` in {linker_name} output ({}), found: [{}]",
                exp.name,
                self.path.display(),
                found()
            );
            if let Some(expected_init) = exp.assertions.absolute_address {
                let Some(actual) = self.exported_global_i32(&exp.name) else {
                    bail!(
                        "Expected global export `{}` with i32.const {expected_init} in {linker_name} \
                         output ({}), but it is not an i32 global",
                        exp.name,
                        self.path.display()
                    );
                };
                let actual_u64 = u64::from(actual as u32);
                ensure!(
                    actual_u64 == expected_init,
                    "Expected global `{}` i32.const {expected_init} in {linker_name} output ({}), \
                     found {actual}",
                    exp.name,
                    self.path.display()
                );
            }
        }

        if expected.iter().any(|exp| exp.assertions.line.is_some()) {
            let obj = object::File::parse(self.bytes.as_slice()).context("Failed to parse Wasm")?;
            for exp in expected {
                let Some(expected_line) = exp.assertions.line else {
                    continue;
                };
                let sym = obj
                    .symbols()
                    .find(|sym| sym.name().ok() == Some(exp.name.as_str()))
                    .with_context(|| {
                        format!(
                            "Failed to find symbol `{}` in Wasm debug info ({})",
                            exp.name,
                            self.path.display()
                        )
                    })?;
                let address = sym.address();
                let actual_line = lookup_line_for_wasm_symbol(&obj, address, sym.size())
                    .with_context(|| {
                        format!("Error reading line info for `{}` (0x{address:x})", exp.name)
                    })?
                    .with_context(|| {
                        format!("Missing line info for `{}` (0x{address:x})", exp.name)
                    })?;
                ensure!(
                    actual_line == expected_line,
                    "Expected symbol `{}` to be on line {expected_line}, but it was on line \
                     {actual_line}",
                    exp.name
                );
            }
        }

        for name in absent {
            ensure!(
                !self.export_names.contains(name),
                "Export `{name}` should not exist in {linker_name} output ({}), found: [{}]",
                self.path.display(),
                found()
            );
        }
        Ok(())
    }

    fn ensure_func_type_count(&self, expected: Option<usize>, linker_name: &str) -> Result {
        let Some(expected) = expected else {
            return Ok(());
        };
        ensure!(
            self.func_types.len() == expected,
            "Expected {expected} function type(s) in {linker_name} output ({}), found {}: [{}]",
            self.path.display(),
            self.func_types.len(),
            self.func_types
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{i}:{t}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        Ok(())
    }

    // Linked modules must not repeat identical function types.
    fn ensure_func_types_unique(&self, linker_name: &str) -> Result {
        let mut seen = HashSet::new();
        for (index, ty) in self.func_types.iter().enumerate() {
            ensure!(
                seen.insert(ty.clone()),
                "Duplicate Wasm function type at type index {index} in {linker_name} output ({}): {ty}\n\
                 All entries: [{}]",
                self.path.display(),
                self.func_types
                    .iter()
                    .enumerate()
                    .map(|(i, t)| format!("{i}:{t}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        Ok(())
    }

    fn ensure_memory_import(
        &self,
        expected: Option<&ExpectedMemoryImport>,
        linker_name: &str,
    ) -> Result {
        let Some(exp) = expected else {
            return Ok(());
        };
        let matching = self
            .memory_imports
            .iter()
            .filter(|(module, name, _)| module == &exp.module && name == &exp.name)
            .exactly_one()
            .map_err(|matching| {
                error!(
                    "Expected exactly one memory import `{}/{}` in {linker_name} output ({}), \
                     found {} (all: {:?})",
                    exp.module,
                    exp.name,
                    self.path.display(),
                    matching.count(),
                    self.memory_imports
                )
            })?;
        let (_, _, actual) = matching;
        if let Some(shared) = exp.assertions.shared {
            ensure!(
                actual.shared == shared,
                "Expected memory import `{}/{}` shared={shared} in {linker_name} output ({}), \
                 found shared={}",
                exp.module,
                exp.name,
                self.path.display(),
                actual.shared
            );
        }
        if let Some(initial) = exp.assertions.initial {
            ensure!(
                actual.initial == initial,
                "Expected memory import `{}/{}` initial={initial} page(s) in {linker_name} \
                 output ({}), found initial={}",
                exp.module,
                exp.name,
                self.path.display(),
                actual.initial
            );
        }
        if let Some(max) = exp.assertions.max {
            ensure!(
                actual.maximum == Some(max),
                "Expected memory import `{}/{}` max={max} page(s) in {linker_name} output ({}), \
                 found max={:?}",
                exp.module,
                exp.name,
                self.path.display(),
                actual.maximum
            );
        }
        Ok(())
    }

    fn ensure_table_import(
        &self,
        expected: Option<&ExpectedTableImport>,
        linker_name: &str,
    ) -> Result {
        let Some(exp) = expected else {
            return Ok(());
        };
        ensure!(
            self.table_imports.len() == 1,
            "Expected exactly one table import `{}/{}` in {linker_name} output ({}), found {}",
            exp.module,
            exp.name,
            self.path.display(),
            self.table_imports.len()
        );
        let (module, name, actual) = &self.table_imports[0];
        ensure!(
            module == &exp.module && name == &exp.name,
            "Expected table import `{}/{}` in {linker_name} output ({}), found `{module}/{name}`",
            exp.module,
            exp.name,
            self.path.display()
        );
        ensure!(
            actual.element_type.is_func_ref() && !actual.shared && !actual.table64,
            "Expected a funcref table import in {linker_name} output ({}), found {actual:?}",
            self.path.display()
        );
        if let Some(initial) = exp.assertions.initial {
            ensure!(
                actual.initial == initial,
                "Expected table import `{}/{}` initial={initial} in {linker_name} output ({}), \
                 found {}",
                exp.module,
                exp.name,
                self.path.display(),
                actual.initial
            );
        }
        if let Some(max) = exp.assertions.max {
            let expected_max = match max {
                TableImportMax::None => None,
                TableImportMax::Limit(limit) => Some(limit),
            };
            ensure!(
                actual.maximum == expected_max,
                "Expected table import `{}/{}` max={expected_max:?} in {linker_name} output ({}), \
                 found {:?}",
                exp.module,
                exp.name,
                self.path.display(),
                actual.maximum
            );
        }
        Ok(())
    }

    fn ensure_shared_memory(&self, expected: bool, linker_name: &str) -> Result {
        if !expected {
            return Ok(());
        }
        ensure!(
            !self.memories.is_empty(),
            "Expected a shared memory in {linker_name} output ({}), but the module has no memory",
            self.path.display()
        );
        for (index, memory) in self.memories.iter().enumerate() {
            ensure!(
                memory.shared,
                "Expected memory {index} to be shared in {linker_name} output ({})",
                self.path.display()
            );
            ensure!(
                memory.maximum.is_some(),
                "Expected shared memory {index} to have a maximum in {linker_name} output ({})",
                self.path.display()
            );
        }
        Ok(())
    }

    fn ensure_table(&self, expected: Option<ExpectedTableMaximum>, linker_name: &str) -> Result {
        let Some(expected) = expected else {
            return Ok(());
        };
        let table = self.tables.iter().exactly_one().map_err(|tables| {
            error!(
                "Expected exactly one table in {linker_name} output ({}), found {}",
                self.path.display(),
                tables.count()
            )
        })?;
        ensure!(
            table.element_type.is_func_ref() && !table.shared && !table.table64,
            "Expected one funcref table in {linker_name} output ({}), found {table:?}",
            self.path.display()
        );
        let expected_maximum = match expected {
            ExpectedTableMaximum::Initial => Some(table.initial),
            ExpectedTableMaximum::None => None,
        };
        ensure!(
            table.maximum == expected_maximum,
            "Expected table maximum {expected_maximum:?} in {linker_name} output ({}), \
             found {:?} (initial {})",
            self.path.display(),
            table.maximum,
            table.initial
        );
        Ok(())
    }

    fn read_module_name(&self) -> Result<Option<String>> {
        for payload in wasmparser::Parser::new(0).parse_all(&self.bytes) {
            let wasmparser::Payload::CustomSection(reader) =
                payload.with_context(|| format!("Invalid Wasm module {}", self.path.display()))?
            else {
                continue;
            };
            if reader.name() != "name" {
                continue;
            }
            let wasmparser::KnownCustom::Name(names) = reader.as_known() else {
                bail!(
                    "Custom section `name` in {} is not a name section",
                    self.path.display()
                );
            };
            for subsection in names {
                let subsection = subsection
                    .with_context(|| format!("Invalid name section in {}", self.path.display()))?;
                if let wasmparser::Name::Module { name, .. } = subsection {
                    return Ok(Some(name.to_owned()));
                }
            }
        }
        Ok(None)
    }

    fn ensure_module_name(
        &self,
        expected: Option<&ExpectedModuleName>,
        linker_name: &str,
    ) -> Result {
        let Some(expected) = expected else {
            return Ok(());
        };
        let expected_name = match expected {
            ExpectedModuleName::Literal(name) => name.as_str(),
            ExpectedModuleName::OutputFileName => self
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .context("Wasm output path has no UTF-8 filename")?,
        };
        match self.read_module_name()? {
            Some(name) if name == expected_name => Ok(()),
            Some(name) => bail!(
                "Expected module name `{expected_name}` in {linker_name} output ({}), found `{name}`",
                self.path.display()
            ),
            None => bail!(
                "Expected module name `{expected_name}` in {linker_name} output ({}), found none",
                self.path.display()
            ),
        }
    }

    fn ensure_tag_count(&self, expected: Option<usize>, linker_name: &str) -> Result {
        let Some(expected) = expected else {
            return Ok(());
        };
        ensure!(
            self.tag_count == expected,
            "Expected {expected} tag(s) in {linker_name} output ({}), found {}",
            self.path.display(),
            self.tag_count
        );
        Ok(())
    }

    fn ensure_data_segment_count(&self, expected: Option<usize>, linker_name: &str) -> Result {
        let Some(expected) = expected else {
            return Ok(());
        };
        ensure!(
            self.data_segment_count == expected,
            "Expected {expected} data segment(s) in {linker_name} output ({}), found {}",
            self.path.display(),
            self.data_segment_count
        );
        Ok(())
    }

    fn read_data_segment_names(&self) -> Result<HashMap<u32, String>> {
        let mut names_map = HashMap::new();
        for payload in wasmparser::Parser::new(0).parse_all(&self.bytes) {
            let wasmparser::Payload::CustomSection(reader) =
                payload.with_context(|| format!("Invalid Wasm module {}", self.path.display()))?
            else {
                continue;
            };
            if reader.name() != "name" {
                continue;
            }
            let wasmparser::KnownCustom::Name(names) = reader.as_known() else {
                bail!(
                    "Custom section `name` in {} is not a name section",
                    self.path.display()
                );
            };
            for subsection in names {
                let subsection = subsection
                    .with_context(|| format!("Invalid name section in {}", self.path.display()))?;
                if let wasmparser::Name::Data(map) = subsection {
                    for entry in map {
                        let entry = entry.with_context(|| {
                            format!("Invalid data segment name entry in {}", self.path.display())
                        })?;
                        names_map.insert(entry.index, entry.name.to_owned());
                    }
                }
            }
        }
        Ok(names_map)
    }

    fn ensure_data_segment_names(&self, expected: &[(u32, String)], linker_name: &str) -> Result {
        if expected.is_empty() {
            return Ok(());
        }
        let actual = self.read_data_segment_names()?;
        for (index, expected_name) in expected {
            match actual.get(index) {
                Some(name) if name == expected_name => {}
                Some(name) => bail!(
                    "Expected data segment name `{expected_name}` at index {index} in \
                     {linker_name} output ({}), found `{name}`",
                    self.path.display()
                ),
                None => bail!(
                    "Expected data segment name `{expected_name}` at index {index} in \
                     {linker_name} output ({}), found none (all: {actual:?})",
                    self.path.display()
                ),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedWasmReloc {
    section: String,
    ty: String,
    symbol: Option<String>,
    addend: i64,
}

impl ExpectedWasmReloc {
    fn parse(arg: &str) -> Result<Self> {
        let mut parts = arg.split_whitespace();
        let (Some(section), Some(ty), target, None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            bail!("ExpectWasmReloc requires `section type [symbol[+addend]]`, got `{arg}`");
        };
        let (symbol, addend) = match target.and_then(|target| target.split_once('+')) {
            Some((symbol, addend)) => (Some(symbol), addend.parse()?),
            None => (target, 0),
        };
        Ok(Self {
            section: section.to_owned(),
            ty: ty.to_owned(),
            symbol: symbol.map(str::to_owned),
            addend,
        })
    }
}

/// The parts of a module that its `linking` and `reloc.*` sections refer to.
#[derive(Default)]
struct WasmRelocInfo<'data> {
    /// Name of each section and the file offset that its relocations are relative to.
    sections: Vec<(String, usize)>,
    symbols: Vec<wasmparser::SymbolInfo<'data>>,
    relocs: Vec<(u32, wasmparser::RelocationEntry)>,
    function_import_count: u32,
    function_ranges: Vec<Range<u32>>,
    /// Address and size of each data segment.
    segments: Vec<(u32, usize)>,
    segment_info_count: usize,
    table_slots: HashMap<u32, u32>,
}

impl<'data> WasmRelocInfo<'data> {
    fn parse(bytes: &'data [u8]) -> Result<Self> {
        use wasmparser::KnownCustom;
        use wasmparser::Linking;
        use wasmparser::Payload;

        let mut info = Self::default();
        for payload in wasmparser::Parser::new(0).parse_all(bytes) {
            let payload = payload?;
            if let Some((_, range)) = payload.as_section() {
                let (name, start) = match &payload {
                    Payload::CodeSectionStart { .. } => ("CODE", range.start),
                    Payload::DataSection(_) => ("DATA", range.start),
                    Payload::CustomSection(custom) => (custom.name(), custom.data_offset()),
                    _ => ("", range.start),
                };
                info.sections.push((name.to_owned(), start as usize));
            }
            match payload {
                Payload::ImportSection(section) => {
                    for import in section.into_imports() {
                        if matches!(import?.ty, wasmparser::TypeRef::Func(_)) {
                            info.function_import_count += 1;
                        }
                    }
                }
                Payload::ElementSection(section) => {
                    for element in section {
                        let element = element?;
                        let wasmparser::ElementKind::Active { offset_expr, .. } = element.kind
                        else {
                            continue;
                        };
                        let wasmparser::ElementItems::Functions(functions) = element.items else {
                            continue;
                        };
                        let first = i32_const_from_expr(&offset_expr)
                            .context("Element segment without a constant offset")?;
                        for (slot, function) in (first as u32..).zip(functions) {
                            info.table_slots.insert(function?, slot);
                        }
                    }
                }
                Payload::CodeSectionEntry(body) => {
                    let range = body.range();
                    info.function_ranges
                        .push(range.start as u32..range.end as u32);
                }
                Payload::DataSection(section) => {
                    for segment in section {
                        let segment = segment?;
                        let address = match &segment.kind {
                            wasmparser::DataKind::Active { offset_expr, .. } => {
                                i32_const_from_expr(offset_expr)
                                    .context("Data segment without a constant offset")?
                            }
                            wasmparser::DataKind::Passive => 0,
                        };
                        info.segments.push((address as u32, segment.data.len()));
                    }
                }
                Payload::CustomSection(custom) => match custom.as_known() {
                    KnownCustom::Linking(linking) => {
                        for subsection in linking.subsections() {
                            match subsection? {
                                Linking::SymbolTable(symbols) => {
                                    info.symbols = symbols.into_iter().collect::<Result<_, _>>()?;
                                }
                                Linking::SegmentInfo(segments) => {
                                    info.segment_info_count = segments.count() as usize;
                                }
                                _ => {}
                            }
                        }
                    }
                    KnownCustom::Reloc(relocs) => {
                        for reloc in relocs.entries() {
                            info.relocs.push((relocs.section_index(), reloc?));
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        ensure!(
            info.segment_info_count == info.segments.len(),
            "{} data segments, but info for {}",
            info.segments.len(),
            info.segment_info_count
        );
        Ok(info)
    }

    fn reloc_section(&self, section_index: u32) -> Result<&(String, usize)> {
        self.sections
            .get(section_index as usize)
            .with_context(|| format!("Relocations for missing section {section_index}"))
    }

    /// The name of the relocation's symbol, or `None` for the types that don't have one.
    fn target_name(&self, reloc: &wasmparser::RelocationEntry) -> Result<Option<&str>> {
        use wasmparser::SymbolInfo;

        if reloc.ty == wasmparser::RelocationType::TypeIndexLeb {
            return Ok(None);
        }
        Ok(match self.symbol(reloc)? {
            SymbolInfo::Data { name, .. } => Some(name),
            SymbolInfo::Func { name, .. }
            | SymbolInfo::Global { name, .. }
            | SymbolInfo::Event { name, .. }
            | SymbolInfo::Table { name, .. } => *name,
            SymbolInfo::Section { section, .. } => Some(&self.reloc_section(*section)?.0),
        })
    }

    fn symbol(&self, reloc: &wasmparser::RelocationEntry) -> Result<&wasmparser::SymbolInfo<'_>> {
        self.symbols
            .get(reloc.index as usize)
            .with_context(|| format!("{reloc:?} refers to a missing symbol"))
    }

    /// Checks that the relocated place has the value that the relocation says.
    fn verify(
        &self,
        bytes: &[u8],
        section_index: u32,
        reloc: &wasmparser::RelocationEntry,
    ) -> Result {
        use wasmparser::RelocationType;
        use wasmparser::SymbolFlags;
        use wasmparser::SymbolInfo;

        let place = &bytes[self.reloc_section(section_index)?.1 + reloc.offset as usize..];
        let is_i32 = matches!(
            reloc.ty,
            RelocationType::TableIndexI32
                | RelocationType::MemoryAddrI32
                | RelocationType::FunctionOffsetI32
                | RelocationType::GlobalIndexI32
                | RelocationType::SectionOffsetI32
        );
        let actual = if is_i32 {
            u32::from_le_bytes(place[..4].try_into()?)
        } else {
            ensure!(
                place[..4].iter().all(|byte| byte & 0x80 != 0) && place[4] & 0x80 == 0,
                "{reloc:?} isn't at a padded LEB128"
            );
            place[..5]
                .iter()
                .rev()
                .fold(0, |value, byte| (value << 7) | u32::from(byte & 0x7f))
        };

        let base = if reloc.ty == RelocationType::TypeIndexLeb {
            reloc.index
        } else {
            match (reloc.ty, self.symbol(reloc)?) {
                (
                    RelocationType::TableIndexSleb | RelocationType::TableIndexI32,
                    SymbolInfo::Func { index, .. },
                ) => *self
                    .table_slots
                    .get(index)
                    .with_context(|| format!("Function {index} isn't in the table"))?,
                (RelocationType::FunctionOffsetI32, SymbolInfo::Func { index, .. }) => {
                    let function = &self.function_ranges
                        [index.checked_sub(self.function_import_count).unwrap() as usize];
                    let (_, code_start) = self
                        .sections
                        .iter()
                        .find(|(name, _)| name == "CODE")
                        .context("Missing code section")?;
                    function.start - *code_start as u32
                }
                (RelocationType::FunctionIndexLeb, SymbolInfo::Func { index, .. })
                | (
                    RelocationType::GlobalIndexLeb | RelocationType::GlobalIndexI32,
                    SymbolInfo::Global { index, .. },
                )
                | (RelocationType::TableNumberLeb, SymbolInfo::Table { index, .. })
                | (RelocationType::EventIndexLeb, SymbolInfo::Event { index, .. }) => *index,
                (RelocationType::SectionOffsetI32, SymbolInfo::Section { .. }) => 0,
                (
                    RelocationType::MemoryAddrLeb
                    | RelocationType::MemoryAddrSleb
                    | RelocationType::MemoryAddrI32,
                    SymbolInfo::Data { flags, symbol, .. },
                ) => match symbol {
                    Some(symbol) if flags.contains(SymbolFlags::ABSOLUTE) => symbol.offset,
                    Some(symbol) => {
                        let (address, size) = *self
                            .segments
                            .get(symbol.index as usize)
                            .context("Data symbol in a missing segment")?;
                        ensure!(
                            (symbol.offset + symbol.size) as usize <= size,
                            "Data symbol extends past the end of its segment"
                        );
                        address + symbol.offset
                    }
                    None => 0,
                },
                (_, symbol) => bail!("Unexpected symbol {symbol:?}"),
            }
        };
        let expected = base.wrapping_add_signed(reloc.addend as i32);
        ensure!(
            actual == expected,
            "The relocated value is {actual}, but should be {expected}"
        );
        Ok(())
    }
}

impl WasmModuleInfo {
    fn ensure_relocs(&self, expected: &[ExpectedWasmReloc], linker_name: &str) -> Result {
        if expected.is_empty() {
            return Ok(());
        }
        let context = || format!("In {linker_name} output ({})", self.path.display());
        let info = WasmRelocInfo::parse(&self.bytes).with_context(context)?;
        let mut actual = Vec::with_capacity(info.relocs.len());
        for (section_index, reloc) in &info.relocs {
            info.verify(&self.bytes, *section_index, reloc)
                .with_context(|| format!("Wrong relocation {reloc:?}"))
                .with_context(context)?;
            actual.push(ExpectedWasmReloc {
                section: info.reloc_section(*section_index)?.0.clone(),
                ty: format!("{:?}", reloc.ty),
                symbol: info.target_name(reloc)?.map(str::to_owned),
                addend: reloc.addend,
            });
        }
        for expected in expected {
            ensure!(
                actual.contains(expected),
                "Expected {expected:?} in {linker_name} output ({}), found: {actual:#?}",
                self.path.display()
            );
        }
        Ok(())
    }
}

#[derive(Default)]
struct DwarfValues {
    address: Option<u64>,
    frame_base_global: Option<u64>,
}

fn lookup_dwarf_values<'expected>(
    obj: &object::File,
    expected: &'expected [ExpectedDwarfValue],
) -> Result<HashMap<&'expected str, Option<DwarfValues>>> {
    let load_section = |id: gimli::SectionId| -> Result<std::borrow::Cow<[u8]>> {
        match obj.section_by_name(id.name()) {
            Some(section) => section
                .uncompressed_data()
                .map_err(|e| libwild::error::Error::from(format!("Failed to read section: {e}"))),
            None => Ok(std::borrow::Cow::Borrowed(&[])),
        }
    };

    let dwarf_sections = gimli::DwarfSections::load(&load_section)?;

    let borrow_section: &dyn for<'a> Fn(
        &'a std::borrow::Cow<[u8]>,
    ) -> gimli::EndianSlice<'a, gimli::LittleEndian> =
        &|section| gimli::EndianSlice::new(section, gimli::LittleEndian);

    let dwarf = dwarf_sections.borrow(borrow_section);

    let mut found: HashMap<_, _> = expected
        .iter()
        .map(|exp| (exp.name.as_str(), None))
        .collect();
    let mut iter = dwarf.units();
    while let Some(header) = iter.next()? {
        let unit = dwarf.unit(header)?;
        let mut entries = unit.entries();
        while let Some(entry) = entries.next_dfs()? {
            if let Some(value) = entry.attr_value(gimli::DW_AT_ranges)
                && let Some(mut ranges) = dwarf.attr_ranges(&unit, value)?
            {
                while ranges.next()?.is_some() {}
            }

            if let Some(value) = entry.attr_value(gimli::DW_AT_location)
                && let Some(mut locations) = dwarf.attr_locations(&unit, value)?
            {
                while locations.next()?.is_some() {}
            }

            if !matches!(
                entry.tag(),
                gimli::DW_TAG_subprogram
                    | gimli::DW_TAG_variable
                    | gimli::DW_TAG_template_value_parameter
            ) {
                continue;
            }
            let Some(name_attr) = entry.attr_value(gimli::DW_AT_name) else {
                continue;
            };
            let name = dwarf.attr_string(&unit, name_attr)?;
            let name = name.to_string_lossy();
            let Some(value) = found.get_mut(name.as_ref()) else {
                continue;
            };

            if value.is_some() {
                continue;
            }

            if matches!(
                entry.attr_value(gimli::DW_AT_declaration),
                Some(gimli::AttributeValue::Flag(true))
            ) {
                continue;
            }

            let mut values = DwarfValues::default();
            if entry.tag() == gimli::DW_TAG_subprogram {
                if let Some(low_pc) = entry.attr_value(gimli::DW_AT_low_pc) {
                    values.address = dwarf.attr_address(&unit, low_pc)?;
                }
            } else if let Some(gimli::AttributeValue::Exprloc(expr)) =
                entry.attr_value(gimli::DW_AT_location)
            {
                values.address = dwarf_expr_address(&dwarf, &unit, expr)?;
            }
            if let Some(gimli::AttributeValue::Exprloc(expr)) =
                entry.attr_value(gimli::DW_AT_frame_base)
            {
                values.frame_base_global = dwarf_expr_frame_base_global(&unit, expr)?;
            }
            *value = Some(values);
        }
    }

    validate_dwarf_tables(&dwarf, obj)?;
    Ok(found)
}

fn validate_dwarf_tables(
    dwarf: &gimli::Dwarf<gimli::EndianSlice<'_, gimli::LittleEndian>>,
    obj: &object::File,
) -> Result {
    use gimli::Reader as _;
    use gimli::Section as _;
    use gimli::UnwindSection as _;

    let address_size = if obj.is_64() { 8 } else { 4 };
    let mut offset = 0;

    while offset < dwarf.debug_line.reader().len() {
        let program =
            dwarf
                .debug_line
                .program(gimli::DebugLineOffset(offset), address_size, None, None)?;
        let header = program.header();
        offset +=
            header.unit_length() + usize::from(header.encoding().format.initial_length_size());
        let mut rows = program.rows();

        while rows.next_row()?.is_some() {}
    }

    let mut headers = dwarf.debug_addr.headers();

    while let Some(header) = headers.next()? {
        let mut entries = header.entries();

        while entries.next()?.is_some() {}
    }

    if let Some(section) = obj.section_by_name(".debug_frame") {
        let data = section.uncompressed_data()?;
        let mut frame = gimli::DebugFrame::new(&data, gimli::LittleEndian);
        frame.set_address_size(address_size);
        let bases = gimli::BaseAddresses::default();
        let mut entries = frame.entries(&bases);

        while let Some(entry) = entries.next()? {
            match entry {
                gimli::CieOrFde::Cie(cie) => {
                    let mut instructions = cie.instructions(&frame, &bases);

                    while instructions.next()?.is_some() {}
                }
                gimli::CieOrFde::Fde(fde) => {
                    let fde = fde.parse(gimli::DebugFrame::cie_from_offset)?;
                    let mut instructions = fde.instructions(&frame, &bases);

                    while instructions.next()?.is_some() {}
                }
            }
        }
    }

    Ok(())
}

fn dwarf_expr_address<R: gimli::Reader>(
    dwarf: &gimli::Dwarf<R>,
    unit: &gimli::Unit<R>,
    expr: gimli::Expression<R>,
) -> Result<Option<u64>> {
    let mut ops = expr.operations(unit.encoding());
    while let Some(op) = ops.next()? {
        match op {
            gimli::Operation::Address { address } => return Ok(Some(address)),
            gimli::Operation::AddressIndex { index } => {
                return Ok(Some(dwarf.address(unit, index)?));
            }
            _ => {}
        }
    }
    Ok(None)
}

fn dwarf_expr_frame_base_global<R: gimli::Reader>(
    unit: &gimli::Unit<R>,
    expr: gimli::Expression<R>,
) -> Result<Option<u64>> {
    let mut ops = expr.operations(unit.encoding());
    while let Some(op) = ops.next()? {
        if let gimli::Operation::WasmGlobal { index } = op {
            return Ok(Some(u64::from(index)));
        }
    }
    Ok(None)
}

fn validate_wasm(wasm_file: &Path, linker_name: &str) -> Result {
    let output = Command::new("wasm-tools")
        .arg("validate")
        .arg(wasm_file)
        .output()
        .context("Failed to run wasm-tools validate")?;
    ensure!(
        output.status.success(),
        "wasm-tools validate failed for {} output ({}):\n{}",
        linker_name,
        wasm_file.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

fn run_wasm_with_wasmtime(
    wasm_file: &Path,
    linker_name: &str,
    invoke: Option<&str>,
    runner: Option<&Path>,
    preloads: &[(String, PathBuf)],
) -> Result {
    let mut command = Command::new("wasmtime");
    command.arg("run");
    command.args(["-W", "threads,shared-memory"]);
    if let Some(func) = invoke {
        command.arg("--invoke").arg(func);
    }
    for (name, path) in preloads {
        command
            .arg("--preload")
            .arg(format!("{name}={}", path_to_str(path)?));
    }
    if let Some(runner) = runner {
        command
            .arg("--preload")
            .arg(format!("test={}", path_to_str(wasm_file)?))
            .arg(runner);
    } else {
        command.arg(wasm_file);
    }
    let output = command.output().context("Failed to run wasmtime")?;
    ensure!(
        output.status.success(),
        "wasmtime execution of {} output failed (exit={:?}):\nstdout: {}\nstderr: {}",
        linker_name,
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

/// Set this variable to a non-empty value to check that the current platform meets the requirements
/// for running all tests.
const FULL_PLATFORM_REQUIRED_VAR: &str = "WILD_VERIFY_PLATFORM_REQUIREMENTS";

const TEST_TIMEOUT_VAR: &str = "WILD_TEST_TIMEOUT";

type Result<T = (), E = libwild::error::Error> = core::result::Result<T, E>;
type ElfFile64<'data> = object::read::elf::ElfFile64<'data, LittleEndian>;

const TEMPLATE_PLACEHOLDER: &str = "$O";
const TEMPLATE_OUT_DIR_PLACEHOLDER: &str = "$OUT_DIR";
const TEMPLATE_WASI_SYSROOT_PLACEHOLDER: &str = "$WASI_SYSROOT";

/// Returns the wasi-libc sysroot if available.
///
/// Expected layout: `{sysroot}/lib/wasm32-wasi/libc.a` and `{sysroot}/include/wasm32-wasi/`.
fn wasi_sysroot() -> Option<PathBuf> {
    let mut candidates = std::env::var_os("WASI_SYSROOT")
        .map(PathBuf::from)
        .into_iter()
        .chain(std::iter::once(PathBuf::from("/usr")));

    candidates.find(|root| root.join("lib/wasm32-wasi/libc.a").exists())
}

fn wasi_sysroot_path_str() -> String {
    wasi_sysroot()
        .unwrap_or_else(|| PathBuf::from("/usr"))
        .to_str()
        .expect("WASI_SYSROOT must be valid UTF-8")
        .to_owned()
}

fn expand_test_arg_placeholders(arg: &str, config: &Config) -> String {
    arg.replace(
        TEMPLATE_OUT_DIR_PLACEHOLDER,
        &config.build_dir().display().to_string(),
    )
    .replace(TEMPLATE_WASI_SYSROOT_PLACEHOLDER, &wasi_sysroot_path_str())
}

fn base_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn build_dir() -> PathBuf {
    std::env::var("WILD_TEST_BUILD_DIR").map_or(base_dir().join("tests/build"), PathBuf::from)
}

#[derive(Debug, Clone)]
struct ProgramInputs {
    source_file: PathBuf,
}

#[derive(Debug)]
struct Program<'a> {
    link_output: LinkOutput,
    assertions: &'a Assertions,
    shared_objects: Vec<LinkerInput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Linker {
    Wild,
    ThirdParty(ThirdPartyLinker),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LinkerCatalog {
    available: Vec<Linker>,
    unavailable: Vec<UnavailableLinker>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UnavailableLinker {
    gcc_name: &'static str,
    reason: String,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum IntermediateKind {
    Shared,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ThirdPartyLinker {
    name: &'static str,
    gcc_name: &'static str,
    path: PathBuf,
    cross_paths: HashMap<Architecture, PathBuf>,
    direct_args: Vec<OsString>,
    enabled_by_default: bool,
}

impl Linker {
    fn path(&self, cross_arch: Option<Architecture>) -> &Path {
        match self {
            Linker::Wild => wild_path(),
            Linker::ThirdParty(info) => cross_arch
                .and_then(|arch| info.cross_paths.get(&arch))
                .unwrap_or(&info.path),
        }
    }

    fn link_intermediate(
        &self,
        objects: &[BuiltObject],
        so_path: &Path,
        config: &Config,
        cross_arch: Option<Architecture>,
        kind: IntermediateKind,
    ) -> Result<LinkerInput> {
        let mut linker_args = config.linker_args.clone();

        linker_args
            .args
            .extend(config.linker_so_args.args.iter().cloned());

        linker_args
            .args
            .push(config.platform.arg_for_intermediate(kind)?.to_owned());

        let mut command = LinkCommand::new(
            self,
            &objects.iter().flat_map(|o| o.inputs()).collect_vec(),
            so_path,
            &linker_args,
            config,
            cross_arch,
            false,
        )?;

        if !command.can_skip() {
            // Clear properties that should only apply to the final link, not to intermediate
            // artefacts like shared objects.
            let mut config = config.clone();
            config.expect_stderr = Vec::new();
            config.expect_stdout = Vec::new();
            config.should_error = false;

            let messages = command.run(&config)?;
            command.write_messages(&messages)?;
            command.write_input_hashes()?;
        }

        let messages = command.read_messages()?;
        Ok(LinkerInput::with_command(
            so_path.to_owned(),
            command,
            messages,
        ))
    }

    fn is_wild(&self) -> bool {
        *self == Linker::Wild
    }

    fn name(&self) -> &str {
        match self {
            Linker::Wild => "wild",
            Linker::ThirdParty(l) => l.name,
        }
    }

    fn enabled_by_default(&self) -> bool {
        match self {
            Linker::Wild => true,
            Linker::ThirdParty(l) => l.enabled_by_default,
        }
    }

    fn is_lld(&self) -> bool {
        self.name() == "lld"
    }

    fn is_bfd(&self) -> bool {
        self.gcc_name() == "bfd"
    }

    fn gcc_name(&self) -> &str {
        match self {
            Linker::Wild => "wild",
            Linker::ThirdParty(third_party_linker) => third_party_linker.gcc_name,
        }
    }
}

fn wild_path() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_wild"))
}

#[derive(Debug)]
struct LinkOutput {
    binary: PathBuf,
    command: LinkCommand,
    linker_used: Linker,
    messages: LinkerMessages,
}

#[derive(Debug, Default, Clone)]
struct LinkerMessages {
    stdout: String,
    stderr: String,
}

#[derive(Debug)]
struct LinkCommand {
    command: Command,
    input_commands: Vec<LinkCommand>,
    linker: Linker,
    invocation_mode: LinkerInvocationMode,
    opt_save_dir: Option<PathBuf>,
    output_path: PathBuf,
    inputs: Vec<LinkerInput>,
    config: Config,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkerInvocationMode {
    /// We just call the linker directly. This means that we won't be linking against libc.
    Direct,

    /// We invoke the linker by calling the C compiler and getting it to call the linker. The C
    /// compiler will by default add linker arguments to cause libc to be linked.
    Cc,

    /// We invoke a shell script which invokes the linker. The shell script will have been written
    /// by previously running wild with WILD_SAVE_DIR set.
    Script,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, EnumString, Display)]
#[strum(serialize_all = "snake_case")]
enum Architecture {
    X86_64,
    #[strum(serialize = "aarch64")]
    AArch64,
    #[strum(serialize = "riscv64")]
    RiscV64,
    #[strum(serialize = "loongarch64")]
    LoongArch64,
    #[strum(serialize = "ppc64le")]
    Ppc64,
    #[strum(serialize = "riscv32")]
    RiscV32,
    #[strum(serialize = "i686", serialize = "i386")]
    I386,
    #[strum(serialize = "wasm32")]
    Wasm32,
}

const ALL_ARCHITECTURES: &[Architecture] = &[
    Architecture::X86_64,
    Architecture::AArch64,
    Architecture::RiscV64,
    Architecture::LoongArch64,
    Architecture::Ppc64,
    Architecture::RiscV32,
    Architecture::I386,
];

impl Architecture {
    fn elf_emulation_name(self) -> &'static str {
        match self {
            Architecture::X86_64 => "elf_x86_64",
            Architecture::AArch64 => "aarch64elf",
            Architecture::RiscV64 => "elf64lriscv",
            Architecture::LoongArch64 => "elf64loongarch",
            Architecture::Ppc64 => "elf64lppc",
            Architecture::RiscV32 => "elf32lriscv",
            Architecture::I386 => "elf_i386",
            Architecture::Wasm32 => panic!("Wasm has no ELF emulation name"),
        }
    }

    fn mingw_emulation_name(self) -> &'static str {
        match self {
            Architecture::X86_64 => "i386pep",
            _ => panic!("Unsupported architecture {self} for MinGW"),
        }
    }

    /// The architecture prefix used in target triples / cross-toolchain names. This differs from
    /// the short name (`Display`) for ppc64le and i386, whose triple prefixes are `powerpc64le` and
    /// `i686` respectively.
    fn triple_arch(self) -> String {
        match self {
            Architecture::Ppc64 => "powerpc64le".to_owned(),
            Architecture::I386 => "i686".to_owned(),
            _ => self.to_string(),
        }
    }

    fn darwin_arch_name(self) -> &'static str {
        match self {
            Architecture::AArch64 => "arm64",
            _ => panic!("Unsupported architecture {self} for darwin"),
        }
    }

    fn default_target_triple(self, platform: PlatformKind) -> String {
        match platform {
            PlatformKind::Elf => {
                if cfg!(target_os = "freebsd") {
                    format!("{}-unknown-freebsd", self.triple_arch())
                } else {
                    format!("{}-unknown-linux-gnu", self.triple_arch())
                }
            }
            PlatformKind::MachO => format!("{}-apple-darwin", self.darwin_arch_name()),
            PlatformKind::MinGW => format!("{}-w64-mingw32", self.triple_arch()),
            PlatformKind::Wasm => "wasm32".to_owned(),
        }
    }

    fn default_target_triple_rustc(self, platform: PlatformKind) -> String {
        match (platform, self) {
            (PlatformKind::Elf, Architecture::RiscV64) => "riscv64gc-unknown-linux-gnu".to_string(),
            (PlatformKind::Wasm, _) => "wasm32-wasip1".to_string(),
            _ => self.default_target_triple(platform),
        }
    }

    fn cross_triplet(self) -> String {
        let arch = self.triple_arch();
        let suse_triplet = format!("{arch}-suse-linux");
        if std::path::Path::new(&format!("/usr/{suse_triplet}/sys-root")).exists() {
            return suse_triplet;
        }
        format!("{arch}-linux-gnu")
    }

    fn get_cross_sysroot_path(self) -> String {
        let triplet = self.cross_triplet();
        if triplet.ends_with("-suse-linux") {
            format!("/usr/{triplet}/sys-root")
        } else {
            format!("/usr/{triplet}")
        }
    }

    fn uses_multilib_fallback(self) -> bool {
        self == Architecture::I386
            && get_host_architecture() == Architecture::X86_64
            && find_bin(&[&format!("{}-gcc", self.cross_triplet())]).is_err()
    }

    /// Returns the CPU model that qemu should emulate, or `None` to use qemu's default.
    fn qemu_cpu(self) -> Option<&'static str> {
        match self {
            // qemu defaults to POWER9, which can't run tests that use Power ISA 3.1 instructions.
            Architecture::Ppc64 => Some("power10"),
            _ => None,
        }
    }

    /// Returns extra library directories that should be added to `LD_LIBRARY_PATH` when running
    /// binaries under qemu.
    fn qemu_extra_lib_paths(self) -> Vec<String> {
        let triplet = self.cross_triplet();
        let gcc_base = format!("/usr/lib64/gcc/{triplet}");
        let Ok(entries) = std::fs::read_dir(&gcc_base) else {
            return Vec::new();
        };

        entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.join("libstdc++.so.6").exists() {
                    path.to_str().map(|s| s.to_owned())
                } else {
                    None
                }
            })
            .collect()
    }

    fn requires_gcc_install_dir(self) -> Option<PathBuf> {
        if self != Architecture::RiscV32 {
            return None;
        }
        std::fs::read_dir(format!("/usr/lib/gcc/{}", self.cross_triplet()))
            .ok()?
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .max()
    }

    fn parse(name: &str) -> Result<Architecture> {
        Self::from_str(name).with_context(|| format!("Unknown arch '{name}'"))
    }
}

fn dynamic_linker_path(cross_arch: Option<Architecture>) -> &'static str {
    match cross_arch {
        None => host_dynamic_linker_cached(),
        Some(Architecture::X86_64) => "/lib64/ld-linux-x86-64.so.2",
        Some(Architecture::AArch64) => "/lib/ld-linux-aarch64.so.1",
        Some(Architecture::RiscV64) => "/lib/ld-linux-riscv64-lp64d.so.1",
        Some(Architecture::LoongArch64) => "/lib/ld-linux-loongarch-lp64d.so.1",
        Some(Architecture::Ppc64) => "/lib64/ld64.so.2",
        Some(Architecture::RiscV32) => "/lib/ld-linux-riscv32-ilp32d.so.1",
        Some(Architecture::I386) => "/lib/ld-linux.so.2",
        Some(Architecture::Wasm32) => panic!("Wasm has no dynamic linker"),
    }
}

/// Returns the dynamic linker shared object that appears to be used on the host platform. This is
/// determined by trying various binaries that are likely to be dynamically linked starting with our
/// own binary.
fn host_dynamic_linker_cached() -> &'static str {
    static VALUE: OnceLock<String> = OnceLock::new();
    let value = VALUE.get_or_init(|| {
        [
            "/proc/self/exe",
            "/bin/true",
            "/bin/ls",
            "/usr/bin/ls",
            "/bin/less",
        ]
        .into_iter()
        .find_map(get_dynamic_linker)
        .expect("Failed to find a suitable host dynamically linked binary")
    });
    value.as_str()
}

/// Returns the dynamic linker used by the specified binary or None if it doesn't exist or isn't
/// dynamically linked.
fn get_dynamic_linker(path: impl AsRef<Path>) -> Option<String> {
    let file_bytes = std::fs::read(path.as_ref()).ok()?;
    let file = ElfFile64::parse(&*file_bytes).ok()?;

    let interp_header = file
        .elf_program_headers()
        .iter()
        .find(|header| header.p_type(LittleEndian) == object::elf::PT_INTERP)?;

    let mut interp_data = interp_header
        .data(LittleEndian, file.data())
        .ok()?
        .to_owned();

    // Remove null terminator.
    interp_data.pop();

    String::from_utf8(interp_data.clone()).ok()
}

#[allow(unreachable_code)]
fn get_host_architecture() -> Architecture {
    #[cfg(target_arch = "x86_64")]
    {
        Architecture::X86_64
    }
    #[cfg(target_arch = "aarch64")]
    {
        Architecture::AArch64
    }
    #[cfg(target_arch = "riscv64")]
    {
        Architecture::RiscV64
    }
    #[cfg(target_arch = "loongarch64")]
    {
        Architecture::LoongArch64
    }
    #[cfg(all(target_arch = "powerpc64", target_endian = "little"))]
    {
        Architecture::Ppc64
    }
    #[cfg(target_arch = "riscv32")]
    {
        Architecture::RiscV32
    }
    #[cfg(target_arch = "x86")]
    {
        Architecture::I386
    }
}

fn is_host_debian_based() -> bool {
    matches!(
        os_info::get().os_type(),
        os_info::Type::Debian | os_info::Type::Ubuntu | os_info::Type::Pop
    )
}

fn is_musl_used() -> bool {
    os_info::get().os_type() == os_info::Type::Alpine
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Config {
    /// The directory containing the test sources.
    test_src_dir: PathBuf,

    platform: PlatformKind,
    arch: Architecture,
    test_name: String,
    config_name: String,
    variant_num: Option<u32>,
    assertions: Assertions,
    expected_instructions: Vec<ExpectedInstructions>,
    linker_driver: LinkerDriver,
    linker_args: ArgumentSet,
    post_linker_args: ArgumentSet,
    linker_so_args: ArgumentSet,
    wild_extra_linker_args: ArgumentSet,
    linker_env: HashMap<String, String>,
    linker_working_directory: Option<String>,
    in_memory_file_system: bool,
    compiler_args: ArgumentSet,
    compiler_so_args: ArgumentSet,
    diff_ignore: Vec<String>,
    reference_linkers: Option<Vec<String>>,
    cross_enabled: bool,
    section_equiv: Vec<(String, String)>,
    is_abstract: bool,
    build_steps: Vec<BuildStep>,
    incremental_batches: Vec<IncrementalBatch>,
    incremental_options: libwild::incremental::Options,
    compiler: String,
    should_diff: bool,
    diff_match_any: bool,
    should_run: bool,
    run_dyn_sym: Option<String>,
    wasm_runner: Option<PathBuf>,
    wasm_preloads: Vec<(String, PathBuf)>,
    should_error: bool,
    expect_stderr: Vec<ErrorMatcher>,
    expect_stdout: Vec<ErrorMatcher>,
    active_malfunction: Option<String>,
    support_architectures: Vec<Architecture>,
    requires_glibc: bool,
    requires_glibc_version: Option<String>,
    requires_sframe_backtrace: bool,
    requires_transparent_huge_pages: bool,
    requires_compiler_flags: Vec<String>,
    requires_linker_flags: Vec<String>,
    requires_nightly_rustc: bool,
    requires_wasi_libc: bool,
    requires_zstd_compression: bool,
    auto_add_objects: bool,
    remove_sections: Vec<String>,
    rustc_channel: RustcChannel,
    requires_rust_musl: bool,
    requires_linker_plugin: bool,
    requires_llvm_lto: Option<bool>,
    test_update_in_place: bool,
    test_hard_links: bool,
    test_output_is_input: bool,
    test_running_output: bool,
    test_output_to_dev_null: bool,
    test_relink_after_run: bool,
    test_only_keep_debug: bool,
    test_config: TestConfig,
    tracked_files: Vec<PathBuf>,
    so_single_linker: Option<Linker>,
    available_linkers: Vec<Linker>,
    unavailable_linkers: Vec<UnavailableLinker>,
    driver_mode: Option<DriverMode>,
}

/// These configs are used by the config file specified in `$WILD_TEST_CONFIG`
#[derive(serde::Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct TestConfig {
    #[serde(default)]
    rustc_channel: RustcChannel,

    #[serde(default)]
    qemu_arch: Vec<Architecture>,

    #[serde(default)]
    allow_rust_musl_target: bool,

    /// Extra ignore directives. This can be handy if you're running on a system with say an older
    /// version of GNU ld that doesn't perform certain optimisations.
    #[serde(default)]
    diff_ignore: Vec<String>,

    /// Run the diffing component of each test. By default, diffs are skipped.
    /// Enable this to verify that wild produces output matching other linkers.
    #[serde(default)]
    run_all_diffs: bool,

    /// A list of external tests to ignore. Expected values are filenames not full paths.
    #[serde(default)]
    ignore_external_tests: Vec<String>,

    #[serde(default = "default_llvm_tools_dir")]
    llvm_tools_dir: PathBuf,

    wineserver_path: Option<PathBuf>,

    #[serde(default = "default_test_binary_timeout")]
    test_binary_timeout: Option<Duration>,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, Debug, Default)]
#[serde(rename_all = "snake_case")]
enum RustcChannel {
    /// Use whatever rustc is on the path and don't override the toolchain. Can be used without
    /// rustup.
    #[default]
    Default,

    Stable,

    Beta,

    /// Use the nightly toolchain. This enables nightly-only tests, including those that use the
    /// cranelift backed. It thus requires that the cranelift backend is installed.
    Nightly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString, Default)]
#[strum(serialize_all = "snake_case")]
enum Mode {
    Dynamic,
    #[default]
    Static,
    Unspecified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlatformKind {
    Elf,
    MachO,
    MinGW,
    Wasm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct DirectConfig {
    mode: Option<Mode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString, VariantNames)]
#[strum(serialize_all = "kebab-case")]
enum DriverMode {
    SaveDirResponse,
}

#[derive(Clone, Copy, Debug, Display, PartialEq, Eq, EnumString)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
#[repr(u32)]
enum ProgramHeaderType {
    Dynamic = object::elf::PT_DYNAMIC.0,
    Interp = object::elf::PT_INTERP.0,
    GnuEhFrame = object::elf::PT_GNU_EH_FRAME.0,
    GnuProperty = object::elf::PT_GNU_PROPERTY.0,
    GnuRelro = object::elf::PT_GNU_RELRO.0,
    GnuStack = object::elf::PT_GNU_STACK.0,
    Load = object::elf::PT_LOAD.0,
    Note = object::elf::PT_NOTE.0,
    Null = object::elf::PT_NULL.0,
    Phdr = object::elf::PT_PHDR.0,
    Tls = object::elf::PT_TLS.0,
    RiscvAttributes = object::elf::PT_RISCV_ATTRIBUTES.0,
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
    struct ProgramHeaderFlags: u32 {
        const X = object::elf::PF_X.0;
        const W = object::elf::PF_W.0;
        const R = object::elf::PF_R.0;
    }
}

impl ProgramHeaderFlags {
    fn deserialize<'de, D>(d: D) -> Result<Option<Self>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(d)?;

        let mut flags = Self::empty();

        for c in s.chars() {
            match c {
                'R' => flags |= Self::R,
                'W' => flags |= Self::W,
                'X' => flags |= Self::X,
                _ => {
                    return Err(serde::de::Error::custom(
                        "Invalid character in ProgramHeaderFlags",
                    ));
                }
            }
        }

        Ok(Some(flags))
    }
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
    struct SectionFlags: u64 {
        const W = object::elf::SHF_WRITE.0;
        const A = object::elf::SHF_ALLOC.0;
        const X = object::elf::SHF_EXECINSTR.0;
        const M = object::elf::SHF_MERGE.0;
        const S = object::elf::SHF_STRINGS.0;
        const I = object::elf::SHF_INFO_LINK.0;
        const L = object::elf::SHF_LINK_ORDER.0;
        const O = object::elf::SHF_OS_NONCONFORMING.0;
        const G = object::elf::SHF_GROUP.0;
        const T = object::elf::SHF_TLS.0;
        const C = object::elf::SHF_COMPRESSED.0;
        const E = object::elf::SHF_EXCLUDE.0;
    }
}

impl SectionFlags {
    fn deserialize<'de, D>(d: D) -> Result<Option<Self>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(d)?;

        let mut flags = Self::empty();

        for c in s.chars() {
            match c {
                'W' => flags |= Self::W,
                'A' => flags |= Self::A,
                'X' => flags |= Self::X,
                'M' => flags |= Self::M,
                'S' => flags |= Self::S,
                'I' => flags |= Self::I,
                'L' => flags |= Self::L,
                'O' => flags |= Self::O,
                'G' => flags |= Self::G,
                'T' => flags |= Self::T,
                'C' => flags |= Self::C,
                'E' => flags |= Self::E,
                _ => {
                    return Err(serde::de::Error::custom(
                        "Invalid character in SectionFlags",
                    ));
                }
            }
        }

        Ok(Some(flags))
    }
}

#[derive(Debug, Clone)]
struct ErrorMatcher {
    regex: regex::Regex,
    wild_only: bool,
}

fn get_glibc_version() -> Option<Vec<u32>> {
    static VERSION: std::sync::OnceLock<Option<Vec<u32>>> = std::sync::OnceLock::new();
    VERSION
        .get_or_init(|| {
            let output = std::process::Command::new("getconf")
                .arg("GNU_LIBC_VERSION")
                .output()
                .ok()?;

            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let version_str = stdout.split_whitespace().last()?;
                Some(
                    version_str
                        .split('.')
                        .filter_map(|s| s.parse::<u32>().ok())
                        .collect(),
                )
            } else {
                None
            }
        })
        .clone()
}

/// Checks if the system's glibc supports SFrame-based stack unwinding for a given architecture.
///
/// 1. Check environment variable overrides (WILD_SKIP_SFRAME_BACKTRACE /
///    WILD_FORCE_SFRAME_BACKTRACE)
/// 2. Check glibc version (must be 2.42+)
/// 3. Compile and run a test program that uses SFrame-only backtrace to verify it works at runtime
fn is_sframe_backtrace_supported(arch: Architecture) -> bool {
    use std::collections::HashMap;
    use std::sync::Mutex;

    static SUPPORTED: std::sync::OnceLock<Mutex<HashMap<Architecture, bool>>> =
        std::sync::OnceLock::new();

    let cache = SUPPORTED.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache_guard = cache.lock().unwrap();

    if let Some(&result) = cache_guard.get(&arch) {
        return result;
    }

    let result = check_sframe_support_for_arch(arch);
    cache_guard.insert(arch, result);
    result
}

fn check_sframe_support_for_arch(arch: Architecture) -> bool {
    if std::env::var("WILD_SKIP_SFRAME_BACKTRACE").is_ok() {
        return false;
    }
    if std::env::var("WILD_FORCE_SFRAME_BACKTRACE").is_ok() {
        return true;
    }

    // Check glibc version (must be 2.42+)
    let version = get_glibc_version();
    if version.as_ref().is_none_or(|v| v < &vec![2, 42]) {
        return false;
    }

    run_sframe_backtrace_test(arch)
}

/// Compiles and runs a minimal test program to verify SFrame-based backtrace actually works.
/// This catches cases where glibc has .sframe sections but backtrace() doesn't use them
/// correctly (e.g., some Ubuntu 25.10 configurations).
///
/// TODO: This should be unnecessary once more various distributions have updated glibc.
fn run_sframe_backtrace_test(arch: Architecture) -> bool {
    let Ok(temp_dir) = tempfile::tempdir() else {
        return false;
    };

    let source_path = temp_dir.path().join("sframe_test.c");
    let obj_path = temp_dir.path().join("sframe_test.o");
    let binary_path = temp_dir.path().join("sframe_test");
    let test_code = r"
#define _GNU_SOURCE
#include <execinfo.h>
#include <stdlib.h>

__attribute__((noinline)) int check_bt(void) {
    void *buffer[10];
    int nptrs = backtrace(buffer, 10);
    if (nptrs < 3){ return 1; }
    for (int i = 0; i < 3; ++i) {
        if (buffer[i] == 0 || (unsigned long)buffer[i] < 0x1000){ return 2; }
    }
    return 42;
}

__attribute__((noinline)) int inner(void) {
    return check_bt();
}

int main(void) {
    return inner();
}
";

    if std::fs::write(&source_path, test_code).is_err() {
        return false;
    }

    let host_arch = get_host_architecture();
    let is_cross = arch != host_arch;

    let (compiler, sysroot) = if is_cross {
        let cross_compiler = format!("{}-gcc", arch.cross_triplet());
        let sysroot = arch.get_cross_sysroot_path();
        (cross_compiler, Some(sysroot))
    } else {
        ("gcc".to_string(), None)
    };

    let mut compile_cmd = std::process::Command::new(&compiler);
    compile_cmd
        .arg("-c")
        .arg("-O0")
        .arg("-fomit-frame-pointer")
        .arg("-Wa,--gsframe")
        .arg(&source_path)
        .arg("-o")
        .arg(&obj_path);

    if let Some(ref sysroot) = sysroot {
        compile_cmd.arg(format!("--sysroot={sysroot}"));
    }

    if !compile_cmd.output().is_ok_and(|o| o.status.success()) {
        return false;
    }

    let mut link_cmd = std::process::Command::new(&compiler);
    link_cmd.arg(&obj_path).arg("-o").arg(&binary_path);

    if let Some(ref sysroot) = sysroot {
        link_cmd.arg(format!("--sysroot={sysroot}"));
    }

    if !link_cmd.output().is_ok_and(|o| o.status.success()) {
        return false;
    }

    // Remove .eh_frame and .eh_frame_hdr sections to force SFrame-only unwinding
    let objcopy = if is_cross {
        format!("{arch}-linux-gnu-objcopy")
    } else {
        "objcopy".to_string()
    };

    let objcopy_result = std::process::Command::new(&objcopy)
        .arg("--remove-section=.eh_frame")
        .arg("--remove-section=.eh_frame_hdr")
        .arg(&binary_path)
        .output();

    if !objcopy_result.is_ok_and(|o| o.status.success()) {
        return false;
    }

    let run_result = if is_cross {
        let mut command = std::process::Command::new(format!("qemu-{arch}"));
        if let Some(cpu) = arch.qemu_cpu() {
            command.arg("-cpu").arg(cpu);
        }
        if !arch.uses_multilib_fallback() {
            command.arg("-L").arg(arch.get_cross_sysroot_path());
        }
        command.arg(&binary_path).output()
    } else {
        std::process::Command::new(&binary_path).output()
    };

    match run_result {
        Ok(output) => output.status.code() == Some(42),
        Err(_) => false,
    }
}

impl Config {
    fn should_skip(&self, arch: Architecture) -> bool {
        !self.support_architectures.contains(&arch)
            || self.requires_glibc && !cfg!(target_env = "gnu")
            || (arch != get_host_architecture()
                && self.platform == PlatformKind::Elf
                && !self.cross_enabled)
            || (self.test_config.rustc_channel != RustcChannel::Nightly
                && self.requires_nightly_rustc)
            || self.requires_glibc_version.as_ref().is_some_and(|version| {
                let req_version: Vec<u32> = version
                    .split('.')
                    .filter_map(|s| s.parse::<u32>().ok())
                    .collect();
                get_glibc_version().is_some_and(|current_version| req_version > current_version)
            })
            || (self.requires_sframe_backtrace && !is_sframe_backtrace_supported(arch))
            || (self.requires_linker_plugin && !cfg!(all(feature = "plugins", unix)))
            || self
                .requires_llvm_lto
                .is_some_and(|required| required != cfg!(feature = "llvm-lto"))
    }

    fn is_linker_enabled(&self, linker: &Linker) -> bool {
        if let Some(references) = self.reference_linkers.as_ref() {
            if linker.is_wild() {
                return true;
            }
            return references.iter().any(|n| n == linker.gcc_name());
        }
        linker.enabled_by_default()
    }

    /// Returns the configuration that should be used when building our dependencies. This is a copy
    /// of the current config with anything that shouldn't be inherited cleared.
    fn config_for_deps(&self) -> Config {
        let mut out = self.clone();
        out.build_steps = Vec::new();
        out.incremental_batches.clear();
        out
    }

    fn can_use_wild_in_process(&self) -> bool {
        self.linker_env.is_empty()
            && self.linker_working_directory.is_none()
            && !self.should_error
            && !self.test_update_in_place
            && !self.test_hard_links
            && !self.test_running_output
            && !self.test_output_to_dev_null
            && !self.test_only_keep_debug
            && self.expect_stderr.is_empty()
            && self.expect_stdout.is_empty()
            && self.active_malfunction.is_none()
    }

    fn source_path(&self, filename: &str) -> PathBuf {
        let filename = expand_test_arg_placeholders(filename, self);
        let path = self.test_src_dir.join(&filename);
        if path.exists() {
            return path;
        }

        let common_path = self.common_dir().join(&filename);
        if common_path.exists() {
            return common_path;
        }

        // Return the path in our test source directory. It doesn't exist, but it's what we want in
        // the error message that will eventuate.
        path
    }

    fn common_dir(&self) -> PathBuf {
        self.test_src_dir.parent().unwrap().join("common")
    }

    fn build_dir(&self) -> PathBuf {
        build_dir()
            .join(self.platform.to_str())
            .join(self.arch.to_string())
            .join(&self.test_name)
            .join(&self.config_name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkerDriver {
    /// Invoke the linker via a compiler.
    Compiler(Compiler),

    /// Invoke the linker directly.
    Direct(DirectConfig),
}

/// A compiler via which the linker is invoked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compiler {
    Gcc(CLanguage),
    Clang(CLanguage),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FilenameArgumentPair {
    /// The source file to be compiled.
    path: PathBuf,

    /// The arguments with which to compile the source file.
    args: ArgumentSet,
}

impl FilenameArgumentPair {
    fn new(path: &Path, args: ArgumentSet) -> Self {
        Self {
            path: path.to_owned(),
            args,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BuildStep {
    Input(Dep),
    Copy {
        source: String,
        destination: PathBuf,
    },
    Symlink {
        target: PathBuf,
        link: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Dep {
    files: Vec<FilenameArgumentPair>,
    input_type: InputType,

    /// Overrides how the dependency will be added to the command-line with $O as a placeholder for
    /// the output file.
    template: Option<Vec<String>>,

    /// Overrides the path at which the dependency is written, relative to the build directory.
    output_path: Option<PathBuf>,

    /// Whether to add this dependency directly to the final linker command.
    auto_add: bool,
}

struct ParsedDepModifiers<'a> {
    template: Option<Vec<String>>,
    output_path: Option<PathBuf>,
    auto_add: bool,
    files: &'a str,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Assertions {
    max_file_size: Option<usize>,
    expected_symtab_entries: Vec<ExpectedSymtabEntry>,
    expected_dynsym_entries: Vec<ExpectedSymtabEntry>,
    expected_entry: Option<String>,
    expected_load_dylibs: Vec<ExpectedDylib>,
    expected_id_dylib: Option<ExpectedDylib>,
    expected_load_command_sizes: Vec<(String, Vec<u32>)>,
    expected_function_starts: Option<String>,
    expected_data_in_code: Option<String>,
    expected_comments: Vec<String>,
    no_sym: HashSet<String>,
    no_dynsym: HashSet<String>,
    does_not_contain: Vec<String>,
    contains_strings: Vec<String>,
    expect_dynamic: bool,
    expected_load_alignments: Vec<u64>,
    expected_dynamic_entries: Vec<ExpectedDynamicEntry>,
    expected_plt_marking: Option<bool>,
    absent_dynamic_entries: Vec<String>,
    expected_sections: Vec<ExpectedSection>,
    absent_sections: Vec<String>,
    expected_section_bytes: Vec<ExpectedSectionBytes>,
    /// Wasm: `(module, field, expected_count)` for function imports.
    expected_func_imports: Vec<(String, String, usize)>,
    /// Wasm: total number of function imports in the import section.
    expected_func_import_count: Option<usize>,
    /// Wasm: require a shared linear memory with a maximum.
    expect_shared_memory: bool,
    /// Wasm: require the linear memory to be imported as `module/name`.
    expected_memory_import: Option<ExpectedMemoryImport>,
    /// Wasm: require exactly one funcref table import.
    expected_table_import: Option<ExpectedTableImport>,
    /// Wasm: total number of function types in the type section.
    expected_func_type_count: Option<usize>,
    /// Wasm: required maximum of the single defined funcref table.
    expected_table_maximum: Option<ExpectedTableMaximum>,
    /// Wasm: required `name` section module name.
    expected_module_name: Option<ExpectedModuleName>,
    /// Wasm: total number of segments in the data section.
    expected_data_segment_count: Option<usize>,
    /// Wasm: total number of tags defined in the tag section.
    expected_tag_count: Option<usize>,
    /// Wasm: `(index, name)` pairs expected in the `name` section's DataSegmentNames subsection.
    expected_data_segment_names: Vec<(u32, String)>,
    expected_wasm_relocs: Vec<ExpectedWasmReloc>,
    /// Wasm: DWARF values expected for named DIEs.
    expected_dwarf_values: Vec<ExpectedDwarfValue>,

    relr_count: Option<u64>,
    expected_gdb_index_cu_count: Option<usize>,
    expected_gdb_index_symbols: Vec<String>,
    expected_gdb_index_distinct_addr_cus: Option<usize>,
    output_file_matches: Vec<OutputFileMatch>,
    max_thunks: u64,
    expected_program_headers: Vec<ExpectedProgramHeaders>,
    absent_program_headers: Vec<ProgramHeaderType>,
    skip_overlap_segments_check: bool,
    min_alloc_address: Option<u64>,
    expected_relocs: Vec<ExpectedReloc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedDynamicEntry {
    tag: String,
    count: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedInstructions {
    section_name: String,
    offset: usize,
    instructions: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedSectionBytes {
    section_name: String,
    expected_bytes: Vec<u8>,
    match_range: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedReloc {
    section_name: String,
    assertions: RelocationAssertions,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RelocationAssertions {
    at: Option<String>,
    offset: Option<u64>,
    target: String,
    #[serde(rename = "type")]
    r_type: Option<u32>,
    addend: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ExpectedModuleName {
    Literal(String),
    /// The output file's filename.
    OutputFileName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExpectedTableMaximum {
    // `maximum` equals `initial`.
    Initial,
    // The table has no maximum.
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedMemoryImport {
    module: String,
    name: String,
    assertions: MemoryImportAssertions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedTableImport {
    module: String,
    name: String,
    assertions: TableImportAssertions,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct TableImportAssertions {
    initial: Option<u64>,
    max: Option<TableImportMax>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableImportMax {
    None,
    Limit(u64),
}

impl TableImportAssertions {
    fn parse(props: &str) -> Result<Self> {
        let mut assertions = Self::default();
        if props.is_empty() {
            return Ok(assertions);
        }
        for prop in props.split(',') {
            let prop = prop.trim();
            if prop.is_empty() {
                continue;
            }
            let (key, value) = prop.split_once('=').with_context(|| {
                format!("ExpectTableImport property requires key=value, got `{prop}`")
            })?;
            match key.trim() {
                "initial" => {
                    assertions.initial =
                        Some(value.trim().parse().with_context(|| {
                            format!("Invalid ExpectTableImport initial `{value}`")
                        })?);
                }
                "max" => {
                    assertions.max =
                        Some(match value.trim() {
                            "none" => TableImportMax::None,
                            other => TableImportMax::Limit(other.parse().with_context(|| {
                                format!("Invalid ExpectTableImport max `{other}`")
                            })?),
                        });
                }
                other => bail!("Unknown ExpectTableImport property `{other}`"),
            }
        }
        Ok(assertions)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedSection {
    section_name: String,
    assertions: SectionAssertions,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct MemoryImportAssertions {
    initial: Option<u64>,
    max: Option<u64>,
    shared: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct SectionAssertions {
    max_entries: Option<u64>,

    entsize: Option<u64>,

    #[serde(deserialize_with = "SectionFlags::deserialize", default)]
    flags: Option<SectionFlags>,

    #[serde(rename = "type")]
    stype: Option<u32>,

    address: Option<u64>,

    index: Option<usize>,

    size: Option<u64>,
}

#[derive(Debug, Clone)]
struct OutputFileMatch {
    filename: String,
    pattern: regex::Regex,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedDylib {
    name: String,
    assertions: DylibAssertions,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct DylibAssertions {
    current_version: Option<String>,
    compatibility_version: Option<String>,
}

impl ExpectedDylib {
    fn parse(s: &str) -> Result<Self> {
        let (name, assertions) = if let Some((name, properties)) = s.split_once(' ') {
            (name, serde_keyvalue::from_key_values(properties.trim())?)
        } else {
            (s, DylibAssertions::default())
        };
        ensure!(!name.is_empty(), "Expected a dylib install name");
        Ok(Self {
            name: name.to_owned(),
            assertions,
        })
    }

    fn verify_versions(
        &self,
        command: &str,
        current: object::macho::Version,
        compatibility: object::macho::Version,
    ) -> Result {
        for (property, expected, actual) in [
            ("current_version", &self.assertions.current_version, current),
            (
                "compatibility_version",
                &self.assertions.compatibility_version,
                compatibility,
            ),
        ] {
            if let Some(expected) = expected {
                ensure!(
                    actual.to_string() == *expected,
                    "Expected {command} `{}` {property} {expected}, got {actual}",
                    self.name
                );
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedSymtabEntry {
    name: String,
    assertions: SymtabAssertions,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct SymtabAssertions {
    #[serde(rename = "section")]
    section_name: Option<String>,

    is_abs: Option<bool>,

    is_common: Option<bool>,

    #[serde(rename = "segment")]
    segment_name: Option<String>,

    #[serde(rename = "offset-in-section")]
    section_offset: Option<u64>,

    alignment: Option<u64>,

    #[serde(rename = "address")]
    absolute_address: Option<u64>,

    reexport: Option<u64>,

    size: Option<u64>,

    binding: Option<String>,

    #[serde(rename = "type")]
    symbol_type: Option<String>,

    #[serde(rename = "source-file")]
    source_file: Option<String>,

    line: Option<u64>,
}

impl ExpectedSymtabEntry {
    fn parse(s: &str) -> Result<Self> {
        let Some((name, config_str)) = s.split_once(' ') else {
            return Ok(Self {
                name: s.to_owned(),
                assertions: Default::default(),
            });
        };

        let assertions: SymtabAssertions = serde_keyvalue::from_key_values(config_str)?;
        ensure!(
            assertions.segment_name.is_none() || assertions.section_name.is_some(),
            "`segment` requires `section` for symbol `{name}`"
        );
        ensure!(
            assertions.is_abs != Some(true) || assertions.section_name.is_none(),
            "`is_abs=true` and `section` are mutually exclusive for symbol `{name}`"
        );
        ensure!(
            assertions.is_common != Some(true) || assertions.section_name.is_none(),
            "`is_common=true` and `section` are mutually exclusive for symbol `{name}`"
        );
        Ok(Self {
            name: name.to_owned(),
            assertions,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedDwarfValue {
    name: String,
    assertions: DwarfAssertions,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct DwarfAssertions {
    address: Option<u64>,

    #[serde(rename = "address-symbol")]
    address_symbol: Option<String>,

    #[serde(rename = "frame-base-global")]
    frame_base_global: Option<u64>,
}

impl ExpectedDwarfValue {
    fn parse(s: &str) -> Result<Self> {
        let Some((name, config_str)) = s.split_once(' ') else {
            bail!("ExpectDwarf requires properties for `{s}`");
        };
        let assertions: DwarfAssertions = serde_keyvalue::from_key_values(config_str)?;
        ensure!(
            assertions.address.is_some()
                || assertions.address_symbol.is_some()
                || assertions.frame_base_global.is_some(),
            "ExpectDwarf for `{name}` requires `address`, `address-symbol` or `frame-base-global`"
        );
        ensure!(
            assertions.address.is_none() || assertions.address_symbol.is_none(),
            "ExpectDwarf cannot combine `address` and `address-symbol`"
        );
        Ok(Self {
            name: name.to_owned(),
            assertions,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedProgramHeaders {
    ptype: ProgramHeaderType,
    assertions: PhdrAssertions,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct PhdrAssertions {
    #[serde(deserialize_with = "ProgramHeaderFlags::deserialize", default)]
    flags: Option<ProgramHeaderFlags>,

    #[serde(default)]
    sections: Vec<String>,

    paddr: Option<u64>,
    vaddr: Option<u64>,

    #[serde(rename = "file-size")]
    file_size: Option<u64>,

    #[serde(rename = "mem-size")]
    mem_size: Option<u64>,

    offset: Option<u64>,
}

impl ExpectedProgramHeaders {
    fn parse(s: &str) -> Result<Self> {
        let Some((ptype, config_str)) = s.split_once(' ') else {
            return Ok(Self {
                ptype: s.parse()?,
                assertions: Default::default(),
            });
        };

        let assertions = serde_keyvalue::from_key_values(config_str)?;
        Ok(Self {
            ptype: ptype.parse()?,
            assertions,
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, EnumString)]
enum InputType {
    Object,
    Relocatable,
    Archive,
    ThinArchive,
    BsdArchive,
    FatArchive,
    FatArchive64,
    FatObject,
    FatObject64,
    FatDylib,
    FatDylib64,
    #[strum(serialize = "Shared")]
    SharedObject,
    LinkerScript,
    AugmentLinkerScript,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ArgumentSet {
    args: Vec<String>,
}

impl ArgumentSet {
    fn is_relocatable(&self) -> bool {
        let is_relocatable = |arg: &str| matches!(arg, "-r" | "--relocatable");

        self.args.iter().any(|arg| match arg.strip_prefix("-Wl,") {
            Some(args) => args.split(',').any(is_relocatable),
            None => is_relocatable(arg),
        })
    }

    fn parse(s: &str) -> ArgumentSet {
        ArgumentSet {
            args: s
                .split(' ')
                .map(str::to_owned)
                .filter(|s| !s.is_empty())
                .collect(),
        }
    }

    fn default_for_compiling() -> Self {
        Self { args: Vec::new() }
    }

    fn empty() -> Self {
        Self { args: Vec::new() }
    }
}

impl Config {
    fn new(
        test_name: String,
        platform: PlatformKind,
        arch: Architecture,
        test_src_dir: PathBuf,
        test_config: &TestConfig,
        linker_catalog: &LinkerCatalog,
    ) -> Self {
        Self {
            test_src_dir,
            test_name,
            platform,
            arch,
            config_name: "default".to_owned(),
            variant_num: None,
            assertions: Default::default(),
            expected_instructions: Vec::new(),
            linker_driver: LinkerDriver::Direct(DirectConfig::default()),
            linker_args: platform.default_args_for_linking(),
            post_linker_args: ArgumentSet::empty(),
            linker_so_args: ArgumentSet::empty(),
            compiler_args: ArgumentSet::default_for_compiling(),
            compiler_so_args: ArgumentSet::default_for_compiling(),
            wild_extra_linker_args: ArgumentSet::empty(),
            linker_env: Default::default(),
            linker_working_directory: None,
            in_memory_file_system: true,
            diff_ignore: Default::default(),
            reference_linkers: None,
            section_equiv: Default::default(),
            is_abstract: false,
            build_steps: Default::default(),
            incremental_batches: Vec::new(),
            incremental_options: Default::default(),
            remove_sections: Vec::new(),
            compiler: platform.default_c_compiler().to_owned(),
            should_diff: platform.diff_supported(),
            should_run: platform.can_execute_on_host(),
            diff_match_any: false,
            run_dyn_sym: None,
            wasm_runner: None,
            wasm_preloads: Vec::new(),
            should_error: false,
            expect_stderr: Default::default(),
            expect_stdout: Default::default(),
            active_malfunction: None,
            cross_enabled: true,
            support_architectures: platform.default_architectures(),
            requires_glibc: false,
            requires_glibc_version: None,
            requires_sframe_backtrace: false,
            requires_transparent_huge_pages: false,
            requires_compiler_flags: Vec::new(),
            requires_linker_flags: Vec::new(),
            requires_nightly_rustc: false,
            requires_linker_plugin: false,
            requires_llvm_lto: None,
            requires_wasi_libc: false,
            requires_zstd_compression: false,
            auto_add_objects: true,
            rustc_channel: RustcChannel::Default,
            requires_rust_musl: false,
            test_update_in_place: false,
            test_hard_links: false,
            test_output_is_input: false,
            test_running_output: false,
            test_output_to_dev_null: false,
            test_relink_after_run: false,
            test_only_keep_debug: false,
            test_config: test_config.clone(),
            tracked_files: Default::default(),
            available_linkers: linker_catalog.available.clone(),
            unavailable_linkers: linker_catalog.unavailable.clone(),
            so_single_linker: None,
            driver_mode: None,
        }
    }
}

fn parse_single_config(src_path: &Path, default_config: &Config) -> Result<Config> {
    let mut configs = parse_configs(src_path, default_config)?;
    let Some(config) = configs.pop() else {
        unreachable!();
    };

    if !configs.is_empty() {
        bail!(
            "Multiple configs is not supported in this context: `{}`",
            src_path.display()
        );
    }

    Ok(config)
}

fn parse_configs(src_filename: &Path, default_config: &Config) -> Result<Vec<Config>> {
    let source = std::fs::read_to_string(src_filename)
        .with_context(|| format!("Failed to read {}", src_filename.display()))?;
    let is_rust = src_filename.extension().is_some_and(|ext| ext == "rs");
    let is_wat = src_filename.extension().is_some_and(|ext| ext == "wat");

    let mut configs = Vec::new();
    let mut config_name_to_index = HashMap::new();
    let mut config = default_config.clone();
    let mut blank_since_directive = true;

    for (i, line) in source.lines().enumerate() {
        let line = line.trim();

        if line.is_empty() {
            blank_since_directive = true;
        }

        let rest = if is_wat {
            line.strip_prefix(";;#")
        } else {
            line.strip_prefix("//#")
        };

        if let Some(rest) = rest {
            if rest.starts_with("Config:") || rest.starts_with("AbstractConfig:") {
                ensure!(
                    blank_since_directive,
                    "Expected a blank line before config at {}:{}",
                    src_filename.display(),
                    i + 1
                );
            }

            blank_since_directive = false;

            process_directive(
                rest,
                &mut config,
                default_config,
                &mut config_name_to_index,
                &mut configs,
                is_rust,
            )
            .with_context(|| format!("problematic directive line: '{rest}'"))
            .with_context(|| {
                format!(
                    "Failed to process test directive {}:{}",
                    src_filename.display(),
                    i + 1
                )
            })?;
        }
    }

    configs.push(config);

    configs.retain(|c| !c.is_abstract);

    if configs.is_empty() {
        bail!("Missing non-abstract Config");
    }

    Ok(configs)
}

fn parse_output_path(value: &str) -> Result<PathBuf> {
    let path = PathBuf::from(value);
    ensure!(
        !path.as_os_str().is_empty(),
        "Output path must not be empty"
    );
    ensure!(
        path.components()
            .all(|component| matches!(component, std::path::Component::Normal(_))),
        "Output path must be relative to the build directory and must not contain '.' or '..'"
    );
    Ok(path)
}

fn parse_dep_modifiers(arg: &str) -> Result<ParsedDepModifiers<'_>> {
    if !arg.starts_with("template(")
        && !arg.starts_with("as(")
        && !arg.starts_with("noadd:")
        && !arg.starts_with("noadd,")
    {
        return Ok(ParsedDepModifiers {
            template: None,
            output_path: None,
            auto_add: true,
            files: arg,
        });
    }

    let mut depth = 0;
    let mut separator = None;
    for (index, ch) in arg.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                ensure!(depth > 0, "Unmatched ')' in dependency modifiers");
                depth -= 1;
            }
            ':' if depth == 0 => {
                separator = Some(index);
                break;
            }
            _ => {}
        }
    }
    ensure!(depth == 0, "Unclosed '(' in dependency modifiers");
    let separator = separator.context("Dependency modifiers must be followed by ':'")?;
    let (modifiers, arg) = arg.split_at(separator);
    let arg = &arg[1..];

    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0;
    for (index, ch) in modifiers.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&modifiers[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&modifiers[start..]);

    let mut template = None;
    let mut output_path = None;
    let mut auto_add = true;
    for part in parts {
        if let Some(value) = part.strip_circumfix("template(", ")") {
            ensure!(template.is_none(), "Duplicate template modifier");
            let template_parts = value.split(' ').map(str::to_owned).collect_vec();
            if !template_parts.iter().any(|a| {
                a.contains(TEMPLATE_PLACEHOLDER) || a.contains(TEMPLATE_OUT_DIR_PLACEHOLDER)
            }) {
                bail!(
                    "Template `{value}` must contain {TEMPLATE_PLACEHOLDER} or \
                     {TEMPLATE_OUT_DIR_PLACEHOLDER}"
                );
            }
            template = Some(template_parts);
        } else if let Some(value) = part.strip_circumfix("as(", ")") {
            ensure!(output_path.is_none(), "Duplicate as modifier");
            output_path = Some(parse_output_path(value)?);
        } else if part == "noadd" {
            ensure!(auto_add, "Duplicate noadd modifier");
            auto_add = false;
        } else {
            bail!("Unknown dependency modifier `{part}`");
        }
    }

    Ok(ParsedDepModifiers {
        template,
        output_path,
        auto_add,
        files: arg,
    })
}

fn process_directive(
    rest: &str,
    config: &mut Config,
    default_config: &Config,
    config_name_to_index: &mut HashMap<String, usize>,
    configs: &mut Vec<Config>,
    is_rust: bool,
) -> Result {
    let (directive, arg) = rest.split_once(':').context("Missing arg")?;
    let arg = arg.trim();

    match directive {
        "Config" | "AbstractConfig" => {
            if config != default_config {
                let index = configs.len();
                config_name_to_index.insert(config.config_name.clone(), index);
                configs.push(config.clone());
            }

            let name = if let Some((name, inherit)) = arg.split_once(':') {
                let inherit_index = config_name_to_index.get(inherit).with_context(|| {
                    format!("Config `{name}` inherits from unknown config named `{inherit}`")
                })?;

                *config = configs[*inherit_index].clone();

                // Clear any fields that we want to not inherit.
                config.variant_num = None;

                name
            } else {
                *config = default_config.clone();
                arg
            };
            config.is_abstract = directive == "AbstractConfig";
            if config_name_to_index.contains_key(name) {
                bail!("Duplicate config `{name}`");
            }
            name.clone_into(&mut config.config_name);
        }
        "IncrementalReserve" => {
            let (percent, minimum) = arg
                .split_once(':')
                .context("IncrementalReserve requires percent:minimum-bytes")?;

            config.incremental_options = libwild::incremental::Options {
                reserve_percent: percent.parse()?,
                reserve_minimum: minimum.parse()?,
            };
        }

        directive @ ("Incremental"
        | "IncrementalBatch"
        | "IncrementalExpectSym"
        | "IncrementalNoSym"
        | "IncrementalExpectExit"
        | "IncrementalExpectError") => {
            parse_incremental_directive(&mut config.incremental_batches, directive, arg)?;
        }

        "Variant" => {
            if config.variant_num.is_some() {
                bail!("Variant can only be specified once per config");
            }
            config.variant_num = Some(arg.parse()?);
        }
        "LinkerWorkingDirectory" => {
            config.linker_working_directory = Some(arg.to_owned());
        }
        "LinkArgs" | "LinkSoArgs" => {
            if is_rust {
                bail!("{directive} is not used when building Rust code");
            }
            let arg = expand_test_arg_placeholders(arg, config);
            let args = if directive == "LinkSoArgs" {
                &mut config.linker_so_args.args
            } else {
                &mut config.linker_args.args
            };
            if let Some((_, rest)) = arg.split_once("./") {
                let filename = rest.split_once(' ').map_or(rest, |(f, _)| f);
                let src_path = config.test_src_dir.join(filename);
                config.tracked_files.push(src_path.clone());
                let with_replaced_path =
                    arg.replace(&format!("./{filename}"), &src_path.display().to_string());
                args.extend(ArgumentSet::parse(&with_replaced_path).args);
            } else {
                args.extend(ArgumentSet::parse(&arg).args);
            }
        }
        "PostLinkArgs" => {
            if is_rust {
                bail!("PostLinkArgs is not used when building Rust code");
            }
            let arg = expand_test_arg_placeholders(arg, config);
            config
                .post_linker_args
                .args
                .extend(ArgumentSet::parse(&arg).args);
        }
        "SoSingleLinker" => {
            config.so_single_linker = Some(
                config
                    .available_linkers
                    .iter()
                    .find(|l| l.name() == arg)
                    .cloned()
                    .with_context(|| {
                        format!("Unknown linker specified for SoSingleLinker: {arg}")
                    })?,
            );
        }
        "LinkerDriver" => {
            config.linker_driver = LinkerDriver::parse(arg)?;
        }
        "WildExtraLinkArgs" => config.wild_extra_linker_args = ArgumentSet::parse(arg),
        "Env" => {
            let (name, value) = arg
                .split_once('=')
                .context("Env requires an argument of the form NAME=value")?;

            ensure!(
                !name.is_empty(),
                "Environment variable name cannot be empty"
            );

            config.linker_env.insert(name.to_owned(), value.to_owned());
        }
        "CompArgs" => {
            let arg = expand_test_arg_placeholders(arg, config);
            config
                .compiler_args
                .args
                .extend(ArgumentSet::parse(&arg).args);
        }
        "CompSoArgs" => {
            let arg = expand_test_arg_placeholders(arg, config);
            config
                .compiler_so_args
                .args
                .extend(ArgumentSet::parse(&arg).args);
        }
        "ExpectSym" => config
            .assertions
            .expected_symtab_entries
            .push(ExpectedSymtabEntry::parse(arg)?),
        "ExpectDynSym" => config
            .assertions
            .expected_dynsym_entries
            .push(ExpectedSymtabEntry::parse(arg)?),
        "ExpectLoadDylib" => config
            .assertions
            .expected_load_dylibs
            .push(ExpectedDylib::parse(arg)?),
        "ExpectIdDylib" => config.assertions.expected_id_dylib = Some(ExpectedDylib::parse(arg)?),
        "ExpectEntry" => config.assertions.expected_entry = Some(arg.to_owned()),
        "ExpectFunctionStarts" => config.assertions.expected_function_starts = Some(arg.to_owned()),
        "ExpectDataInCode" => config.assertions.expected_data_in_code = Some(arg.to_owned()),
        "ExpectLoadCommandSize" => {
            let (command, sizes) = arg.trim().split_once(' ').context(
                "ExpectLoadCommandSize requires a command name and comma-separated sizes",
            )?;
            ensure!(
                command.starts_with("LC_"),
                "ExpectLoadCommandSize requires an LC_* command name"
            );
            config.assertions.expected_load_command_sizes.push((
                command.to_owned(),
                sizes
                    .split(',')
                    .map(|size| size.trim().parse())
                    .collect::<Result<Vec<u32>, _>>()?,
            ));
        }
        "ExpectComment" => config.assertions.expected_comments.push(arg.to_owned()),
        "NoSym" => {
            config.assertions.no_sym.insert(arg.to_owned());
        }
        "NoDynSym" => {
            config.assertions.no_dynsym.insert(arg.to_owned());
        }
        "DoesNotContain" => config.assertions.does_not_contain.push(arg.to_owned()),
        "Contains" => config.assertions.contains_strings.push(arg.to_owned()),
        "MaxFileSize" => config.assertions.max_file_size = Some(arg.trim().parse()?),
        "ExpectFuncImport" => {
            // module/name=count
            let (path, count_str) = arg.split_once('=').with_context(|| {
                format!("ExpectFuncImport requires module/name=count, got `{arg}`")
            })?;
            let (module, name) = path.split_once('/').with_context(|| {
                format!("ExpectFuncImport requires module/name=count, got `{arg}`")
            })?;
            let count: usize = count_str
                .trim()
                .parse()
                .with_context(|| format!("Invalid count in ExpectFuncImport: `{count_str}`"))?;
            config.assertions.expected_func_imports.push((
                module.to_owned(),
                name.to_owned(),
                count,
            ));
        }
        "ExpectFuncImportCount" => {
            config.assertions.expected_func_import_count = Some(arg.trim().parse()?);
        }
        "ExpectSharedMemory" => {
            config.assertions.expect_shared_memory = arg.parse()?;
        }
        "ExpectMemoryImport" => {
            // module/name [initial=<pages>,max=<pages>,shared=<bool>]
            let arg = arg.trim();
            let (path, assertions) = if let Some((path, props)) = arg.split_once(' ') {
                (path, serde_keyvalue::from_key_values(props.trim())?)
            } else {
                (arg, MemoryImportAssertions::default())
            };
            let (module, name) = path
                .split_once('/')
                .with_context(|| format!("ExpectMemoryImport requires module/name, got `{arg}`"))?;
            config.assertions.expected_memory_import = Some(ExpectedMemoryImport {
                module: module.to_owned(),
                name: name.to_owned(),
                assertions,
            });
        }
        "ExpectFuncTypeCount" => {
            config.assertions.expected_func_type_count = Some(
                arg.trim()
                    .parse()
                    .with_context(|| format!("Invalid ExpectFuncTypeCount: `{arg}`"))?,
            );
        }
        "ExpectTable" => {
            let maximum = match arg.trim() {
                "max=initial" => ExpectedTableMaximum::Initial,
                "max=none" => ExpectedTableMaximum::None,
                _ => bail!("ExpectTable requires max=initial or max=none, got `{arg}`"),
            };
            ensure!(
                config.assertions.expected_table_maximum.is_none(),
                "Duplicate ExpectTable"
            );
            config.assertions.expected_table_maximum = Some(maximum);
        }
        "ExpectModuleName" => {
            ensure!(
                config.assertions.expected_module_name.is_none(),
                "Duplicate ExpectModuleName"
            );
            let name = arg.trim();
            config.assertions.expected_module_name = Some(if name == "$OUTPUT" {
                ExpectedModuleName::OutputFileName
            } else {
                ensure!(
                    !name.is_empty(),
                    "ExpectModuleName requires a name or $OUTPUT"
                );
                ExpectedModuleName::Literal(name.to_owned())
            });
        }
        "ExpectDataSegmentCount" => {
            config.assertions.expected_data_segment_count = Some(
                arg.trim()
                    .parse()
                    .with_context(|| format!("Invalid ExpectDataSegmentCount: `{arg}`"))?,
            );
        }
        "ExpectTagCount" => {
            config.assertions.expected_tag_count = Some(
                arg.trim()
                    .parse()
                    .with_context(|| format!("Invalid ExpectTagCount: `{arg}`"))?,
            );
        }
        "ExpectDataSegmentName" => {
            let (idx_str, name) = arg.trim().split_once('=').with_context(|| {
                format!("ExpectDataSegmentName requires index=name, got `{arg}`")
            })?;
            let index: u32 = idx_str
                .trim()
                .parse()
                .with_context(|| format!("Invalid ExpectDataSegmentName index: `{idx_str}`"))?;
            config
                .assertions
                .expected_data_segment_names
                .push((index, name.trim().to_owned()));
        }
        "ExpectWasmReloc" => {
            config
                .assertions
                .expected_wasm_relocs
                .push(ExpectedWasmReloc::parse(arg)?);
        }
        "ExpectTableImport" => {
            // module/name [initial=<n>,max=<n>|none]
            let arg = arg.trim();
            let (path, props) = arg
                .split_once(char::is_whitespace)
                .map(|(path, props)| (path, props.trim()))
                .map_or((arg, ""), |(path, props)| (path, props.trim()));
            let (module, name) = path
                .split_once('/')
                .with_context(|| format!("ExpectTableImport requires module/name, got `{arg}`"))?;
            ensure!(
                config.assertions.expected_table_import.is_none(),
                "Duplicate ExpectTableImport"
            );
            config.assertions.expected_table_import = Some(ExpectedTableImport {
                module: module.to_owned(),
                name: name.to_owned(),
                assertions: TableImportAssertions::parse(props)?,
            });
        }
        "ExpectSection" => {
            let arg = arg.trim();
            let (name, assertions) = if let Some((name, props)) = arg.split_once(' ') {
                (name, serde_keyvalue::from_key_values(props.trim())?)
            } else {
                (arg, SectionAssertions::default())
            };
            config.assertions.expected_sections.push(ExpectedSection {
                section_name: name.to_owned(),
                assertions,
            });
        }
        "ExpectReloc" => {
            let (section_name, props) = arg
                .trim()
                .split_once(char::is_whitespace)
                .context("ExpectReloc requires a section name and properties")?;
            let assertions: RelocationAssertions = serde_keyvalue::from_key_values(props.trim())?;
            ensure!(
                assertions.at.is_some() != assertions.offset.is_some(),
                "ExpectReloc requires exactly one of `at` or `offset`"
            );
            config.assertions.expected_relocs.push(ExpectedReloc {
                section_name: section_name.to_owned(),
                assertions,
            });
        }
        "RelrCount" => {
            config.assertions.relr_count = Some(arg.trim().parse::<u64>()?);
        }
        "NoSection" => config
            .assertions
            .absent_sections
            .push(arg.trim().to_owned()),
        "ExpectGdbIndexCuCount" => {
            config.assertions.expected_gdb_index_cu_count = Some(arg.trim().parse::<usize>()?);
        }
        "ExpectGdbIndexSymbol" => config
            .assertions
            .expected_gdb_index_symbols
            .push(arg.trim().to_owned()),
        "ExpectGdbIndexDistinctAddrCus" => {
            config.assertions.expected_gdb_index_distinct_addr_cus =
                Some(arg.trim().parse::<usize>()?);
        }
        "ExpectInstructions" => {
            let (section_name, rest) = arg
                .split_once(char::is_whitespace)
                .context("ExpectInstructions requires a section and offset")?;

            let (offset, instructions) = rest
                .trim_start()
                .split_once(char::is_whitespace)
                .context("ExpectInstructions requires instructions")?;

            ensure!(
                !instructions.trim().is_empty(),
                "ExpectInstructions requires instructions"
            );

            config.expected_instructions.push(ExpectedInstructions {
                section_name: section_name.to_owned(),
                offset: parse_number(offset)?.try_into()?,
                instructions: instructions.to_owned(),
            });
        }
        "ExpectSectionBytes" => {
            let (section_name, hex_str) = arg.split_once('=').with_context(|| {
                format!("ExpectSectionBytes requires section_name=0xhex_bytes, got `{arg}`")
            })?;
            let (hex_str, match_range) = hex_str
                .split_once(' ')
                .map_or((hex_str, None), |(hex_str, match_range)| {
                    (hex_str, Some(match_range.trim()))
                });
            let match_range = if let Some(match_range) = match_range {
                let (start_range, end_range) = match_range.split_once("..").with_context(|| {
                    format!(
                        "ExpectSectionBytes requires section_name=0xhex_bytes start_range..end_range, got `{match_range}`"
                    )
                })?;
                Some(start_range.parse::<usize>()?..end_range.parse::<usize>()?)
            } else {
                None
            };
            let hex_str = hex_str.trim().strip_prefix("0x").with_context(|| {
                format!("ExpectSectionBytes value must start with 0x, got `{hex_str}`")
            })?;
            let expected_bytes = hex::decode(hex_str)
                .with_context(|| format!("Invalid hex in ExpectSectionBytes: {hex_str}"))?;

            config
                .assertions
                .expected_section_bytes
                .push(ExpectedSectionBytes {
                    section_name: section_name.to_owned(),
                    expected_bytes,
                    match_range,
                });
        }
        "ExpectDwarf" => {
            config
                .assertions
                .expected_dwarf_values
                .push(ExpectedDwarfValue::parse(arg)?);
        }
        "ExpectDynamic" => {
            let mut parts = arg.split_whitespace();
            let tag = parts.next().context("ExpectDynamic requires a tag name")?;
            let mut count = None;

            for property in parts {
                let value = property
                    .strip_prefix("count=")
                    .with_context(|| format!("Unknown ExpectDynamic property `{property}`"))?;
                count = Some(value.parse()?);
            }

            config
                .assertions
                .expected_dynamic_entries
                .push(ExpectedDynamicEntry {
                    tag: tag.to_owned(),
                    count,
                });
        }
        "ExpectPltMarking" => config.assertions.expected_plt_marking = Some(arg.parse()?),
        "NoDynamic" => config
            .assertions
            .absent_dynamic_entries
            .push(arg.to_owned()),
        "ExpectLoadAlignment" => {
            let alignment_strs = arg.split(' ').map(str::trim);
            let alignments = alignment_strs.map(parse_number);
            config.assertions.expected_load_alignments =
                alignments.collect::<Result<Vec<u64>>>()?;
        }
        "ExpectProgramHeader" => {
            config
                .assertions
                .expected_program_headers
                .push(ExpectedProgramHeaders::parse(arg)?);
        }
        "NoProgramHeader" => {
            let header_type: ProgramHeaderType = arg.parse()?;
            config.assertions.absent_program_headers.push(header_type);
        }
        "Mode" => {
            let mode: Mode = arg.parse()?;
            if mode == Mode::Dynamic {
                config.assertions.expect_dynamic = true;
            }
            config.linker_driver.direct_mut()?.mode = Some(mode);
        }
        "DiffIgnore" => config.diff_ignore.push(arg.to_owned()),
        "DiffEnabled" => config.should_diff = arg.parse()?,
        "DiffMatchAny" => config.diff_match_any = arg.parse()?,
        "RunEnabled" => config.should_run = arg.parse()?,
        "InMemoryFileSystem" => config.in_memory_file_system = arg.parse()?,
        "RunDynSym" => {
            config.run_dyn_sym = if arg.is_empty() {
                None
            } else {
                Some(arg.to_string())
            }
        }
        "WasmRunner" => {
            ensure!(
                config.platform == PlatformKind::Wasm,
                "WasmRunner is only supported for Wasm tests"
            );
            config.wasm_runner = if arg.is_empty() {
                None
            } else {
                let path = config.source_path(arg);
                config.tracked_files.push(path.clone());
                Some(path)
            };
        }
        "WasmPreload" => {
            ensure!(
                config.platform == PlatformKind::Wasm,
                "WasmPreload is only supported for Wasm tests"
            );
            let (name, filename) = arg
                .split_once('=')
                .with_context(|| format!("WasmPreload requires name=filename, got `{arg}`"))?;
            ensure!(
                !name.is_empty() && !filename.is_empty(),
                "WasmPreload requires a non-empty module name and filename, got `{arg}`"
            );
            let path = config.source_path(filename);
            config.tracked_files.push(path.clone());
            config.wasm_preloads.push((name.to_owned(), path));
        }
        "ReferenceLinkers" => {
            let refs: Vec<String> = arg
                .split(',')
                .filter(|n| !n.is_empty())
                .map(|n| n.to_owned())
                .collect();

            for r in &refs {
                if config
                    .available_linkers
                    .iter()
                    .any(|linker| linker.gcc_name() == r)
                {
                    continue;
                }
                if let Some(linker) = config
                    .unavailable_linkers
                    .iter()
                    .find(|linker| linker.gcc_name == r)
                {
                    bail!("Reference linker `{r}` is unavailable: {}", linker.reason);
                } else {
                    bail!("Unknown linker `{r}`");
                }
            }

            config.reference_linkers = Some(refs);
        }
        "Cross" => config.cross_enabled = arg.parse()?,
        "SkipOverlapSegmentsCheck" => {
            config.assertions.skip_overlap_segments_check = arg.parse()?;
        }
        "ExpectError" => {
            config.expect_stderr.push(ErrorMatcher::new(arg)?);
            config.should_error = true;
            // If there are errors, then there's nothing to run and nothing to diff.
            config.should_run = false;
            config.should_diff = false;
        }
        "ExpectErrorWild" => {
            config.expect_stderr.push(ErrorMatcher::wild_only(arg)?);
            config.should_error = true;
            // If there are errors, then there's nothing to run and nothing to diff.
            config.should_run = false;
            config.should_diff = false;
        }
        "ExpectMessage" => {
            config.expect_stdout.push(ErrorMatcher::new(arg)?);
        }
        "ExpectWarning" => {
            config.expect_stderr.push(ErrorMatcher::new(arg)?);
        }
        "ExpectWarningWild" => {
            config.expect_stderr.push(ErrorMatcher::wild_only(arg)?);
        }
        "Malfunction" => {
            let prefix = format!("malfunction-{arg}");
            if !config.config_name.starts_with(&prefix) {
                bail!("Config name must be prefixed with '{prefix}'");
            }
            config.active_malfunction = Some(arg.to_owned());
            config.should_run = false;
        }
        "SecEquiv" => config.section_equiv.push(
            arg.split_once('=')
                .context("DiffIgnore missing '='")
                .map(|(a, b)| (a.to_owned(), b.to_owned()))?,
        ),
        "AutoAddObjects" => config.auto_add_objects = arg.parse()?,
        "Symlink" => {
            let (target, link) = arg
                .split_once(':')
                .context("Symlink requires target:link")?;
            config.build_steps.push(BuildStep::Symlink {
                target: parse_output_path(target)?,
                link: parse_output_path(link)?,
            });
        }
        "Copy" => {
            let (source, destination) = arg
                .split_once(':')
                .context("Copy requires source:destination")?;

            let destination = parse_output_path(destination)?;

            config.build_steps.push(BuildStep::Copy {
                source: source.to_owned(),
                destination,
            });
        }
        input_type @ ("Object"
        | "Relocatable"
        | "Archive"
        | "ThinArchive"
        | "BsdArchive"
        | "FatArchive"
        | "FatArchive64"
        | "FatObject"
        | "FatObject64"
        | "FatDylib"
        | "FatDylib64"
        | "Shared"
        | "LinkerScript"
        | "AugmentLinkerScript") => {
            let input_type = InputType::from_str(input_type)?;
            let ParsedDepModifiers {
                template,
                output_path,
                auto_add,
                files: arg,
            } = parse_dep_modifiers(arg)?;
            if output_path.is_some() {
                ensure!(
                    matches!(
                        input_type,
                        InputType::Object
                            | InputType::Archive
                            | InputType::LinkerScript
                            | InputType::AugmentLinkerScript
                            | InputType::SharedObject
                    ),
                    "as() is not supported for this input type"
                );
            }

            let files = arg
                .split(',')
                .map(|arg| {
                    let (filename, comp_args) = arg.split_once(':').unwrap_or((arg, ""));
                    FilenameArgumentPair::new(Path::new(filename), ArgumentSet::parse(comp_args))
                })
                .collect();

            config.build_steps.push(BuildStep::Input(Dep {
                files,
                input_type,
                template,
                output_path,
                auto_add,
            }));
        }
        "RemoveSection" => config.remove_sections.push(arg.to_owned()),
        "AssertOutputFileMatches" => {
            config
                .assertions
                .output_file_matches
                .push(OutputFileMatch::parse(arg)?);
        }
        "Compiler" => config.compiler = arg.to_owned(),
        "Arch" => {
            config.support_architectures = arg
                .trim()
                .split(',')
                .map(|arch| Architecture::parse(arch.trim()))
                .collect::<Result<Vec<_>, _>>()?;
        }
        "SkipArch" => {
            let skipped = arg
                .trim()
                .split(',')
                .map(|arch| Architecture::parse(arch.trim()))
                .collect::<Result<Vec<_>, _>>()?;
            config.support_architectures = config
                .platform
                .default_architectures()
                .iter()
                .copied()
                .filter(|arch| !skipped.contains(arch))
                .collect();
        }
        "RequiresGlibc" => config.requires_glibc = arg.parse()?,
        "RequiresGlibcVersion" => {
            config.requires_glibc = true;
            config.requires_glibc_version = Some(arg.to_owned());
        }
        "RequiresSFrameBacktrace" => {
            config.requires_sframe_backtrace = arg.parse()?;
        }
        "RequiresTransparentHugePages" => {
            config.requires_transparent_huge_pages = arg.parse()?;
        }
        "RequiresCompilerFlags" => {
            config
                .requires_compiler_flags
                .extend(arg.split(' ').map(str::to_owned));
        }
        "RequiresLinkerFlags" => {
            config
                .requires_linker_flags
                .extend(arg.split(' ').map(str::to_owned));
        }
        "RequiresNightlyRustc" => {
            config.requires_nightly_rustc = arg.parse()?;
        }
        "RequiresRustMusl" => {
            config.requires_rust_musl = arg.parse()?;
        }
        "RequiresLlvmLto" => {
            config.requires_llvm_lto = Some(arg.parse()?);
        }
        "RequiresLinkerPlugin" => {
            config.requires_linker_plugin = arg.parse()?;
        }
        "RequiresWasiLibc" => {
            config.requires_wasi_libc = arg.parse()?;
        }
        "RequiresZstdCompression" => {
            config.requires_zstd_compression = arg.parse()?;
        }
        "TestUpdateInPlace" => {
            config.test_update_in_place = arg.parse()?;
        }
        "TestHardLinks" => {
            config.test_hard_links = arg.parse()?;
        }
        "TestOutputIsInput" => {
            config.test_output_is_input = arg.parse()?;
        }
        "TestRunningOutput" => {
            config.test_running_output = arg.parse()?;
        }
        "TestOutputToDevNull" => {
            config.test_output_to_dev_null = arg.parse()?;
        }
        "TestOnlyKeepDebug" => {
            config.test_only_keep_debug = arg.parse()?;
        }
        "TestRelinkAfterRun" => {
            config.test_relink_after_run = arg.parse()?;
        }
        "DriverMode" => {
            config.driver_mode = Some(DriverMode::from_str(arg).map_err(|_| {
                error!(
                    "Unknown driver mode `{arg}`, supported options are: {}",
                    DriverMode::VARIANTS.join(",")
                )
            })?);
        }
        "MaxThunks" => {
            config.assertions.max_thunks = arg.parse()?;
        }
        "ExpectMinAllocAddress" => {
            config.assertions.min_alloc_address = Some(parse_number(arg.trim())?);
        }
        other => bail!("Unknown directive '{other}'"),
    }

    Ok(())
}

impl ProgramInputs {
    fn new(source_file: PathBuf) -> Self {
        Self { source_file }
    }

    fn build<'a>(
        &self,
        linker: &Linker,
        config: &'a Config,
        cross_arch: Option<Architecture>,
    ) -> Result<Program<'a>> {
        let inputs = self.build_inputs(linker, config, cross_arch)?;

        if config.test_update_in_place && linker.is_wild() {
            let _ = std::fs::remove_file(linker.output_path(self.name(), config));
        }

        let link_output = linker.link(self.name(), &inputs, config, cross_arch)?;

        if config.test_output_to_dev_null {
            let temp_dir = tempfile::tempdir()?;
            let output = temp_dir.path().join("null");
            create_symlink(Path::new("/dev/null"), &output)?;

            let mut command = link_output.command.clone();
            command.command.arg("-o").arg(&output);
            command.output_path = output.clone();
            command.run(config)?;

            ensure!(
                std::fs::symlink_metadata(&output)?.file_type().is_symlink(),
                "Linking to {} replaced the symlink to /dev/null",
                output.display()
            );
        }

        if config.test_update_in_place && matches!(linker, Linker::Wild) {
            self.run_update_in_place_test(&inputs, config, cross_arch, &link_output)?;
        }

        if config.test_hard_links && matches!(linker, Linker::Wild) {
            self.run_hard_links_test(&inputs, config, cross_arch, &link_output)?;
        }

        #[cfg(unix)]
        if config.test_output_is_input && linker.is_wild() {
            run_output_is_input_test(&link_output, cross_arch)?;
        }

        #[cfg(target_os = "linux")]
        if config.test_running_output && linker.is_wild() {
            self.run_running_output_test(&inputs, config, cross_arch, &link_output)?;
        }

        if config.test_only_keep_debug && linker.is_wild() {
            self.run_only_keep_debug_test(&inputs, config, cross_arch, &link_output)?;
        }

        #[cfg(target_os = "macos")]
        if config.test_relink_after_run && config.should_run && linker.is_wild() {
            self.run_relink_after_run_test(linker, &inputs, config, cross_arch, &link_output)?;
        }

        let shared_objects = inputs
            .into_iter()
            .filter(|input| input.path.extension().is_some_and(|ext| ext == "so"))
            .collect();

        if !config.remove_sections.is_empty() {
            remove_sections(&link_output, &config.remove_sections, cross_arch)?;
        }

        Ok(Program {
            link_output,
            assertions: &config.assertions,
            shared_objects,
        })
    }

    fn build_inputs(
        &self,
        linker: &Linker,
        config: &Config,
        cross_arch: Option<Architecture>,
    ) -> Result<Vec<LinkerInput>> {
        let primary = build_linker_input(
            &Dep {
                files: vec![FilenameArgumentPair::new(
                    &self.source_file,
                    ArgumentSet::empty(),
                )],
                input_type: InputType::Object,
                template: None,
                output_path: None,
                auto_add: true,
            },
            config,
            linker,
            cross_arch,
        );

        let mut inputs = vec![primary?];
        inputs.extend(build_inputs(config, linker, cross_arch)?);

        Ok(inputs)
    }

    fn name(&self) -> &str {
        self.source_file.file_name().unwrap().to_str().unwrap()
    }

    fn run_hard_links_test(
        &self,
        inputs: &[LinkerInput],
        config: &Config,
        cross_arch: Option<Architecture>,
        reference_output: &LinkOutput,
    ) -> Result {
        let path = &reference_output.binary;
        let original = std::fs::read(path)?;
        let sentinel = vec![0xa5; original.len() + 1024];
        let alias_dir = tempfile::tempdir_in(path.parent().unwrap())?;
        let alias = alias_dir.path().join("alias");
        std::fs::write(path, &sentinel)?;
        std::fs::hard_link(path, &alias)?;

        let relinked = Linker::Wild.link(self.name(), inputs, config, cross_arch)?;

        ensure!(
            std::fs::read(&alias)? == sentinel,
            "Relinking {} modified its hard link",
            path.display()
        );

        ensure!(
            std::fs::read(&relinked.binary)? == original,
            "Relinking {} changed the output",
            path.display()
        );

        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn run_running_output_test(
        &self,
        inputs: &[LinkerInput],
        config: &Config,
        cross_arch: Option<Architecture>,
        reference_output: &LinkOutput,
    ) -> Result {
        use std::os::unix::fs::MetadataExt as _;

        let path = &reference_output.binary;
        let mut original = std::fs::File::open(path)?;
        let before = original.metadata()?;
        let previous = std::fs::read(path)?;

        let mut child = spawn_with_retry(
            Command::new(path)
                .arg("wait-for-eof")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
            TEST_BINARY_TIMEOUT,
        )?;

        let result = (|| -> Result {
            let mut strict = reference_output.command.clone();
            strict
                .command
                .arg(strict.invocation_mode.format_arg("--update-in-place"));
            let mut strict_config = config.clone();
            strict_config.should_error = true;
            strict_config
                .expect_stderr
                .push(ErrorMatcher::new("Text file busy")?);
            strict.run(&strict_config)?;
            let after = std::fs::metadata(path)?;

            ensure!(
                (before.dev(), before.ino()) == (after.dev(), after.ino())
                    && std::fs::read(path)? == previous,
                "Rejected --update-in-place changed the running output"
            );

            let relinked = Linker::Wild.link(self.name(), inputs, config, cross_arch)?;
            let after = std::fs::metadata(&relinked.binary)?;
            ensure!(
                (before.dev(), before.ino()) != (after.dev(), after.ino()),
                "Relinking a running executable did not replace its inode"
            );

            let mut bytes = Vec::new();
            original.read_to_end(&mut bytes)?;

            ensure!(
                bytes == previous,
                "Relinking changed the running output's contents"
            );

            ensure!(
                std::fs::read(&relinked.binary)? == previous,
                "Relinking changed the new output's contents"
            );

            drop(child.stdin.take());
            let status = wait_for_child(&mut child, config.test_config.test_binary_timeout)?
                .context("Previous output ran for too long")?;

            ensure!(
                status.code() == Some(EXIT_SUCCESS),
                "Previous output changed behavior: {status}"
            );
            Ok(())
        })();

        let _ = child.kill();
        let _ = child.wait();
        result
    }

    fn run_update_in_place_test(
        &self,
        inputs: &[LinkerInput],
        config: &Config,
        cross_arch: Option<Architecture>,
        reference_output: &LinkOutput,
    ) -> Result {
        let original_content = std::fs::read(&reference_output.binary)
            .with_context(|| format!("Failed to read: {}", reference_output.binary.display()))?;

        // Create initial file with random data and a different length.
        let random_data = rand::random_iter()
            .take(original_content.len() + 1024)
            .collect_vec();

        // Force-enable --update-in-place and specify an odd number of threads, which serves to
        // validate that we don't produce different output based on number of threads.
        let mut config_update_in_place = config.clone();
        let args: &[&str] = match config.linker_driver {
            LinkerDriver::Compiler(_) => &["-Wl,--update-in-place,--threads=3"],
            LinkerDriver::Direct(_) => &["--update-in-place", "--threads=3"],
        };
        config_update_in_place
            .wild_extra_linker_args
            .args
            .extend(args.iter().map(|a| a.to_string()));

        let path = &reference_output.binary;

        std::fs::write(path, &random_data)
            .with_context(|| format!("Failed to write: {}", path.display()))?;

        let updated_link_output =
            Linker::Wild.link(self.name(), inputs, &config_update_in_place, cross_arch)?;

        // Verify the content matches the first build
        let final_content = std::fs::read(&updated_link_output.binary).with_context(|| {
            format!(
                "Failed to read second build output: {}",
                updated_link_output.binary.display()
            )
        })?;

        if original_content != final_content {
            let diffs = sections_with_diffs(&original_content, &final_content)?;

            let original_path = add_to_path(path, ".original");
            std::fs::write(&original_path, &original_content)
                .with_context(|| format!("Failed to write {}", original_path.display()))?;

            bail!(
                "Update-in-place test failed for {file}: content of {path} differs \
                from {original} after update-in-place linking. Original size: {original_len}, \
                Final size: {final_len}. Diffs:\n{diffs:#?}\n\
                Rerun with:\n{cmd}",
                file = self.name(),
                path = path.display(),
                original = original_path.display(),
                original_len = original_content.len(),
                final_len = final_content.len(),
                cmd = updated_link_output.command,
            );
        }

        Ok(())
    }

    /// When `TestOnlyKeepDebug:true`, re-links the same inputs with `--strip-debug` and
    /// compares the two outputs to verify the invariants of the `--only-keep-debug` feature.
    ///
    /// The core invariant is that `--strip-debug` and `--only-keep-debug` must produce
    /// identical virtual-address layouts for all allocatable sections and symbols.
    fn run_only_keep_debug_test(
        &self,
        inputs: &[LinkerInput],
        config: &Config,
        cross_arch: Option<Architecture>,
        debug_output: &LinkOutput,
    ) -> Result {
        // Build a reference config: same inputs, but with --strip-debug instead of
        // --only-keep-debug.
        let mut ref_config = config.clone();
        ref_config.config_name = format!("{}-reference", config.config_name);
        let replace_flag = |args: &mut Vec<String>| {
            for a in args.iter_mut() {
                match a.as_str() {
                    "--only-keep-debug" => *a = "--strip-debug".to_string(),
                    "-Wl,--only-keep-debug" => *a = "-Wl,--strip-debug".to_string(),
                    _ => {}
                }
            }
        };
        replace_flag(&mut ref_config.linker_args.args);
        replace_flag(&mut ref_config.wild_extra_linker_args.args);
        ref_config.test_only_keep_debug = false;

        // Create the build directory for the reference config.
        std::fs::create_dir_all(ref_config.build_dir())
            .with_context(|| format!("Failed to create {}", ref_config.build_dir().display()))?;

        let ref_output = Linker::Wild.link(self.name(), inputs, &ref_config, cross_arch)?;

        verify_only_keep_debug(&ref_output.binary, &debug_output.binary)
            .context("TestOnlyKeepDebug verification failed")?;

        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn run_relink_after_run_test(
        &self,
        linker: &Linker,
        inputs: &[LinkerInput],
        config: &Config,
        cross_arch: Option<Architecture>,
        reference_output: &LinkOutput,
    ) -> Result {
        use std::os::unix::fs::MetadataExt as _;

        let file = std::fs::File::open(&reference_output.binary)
            .with_context(|| format!("Failed to open {}", reference_output.binary.display()))?;

        reference_output
            .run_with_exit(cross_arch, EXIT_SUCCESS)
            .with_context(|| format!("Failed to run {}", reference_output.binary.display()))?;

        let reference_output = linker.link(self.name(), inputs, config, cross_arch)?;
        let metadata = file.metadata()?;
        let relinked_metadata = std::fs::metadata(&reference_output.binary)?;

        ensure!(
            (metadata.dev(), metadata.ino()) != (relinked_metadata.dev(), relinked_metadata.ino()),
            "Reused inode for {} when relinking",
            reference_output.binary.display()
        );

        Ok(())
    }
}

/// Removes the specified sections from the output file.
fn remove_sections(
    link_output: &LinkOutput,
    section_names: &[String],
    cross_arch: Option<Architecture>,
) -> Result {
    let objcopy = match cross_arch {
        Some(arch) => format!("{arch}-linux-gnu-objcopy"),
        None => "objcopy".to_owned(),
    };

    let mut command = Command::new(objcopy);
    for section_name in section_names {
        command.arg("--remove-section").arg(section_name);
    }
    command.arg(&link_output.binary);
    let output = command.output().context("Failed to run objcopy")?;
    if !output.status.success() {
        bail!(
            "objcopy reported error:\n{}{}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
    }
    Ok(())
}

/// Returns the unique section names in which `bytes_a` differs from `bytes_b`.
fn sections_with_diffs(bytes_a: &[u8], bytes_b: &[u8]) -> Result<Vec<SectionDiff>> {
    let file =
        object::File::parse(bytes_a).context("Failed to parse output with --update-in-place")?;

    let mut sections = HashMap::new();

    for (offset, (a, b)) in bytes_a.iter().zip(bytes_b).enumerate() {
        if a == b {
            continue;
        }

        let offset = offset as u64;

        let section_with_diff = file.sections().find(|section| {
            section.file_range().is_some_and(|start_and_len| {
                (start_and_len.0..start_and_len.0 + start_and_len.1).contains(&offset)
            })
        });

        let (section_start, section_size) = section_with_diff
            .as_ref()
            .and_then(|s| s.file_range())
            .unwrap_or((0, 0));

        let name_bytes = section_with_diff
            .map(|s| s.name_bytes())
            .transpose()?
            .unwrap_or(b"Section not found");

        let info = sections.entry(name_bytes).or_insert_with(|| SectionDiff {
            name: String::from_utf8_lossy(name_bytes).into_owned(),
            section_start,
            section_size,
            offsets_with_diff: Vec::new(),
        });

        info.offsets_with_diff.push(offset);
    }

    let mut sections = sections.into_values().collect_vec();
    sections.sort_by_key(|s| s.section_start);

    Ok(sections)
}

struct SectionDiff {
    name: String,
    section_start: u64,
    section_size: u64,
    offsets_with_diff: Vec<u64>,
}

impl Debug for SectionDiff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{name} (0x{start:x}..0x{end:x}) ",
            name = self.name,
            start = self.section_start,
            end = self.section_start + self.section_size
        )?;
        if self.offsets_with_diff.len() <= 8 {
            write!(f, "{:x?}", self.offsets_with_diff)?;
        } else {
            write!(
                f,
                "{} bytes differ between 0x{:x} and 0x{:x}",
                self.offsets_with_diff.len(),
                self.offsets_with_diff[0],
                self.offsets_with_diff[self.offsets_with_diff.len() - 1]
            )?;
        }
        Ok(())
    }
}

#[allow(clippy::unnecessary_wraps)]
fn default_test_binary_timeout() -> Option<Duration> {
    // How long test binaries are allowed to run for by default. Generally these should only take a
    // few milliseconds, however when running lots of testing parallel there can be quite a bit of
    // load on the system, which can mean that the test binaries take longer to start, so we need to
    // be somewhat generous here to avoid flakes.
    Some(TEST_BINARY_TIMEOUT)
}

const TEST_BINARY_TIMEOUT: Duration = std::time::Duration::from_secs(10);
const EXIT_SUCCESS: i32 = 42;

impl LinkOutput {
    fn run_with_exit(&self, cross_arch: Option<Architecture>, expected_exit: i32) -> Result {
        if self.command.config.platform == PlatformKind::Wasm {
            return run_wasm_with_wasmtime(
                &self.binary,
                self.linker_used.name(),
                self.command.config.run_dyn_sym.as_deref(),
                self.command.config.wasm_runner.as_deref(),
                &self.command.config.wasm_preloads,
            );
        }

        let mut command = if let Some(arch) = cross_arch {
            let mut c = Command::new(format!("qemu-{arch}"));
            if let Some(cpu) = arch.qemu_cpu() {
                c.arg("-cpu").arg(cpu);
            }
            if !arch.uses_multilib_fallback() {
                c.arg("-L");
                c.arg(arch.get_cross_sysroot_path());
            }

            let extra_lib_paths = arch.qemu_extra_lib_paths();
            if !extra_lib_paths.is_empty() {
                c.arg("-E");
                c.arg(format!("LD_LIBRARY_PATH={}", extra_lib_paths.join(":")));
            }

            c.arg(&self.binary);
            c
        } else if self.command.config.platform == PlatformKind::MinGW {
            let mut c = prepare_wine(&self.command.config.test_config)?.wine_command();
            c.arg(&self.binary);
            c
        } else {
            Command::new(&self.binary)
        };

        // Similarly to cargo test, capture all the run-time output, since it may contain useful
        // error messages. We only show it if the exit status is a failure since otherwise messages
        // that are expected, e.g. panic messages, would be potentially confusing to see.
        let (mut recv, send) = std::io::pipe()?;
        command.stdout(send.try_clone()?).stderr(send);

        let spawn_result = spawn_with_retry(&mut command, Duration::from_secs(10));

        let mut child = spawn_result.with_context(|| {
            format!(
                "Command `{}` failed",
                command.get_program().to_string_lossy()
            )
        })?;

        // Drop pipes from command. While they are open, our `recv_to_end` call below can't finish.
        command.stdout(Stdio::null());
        command.stderr(Stdio::null());

        let mut output = Vec::new();

        let status = std::thread::scope(|scope| -> Result<ExitStatus> {
            scope.spawn(|| {
                let _ = recv.read_to_end(&mut output);
            });

            wait_for_child(
                &mut child,
                self.command.config.test_config.test_binary_timeout,
            )?
            .context("Binary ran for too long")
        })?;

        let output = String::from_utf8_lossy(&output);

        if status.code() != Some(expected_exit) {
            bail!(
                "Binary exited with unexpected {status} (expected {expected_exit}): {output}\nCommand:\n  {command:?}"
            );
        }

        Ok(())
    }

    fn run_as_dynlib(&self, entry_sym: &str) -> Result {
        // SAFETY: It is not safe. However, we assume that our test cases do not break anything.
        // In particular: All initialization, termination and entry routines of the shared library
        // need to be safe and entry_sym has to be of type `extern "C" fn() -> i32`.
        let exit_code = unsafe {
            let lib = Library::new(&self.binary)
                .map_err(|e| error!("{}", std::error::Error::source(&e).unwrap_or(&e)))
                .with_context(|| {
                    format!(
                        "Cannot load shared library {}",
                        self.binary.to_string_lossy()
                    )
                })?;
            let entry = lib
                .get::<unsafe extern "C" fn() -> i32>(entry_sym)
                .with_context(|| format!("Cannot find entry point symbol {entry_sym}"))?;
            entry()
        };

        if exit_code != EXIT_SUCCESS {
            bail!("Function {entry_sym} exited with unexpected status code {exit_code}.");
        }

        Ok(())
    }
}

fn wait_for_child(child: &mut Child, timeout: Option<Duration>) -> Result<Option<ExitStatus>> {
    let Some(timeout) = timeout else {
        return Ok(Some(child.wait()?));
    };
    let status = child.wait_timeout(timeout)?;
    if status.is_none() {
        child.kill()?;
        child.wait()?;
    }
    Ok(status)
}

/// Attempts to spawn `command`. If that fails due to ETXTBSY, then retries until the timeout is
/// reached. Other errors do not result in retries. This works around the fact that writing then
/// executing a file from a multi-threaded program on Linux is inherently racy and there's not
/// currently any way to truly fix it. The problem occurs if other threads are spawning subprocesses
/// at the same time as our thread is writing the executable. When that happens the subprocess from
/// the other thread inherits the file descriptor and potentially also the mmaps for the executable
/// that we're writing. That means that once we close the file, the other subprocess still has it
/// open, so when we attempt to execute it, we can't because it's locked due to the other process
/// still having it open. Linux 6.11 fixed this problem by removing ETXTBSY, but unfortunately that
/// got reverted. Someday, we might get O_CLOFORK, but that would only help if the associated mmap
/// isn't cloned. In the meantime, our options are (a) only write executables from subprocesses -
/// but then we don't get to test in-process use of libwild or (b) this retry logic. See also
/// https://github.com/rust-lang/rust/issues/114554
fn spawn_with_retry(command: &mut Command, timeout: Duration) -> Result<std::process::Child> {
    let start = Instant::now();
    let mut delay = Duration::from_millis(10);
    loop {
        match command.spawn() {
            Ok(child) => return Ok(child),
            Err(error) => {
                if start.elapsed() >= timeout || error.kind() != ErrorKind::ExecutableFileBusy {
                    return Err(error.into());
                }

                std::thread::sleep(delay);
                delay *= 2;
            }
        }
    }
}

impl Display for Program<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Binary `{}`. Relink with:\n{}",
            self.link_output.binary.display(),
            self.link_output.command
        )
    }
}

impl Display for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Display::fmt(&self.config_name, f)
    }
}

#[derive(Debug, Clone)]
struct LinkerInput {
    prefix_arg: Option<&'static str>,
    path: PathBuf,
    command: Option<LinkCommand>,
    messages: Option<LinkerMessages>,
    template: Option<Vec<String>>,
    auto_add: bool,
}

impl LinkerInput {
    fn new(path: PathBuf) -> LinkerInput {
        LinkerInput {
            prefix_arg: None,
            path,
            command: None,
            messages: None,
            template: None,
            auto_add: true,
        }
    }

    fn with_command(path: PathBuf, command: LinkCommand, messages: LinkerMessages) -> LinkerInput {
        LinkerInput {
            prefix_arg: None,
            path,
            command: Some(command),
            messages: Some(messages),
            template: None,
            auto_add: true,
        }
    }

    fn new_prefixed(path: PathBuf, prefix: &'static str) -> LinkerInput {
        LinkerInput {
            prefix_arg: Some(prefix),
            path,
            command: None,
            messages: None,
            template: None,
            auto_add: true,
        }
    }
}

struct BuiltObject {
    path: PathBuf,
    inputs: Vec<LinkerInput>,
}
impl BuiltObject {
    fn inputs(&self) -> Vec<LinkerInput> {
        let mut inputs = vec![LinkerInput::new(self.path.clone())];
        inputs.extend(self.inputs.iter().cloned());
        inputs
    }
}

fn build_inputs(
    config: &Config,
    linker: &Linker,
    cross_arch: Option<Architecture>,
) -> Result<Vec<LinkerInput>> {
    let mut inputs = Vec::new();
    for step in &config.build_steps {
        match step {
            BuildStep::Input(dep) => {
                inputs.push(build_linker_input(dep, config, linker, cross_arch)?);
            }
            BuildStep::Copy {
                source,
                destination,
            } => {
                let destination = parse_output_path(&expand_test_arg_placeholders(
                    destination.to_str().context("Non-UTF-8 copy destination")?,
                    config,
                ))?;
                copy_to_build_dir(&config.source_path(source), &destination, config)?;
            }
            BuildStep::Symlink { target, link } => {
                let target = config.build_dir().join(target);
                let link = config.build_dir().join(link);
                if let Ok(existing) = std::fs::read_link(&link) {
                    ensure!(
                        existing == target,
                        "Unexpected symlink target at {}",
                        link.display()
                    );
                } else {
                    std::fs::create_dir_all(link.parent().unwrap())?;
                    create_symlink(&target, &link)?;
                }
            }
        }
    }
    Ok(inputs)
}

fn copy_to_build_dir(source: &Path, destination: &Path, config: &Config) -> Result<PathBuf> {
    let destination = config.build_dir().join(destination);
    if source != destination {
        std::fs::create_dir_all(destination.parent().unwrap())?;
        std::fs::copy(source, &destination).with_context(|| {
            format!(
                "Failed to copy `{}` to `{}`",
                source.display(),
                destination.display()
            )
        })?;
    }
    Ok(destination)
}

/// Creates a linker input from a source file. This will be either an object file or an archive.
fn build_linker_input(
    dep: &Dep,
    config: &Config,
    linker: &Linker,
    cross_arch: Option<Architecture>,
) -> Result<LinkerInput> {
    if let [single_file] = dep.files.as_slice()
        && single_file.path.extension().is_some_and(|e| e == "a")
    {
        ensure!(
            dep.output_path.is_none(),
            "as() is not supported when using a prebuilt archive"
        );
        let mut input = LinkerInput::new(
            config.source_path(single_file.path.to_str().context("Non-UTF-8 source path")?),
        );
        input.template = dep.template.clone();
        input.auto_add = dep.auto_add;
        return Ok(input);
    }

    let config = config.config_for_deps();

    let objects = dep
        .files
        .iter()
        .map(|file| build_obj(file, &config, linker, dep.input_type, cross_arch))
        .collect::<Result<Vec<BuiltObject>>>()?;

    // When building archives or shared objects, we use the name of the first object to determine
    // the name.
    let first_obj_path = &objects
        .first()
        .context("At least one object is required")?
        .path;

    let first_source_filename = dep
        .files
        .first()
        .context("At least one file is required")?
        .path
        .file_name()
        .unwrap();

    let archive_basename = Path::new(first_source_filename)
        .file_stem()
        .context("Invalid source filename")?;

    let archive_path = dep.output_path.as_ref().map_or_else(
        || {
            config
                .build_dir()
                .join(archive_basename)
                .with_extension("a")
        },
        |path| config.build_dir().join(path),
    );

    let mut linker_input = match dep.input_type {
        InputType::Archive
        | InputType::ThinArchive
        | InputType::FatArchive
        | InputType::FatArchive64 => {
            let thin = matches!(dep.input_type, InputType::ThinArchive);
            std::fs::create_dir_all(archive_path.parent().unwrap())?;
            make_archive(&archive_path, &objects, thin, &config)?;
            if let Some(fat_kind) = dep.input_type.fat_kind() {
                let fat_archive_path = config
                    .build_dir()
                    .join(archive_basename)
                    .with_extension("fat.a");

                match fat_kind {
                    FatKind::Bit32 => make_macho_fat_file::<object::read::macho::FatArch32>(
                        &fat_archive_path,
                        &archive_path,
                    )?,
                    FatKind::Bit64 => make_macho_fat_file::<object::read::macho::FatArch64>(
                        &fat_archive_path,
                        &archive_path,
                    )?,
                }

                LinkerInput::new(fat_archive_path)
            } else {
                LinkerInput::new(archive_path)
            }
        }
        InputType::BsdArchive => {
            if !is_newer(&archive_path, objects.iter().map(|o| &o.path)) {
                make_bsd_archive(&archive_path, &objects)?;
            }
            LinkerInput::new(archive_path)
        }
        InputType::Object | InputType::FatObject | InputType::FatObject64 => {
            if objects.len() > 1 {
                bail!(
                    "Multiple source files on a single line is only supported with Shared/Archive"
                );
            }

            let mut path = first_obj_path.clone();
            if let Some(fat_kind) = dep.input_type.fat_kind() {
                let fat_path = config
                    .build_dir()
                    .join(archive_basename)
                    .with_extension("fat.o");

                match fat_kind {
                    FatKind::Bit32 => {
                        make_macho_fat_file::<object::read::macho::FatArch32>(&fat_path, &path)?;
                    }
                    FatKind::Bit64 => {
                        make_macho_fat_file::<object::read::macho::FatArch64>(&fat_path, &path)?;
                    }
                }

                path = fat_path;
            }

            LinkerInput::new(path)
        }
        InputType::SharedObject
        | InputType::Relocatable
        | InputType::FatDylib
        | InputType::FatDylib64 => {
            if dep.output_path.is_some() {
                ensure!(
                    config.so_single_linker.is_some(),
                    "Shared inputs using as() must also set SoSingleLinker"
                );
            }
            let linker = config.so_single_linker.as_ref().unwrap_or(linker);
            let kind = if dep.input_type == InputType::Relocatable {
                IntermediateKind::Partial
            } else {
                IntermediateKind::Shared
            };
            let ext = config.platform.intermediate_extension(kind)?;
            let obj_path = dep.output_path.as_ref().map_or_else(
                || first_obj_path.with_extension(format!("{linker}.{ext}")),
                |path| config.build_dir().join(path),
            );
            std::fs::create_dir_all(obj_path.parent().unwrap())?;
            let mut out =
                linker.link_intermediate(&objects, &obj_path, &config, cross_arch, kind)?;
            let assertions = Assertions::default();
            assertions
                .check_path(&out.path, linker)
                .with_context(|| format!("Assertions failed for `{}`", out.path.display()))?;

            if let Some(fat_kind) = dep.input_type.fat_kind() {
                let fat_path = config
                    .build_dir()
                    .join(archive_basename)
                    .with_extension("fat.dylib");

                match fat_kind {
                    FatKind::Bit32 => {
                        make_macho_fat_file::<object::read::macho::FatArch32>(
                            &fat_path, &obj_path,
                        )?;
                    }
                    FatKind::Bit64 => {
                        make_macho_fat_file::<object::read::macho::FatArch64>(
                            &fat_path, &obj_path,
                        )?;
                    }
                }

                out.path = fat_path;
            }

            out
        }
        InputType::LinkerScript => LinkerInput::new_prefixed(first_obj_path.to_owned(), "-T"),
        InputType::AugmentLinkerScript => LinkerInput::new(first_obj_path.to_owned()),
    };

    if matches!(
        dep.input_type,
        InputType::Object | InputType::LinkerScript | InputType::AugmentLinkerScript
    ) && let Some(path) = &dep.output_path
    {
        linker_input.path = copy_to_build_dir(&linker_input.path, path, &config)?;
    }

    linker_input.template = dep.template.clone();
    linker_input.auto_add = dep.auto_add;

    Ok(linker_input)
}

const MACHO_PAGE_ALIGNMENT: usize = 16384;

/// Reads `contents_path` and puts it into a MachO fat object (`output_path`) containing just that
/// one file.
fn make_macho_fat_file<A: FatArch>(output_path: &Path, contents_path: &Path) -> Result {
    let input = std::fs::read(contents_path)
        .with_context(|| format!("Failed to read {}", contents_path.display()))?;

    let mut output = Vec::new();

    let header_end = size_of::<object::macho::FatHeader>() + size_of::<A>();
    let offset = header_end.next_multiple_of(MACHO_PAGE_ALIGNMENT);

    output.extend_from_slice(object::bytes_of(&object::macho::FatHeader {
        magic: A::MAGIC.into(),
        nfat_arch: 1.into(),
    }));

    A::write_entry(
        &mut output,
        object::macho::CPU_TYPE_ARM64,
        object::macho::CpuSubtype(0),
        offset,
        input.len(),
        MACHO_PAGE_ALIGNMENT,
    )?;

    let padding_size = offset - header_end;
    output.extend(std::iter::repeat_n(0, padding_size));

    output.extend_from_slice(&input);

    std::fs::write(output_path, &output)
        .with_context(|| format!("Failed to write {}", output_path.display()))
}

#[derive(Debug, Eq, PartialEq)]
enum CompilerKind {
    C,
    Rust,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CLanguage {
    C,
    Cpp,
}

fn get_c_compiler(
    compiler: &str,
    c_language: CLanguage,
    cross_arch: Option<Architecture>,
) -> Result<Command> {
    let (compiler, extra_arg) = match (cross_arch, compiler, c_language) {
        (None, "gcc", CLanguage::C) => ("gcc".to_string(), None),
        (None, "gcc", CLanguage::Cpp) => ("g++".to_string(), None),
        (_, "clang", CLanguage::C) => ("clang".to_string(), None),
        (_, "clang" | "clang++", CLanguage::Cpp) => ("clang++".to_string(), None),
        (
            Some(
                arch @ (Architecture::AArch64
                | Architecture::RiscV64
                | Architecture::LoongArch64
                | Architecture::Ppc64
                | Architecture::RiscV32
                | Architecture::I386),
            ),
            "gcc" | "g++",
            lang,
        ) => {
            let suffix = match lang {
                CLanguage::C => "gcc",
                CLanguage::Cpp => "g++",
            };
            let cross_compiler = format!("{}-{suffix}", arch.cross_triplet());
            if arch.uses_multilib_fallback() {
                (suffix.to_string(), Some("-m32"))
            } else {
                (cross_compiler, None)
            }
        }
        // TODO: This is ad-hoc
        (_, "x86_64-w64-mingw32-gcc", lang) => (
            match lang {
                CLanguage::C => "x86_64-w64-mingw32-gcc".to_string(),
                CLanguage::Cpp => "x86_64-w64-mingw32-g++".to_string(),
            },
            None,
        ),
        _ => bail!("Unsupported compiler and or architecture `{compiler}` / {cross_arch:?}"),
    };

    let mut command = Command::new(compiler);
    if let Some(arg) = extra_arg {
        command.arg(arg);
    }
    Ok(command)
}

/// Builds some C source and returns the path to the object file.
fn build_obj(
    file: &FilenameArgumentPair,
    config: &Config,
    linker: &Linker,
    input_type: InputType,
    cross_arch: Option<Architecture>,
) -> Result<BuiltObject> {
    build_obj_in_dir(
        file,
        config,
        linker,
        input_type,
        cross_arch,
        &config.build_dir(),
    )
}

fn build_obj_in_dir(
    file: &FilenameArgumentPair,
    config: &Config,
    linker: &Linker,
    input_type: InputType,
    cross_arch: Option<Architecture>,
    output_dir: &Path,
) -> Result<BuiltObject> {
    let src_path = config.source_path(file.path.to_str().context("Non-UTF-8 source path")?);

    if input_type.is_linker_script() {
        let content = std::fs::read_to_string(&src_path)
            .with_context(|| format!("Failed to read linker script `{}`", src_path.display()))?;
        let path = if content.contains(TEMPLATE_OUT_DIR_PLACEHOLDER) {
            let expanded = expand_test_arg_placeholders(&content, config);
            let out_path = config.build_dir().join(src_path.file_name().unwrap());
            std::fs::create_dir_all(config.build_dir())?;
            std::fs::write(&out_path, expanded).with_context(|| {
                format!(
                    "Failed to write generated linker script `{}`",
                    out_path.display()
                )
            })?;
            out_path
        } else {
            src_path
        };
        return Ok(BuiltObject {
            path,
            inputs: Vec::new(),
        });
    }

    let mut config = config.clone();

    if input_type == InputType::SharedObject {
        config = parse_single_config(&src_path, &config)?;
    }

    let inputs = build_inputs(&config, linker, cross_arch)?;

    if src_path.extension().is_some_and(|ext| ext == "wat") {
        return build_wat_obj(&src_path, &config, inputs);
    }

    let Some((mut command, compiler_kind)) = compiler_for_file(&src_path, cross_arch, &config)?
    else {
        return Ok(BuiltObject {
            path: src_path,
            inputs,
        });
    };

    // For Rust programs, we don't have an easy way to separate compilation from linking, so we
    // output Rust compilation to a directory containing copies of the object files and a script to
    // perform the link step.
    let suffix = match compiler_kind {
        CompilerKind::C => ".o",
        CompilerKind::Rust => ".d",
    };

    // We may be building multiple things with the same name in parallel from different test
    // processes, so we change to the build directory for the current test, so that if the compiler
    // writes temporary files to the working directory, they won't collide.
    command.current_dir(config.build_dir());

    let mut compiler_args = if input_type == InputType::SharedObject {
        config.compiler_so_args.args.clone()
    } else {
        config.compiler_args.args.clone()
    };

    compiler_args.extend_from_slice(&file.args.args);

    let output_path = add_to_path(&output_dir.join(file.path.file_name().unwrap()), suffix);

    let deps_path = add_to_path(&output_path, ".deps");

    match compiler_kind {
        CompilerKind::C => {
            command.arg("-O0");

            if let Some(v) = config.variant_num {
                command.arg(format!("-DVARIANT={v}"));
            }

            // If we're trying to run the tests with an old version of gcc, and it doesn't support
            // an attribute that we're using like `retain`, it's better to fail right then rather
            // than trying to continue and getting a harder-to-diagnose failure.
            command.arg("-Werror=attributes");

            // Ask GCC to colourise its output even though we're capturing it, but only if we think
            // our output is likely to support colours.
            if should_emit_colour() {
                command.arg("-fdiagnostics-color=always");
            }

            add_cross_args(&mut command, &compiler_args, cross_arch, config.platform);

            if config.platform == PlatformKind::Elf
                && config.arch == Architecture::X86_64
                && matches!(config.compiler.as_str(), "gcc" | "g++")
            {
                // A few distros set this to yes by default. Make "no" explicit to minimise
                // differences between what we test on different distros.
                command.arg("-Wa,-mx86-used-note=no");
            }

            command.arg("-c");

            command.arg("-MF");
            command.arg(&deps_path);
            command.arg("-MD");

            if config.platform == PlatformKind::MachO {
                command.arg("-mmacosx-version-min=11.0");
            } else if config.platform == PlatformKind::MinGW {
                command.args(["-ffreestanding", "-mno-stack-arg-probe"]);
            }
        }
        CompilerKind::Rust => {
            let wild = wild_path().to_str().context("Need UTF-8 path")?.to_owned();

            command
                .env("WILD_SAVE_SKIP_LINKING", "1")
                .args(config.rustc_channel.as_arg());

            if config.platform == PlatformKind::Wasm {
                command
                    .args(["-C", &format!("linker={wild}")])
                    .args(["-C", "linker-flavor=wasm-ld"]);
            } else {
                command
                    .args(["-C", "linker=clang"])
                    .args(["-C", &format!("link-arg=--ld-path={wild}")]);
            }

            if let Some(arch) = cross_arch {
                // Debian sets sysroot to `/` and uses real paths for libraries in linker scripts.
                // So using real sysroot path breaks linking.
                if !is_host_debian_based()
                    && config.platform != PlatformKind::Wasm
                    && !arch.uses_multilib_fallback()
                {
                    command.args([
                        "-C",
                        &format!("link-arg=--sysroot={}", arch.get_cross_sysroot_path()),
                    ]);
                }
            }

            if let Some(arch) = cross_arch {
                let target = get_target(&compiler_args).unwrap_or_else(|_| {
                    command.arg(format!(
                        "--target={}",
                        arch.default_target_triple_rustc(config.platform)
                    ));
                    arch.default_target_triple(config.platform)
                });
                if config.platform != PlatformKind::Wasm {
                    let target_underscore = target.replace('-', "_");
                    let target_triple = target.replace("-unknown", "");

                    command.env(
                        format!("CC_{target_underscore}"),
                        format!("{target_triple}-gcc"),
                    );

                    command.env(
                        format!("AR_{target_underscore}"),
                        format!("{target_triple}-ar"),
                    );

                    command.arg(format!("-Clink-arg=--target={target}"));
                }
            }

            if is_musl_used() {
                command.args(["-C", "target-feature=-crt-static"]);
            }

            if input_type == InputType::SharedObject {
                command.arg("--crate-type").arg("cdylib");
            }
        }
    }

    // If we haven't run previously or we're compiling rust code, there won't be a deps file. In
    // that case, our deps is just the source file.
    let deps = parse_deps_file(&deps_path).unwrap_or_else(|_| vec![src_path.clone()]);

    command.arg(&src_path);

    command.args(compiler_args);

    if config.platform == PlatformKind::Elf
        && compiler_kind == CompilerKind::C
        && src_path.extension().is_some_and(|ext| ext != "s")
    {
        ensure!(
            command
                .get_args()
                .filter_map(|arg| arg.to_str())
                .any(is_compilation_mode_flag),
            "{} (configuration {}): specify an explicit compilation mode in {} or per-input arguments (e.g. -fPIE, -fPIC, or -fno-pie)",
            src_path.display(),
            config.config_name,
            if input_type == InputType::SharedObject {
                "CompSoArgs"
            } else {
                "CompArgs"
            },
        );
    }

    verify_path_unique_for_args(&output_path, &command)?;

    match compiler_kind {
        CompilerKind::C => {
            command.arg("-o").arg(&output_path);
        }
        CompilerKind::Rust => {
            command.env("WILD_SAVE_DIR", &output_path);
        }
    }

    let needs_run_with = command.get_envs().any(|(key, _)| key == "WILD_SAVE_DIR");

    // If we're creating a run-with file, then check timestamp on that rather than the directory.
    // Otherwise if a previous run created the directory but failed to create the file, we won't
    // rerun.
    let output_file = if needs_run_with {
        run_with_path(&output_path)
    } else {
        output_path.clone()
    };

    if command_line_unchanged(&command, &output_file) && is_newer(&output_file, deps.iter()) {
        return Ok(BuiltObject {
            path: output_path,
            inputs,
        });
    }

    let output = command.output().with_context(|| {
        format!(
            "Failed to run `{}`",
            command.get_program().to_string_lossy()
        )
    })?;

    if !output.status.success() {
        bail!(
            "Compilation failed to run: {}\nOutput:\n{}{}",
            command_as_str(&command),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    write_cmd_file(&command, &output_file)?;

    if needs_run_with {
        post_process_rust_run_script(&output_path).with_context(|| {
            format!(
                "Failed to process run-with script after running: {}\nOutput\n{}{}",
                command_as_str(&command),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        })?;
    }

    Ok(BuiltObject {
        path: output_path,
        inputs,
    })
}

fn should_emit_colour() -> bool {
    std::io::stdout().is_terminal()
        || std::env::var("CARGO_TERM_COLOR").as_deref() == Ok("always")
        || std::env::var("NEXTEST").is_ok()
}

fn is_compilation_mode_flag(arg: &str) -> bool {
    matches!(
        arg,
        "-fPIE" | "-fpie" | "-fPIC" | "-fpic" | "-fno-PIE" | "-fno-pie" | "-fno-PIC" | "-fno-pic"
    )
}

fn is_output_mode_flag(arg: &str) -> bool {
    matches!(
        arg,
        "-pie"
            | "--pie"
            | "-no-pie"
            | "--no-pie"
            | "-static"
            | "-static-pie"
            | "-shared"
            | "--shared"
            | "-Bshareable"
            | "-r"
            | "--relocatable"
    )
}

fn cmd_path(output_path: &Path) -> PathBuf {
    add_to_path(output_path, ".cmd")
}

/// Returns whether the command-line used to produce `output_path` is the same as previously used.
fn command_line_unchanged(command: &Command, output_path: &Path) -> bool {
    let cmd_path = cmd_path(output_path);
    if let Ok(existing_cmd) = std::fs::read_to_string(&cmd_path) {
        existing_cmd == command_as_str(command)
    } else {
        false
    }
}

fn write_cmd_file(command: &Command, output_file: &Path) -> Result {
    let cmd_path = cmd_path(output_file);
    std::fs::write(&cmd_path, command_as_str(command))?;
    Ok(())
}

/// Verifies that if we've created or considered creating `output_path` previously in this process,
/// that it was with the same command-line.
fn verify_path_unique_for_args(output_path: &Path, command: &Command) -> Result {
    static PATH_TO_COMMAND: LazyLock<Mutex<HashMap<PathBuf, String>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    let cmd_string = command_as_str(command);

    let mut lock = PATH_TO_COMMAND.lock().unwrap();

    match lock.entry(output_path.to_owned()) {
        std::collections::hash_map::Entry::Occupied(occupied_entry) => {
            let existing = occupied_entry.get();
            if existing != &cmd_string {
                bail!(
                    "Tried to create {} multiple times with different command lines:\n{}\n{}",
                    output_path.display(),
                    existing,
                    cmd_string
                );
            }
        }
        std::collections::hash_map::Entry::Vacant(vacant_entry) => {
            vacant_entry.insert(cmd_string);
        }
    }

    Ok(())
}

/// Adds arguments required for cross-compiling/linking.
fn add_cross_args(
    command: &mut Command,
    compiler_args: &[String],
    cross_arch: Option<Architecture>,
    platform: PlatformKind,
) {
    // We currently only support cross compiling with clang.
    if !command
        .get_program()
        .as_encoded_bytes()
        .starts_with(b"clang")
    {
        return;
    }

    if !platform.is_host() || cross_arch.is_some() {
        let arch = cross_arch.unwrap_or_else(get_host_architecture);
        let target =
            get_target(compiler_args).unwrap_or_else(|_| arch.default_target_triple(platform));
        command.arg(format!("--target={target}"));

        // Debian sets sysroot to `/` and uses real paths for libraries in linker scripts.
        // So using real sysroot path breaks linking. Bootlin's riscv32 sysroot uses
        // sysroot-relative paths, so it requires `--sysroot`.
        if (!is_host_debian_based() || arch == Architecture::RiscV32)
            && !arch.uses_multilib_fallback()
        {
            command.arg(format!("--sysroot={}", arch.get_cross_sysroot_path()));
        }

        if let Some(gcc_dir) = arch.requires_gcc_install_dir() {
            command.arg(format!("--gcc-install-dir={}", gcc_dir.display()));
        }
    }
}

impl RustcChannel {
    fn as_arg(self) -> Option<&'static str> {
        match self {
            RustcChannel::Stable => Some("+stable"),
            RustcChannel::Beta => Some("+beta"),
            RustcChannel::Nightly => Some("+nightly"),
            RustcChannel::Default => None,
        }
    }
}

/// Compiles a `.wat` file to a relocatable Wasm object with `wat2wasm`.
fn build_wat_obj(
    src_path: &Path,
    config: &Config,
    inputs: Vec<LinkerInput>,
) -> Result<BuiltObject> {
    let output_path = add_to_path(
        &config.build_dir().join(src_path.file_name().unwrap()),
        ".o",
    );

    let mut command = Command::new("wat2wasm");
    command
        .arg(src_path)
        .arg("--relocatable")
        .arg("-o")
        .arg(&output_path);

    verify_path_unique_for_args(&output_path, &command)?;

    if command_line_unchanged(&command, &output_path)
        && is_newer(&output_path, std::iter::once(src_path))
    {
        return Ok(BuiltObject {
            path: output_path,
            inputs,
        });
    }

    let output = command
        .output()
        .with_context(|| format!("Failed to run wat2wasm for {}", src_path.display()))?;
    ensure!(
        output.status.success(),
        "wat2wasm failed for {}:\n{}",
        src_path.display(),
        String::from_utf8_lossy(&output.stderr)
    );

    write_cmd_file(&command, &output_path)?;

    Ok(BuiltObject {
        path: output_path,
        inputs,
    })
}

/// Determines which compiler to use to for the supplied file. Returns None if the file is an object
/// file and doesn't need compiling.
fn compiler_for_file(
    src_path: &Path,
    cross_arch: Option<Architecture>,
    config: &Config,
) -> Result<Option<(Command, CompilerKind)>> {
    let extension = src_path
        .extension()
        .with_context(|| format!("Missing extension for `{}`", src_path.display()))?
        .to_str()
        .context("Extension isn't valid UTF-8")?;

    let (command, compiler_kind) = match extension {
        "cc" => (
            get_c_compiler(&config.compiler, CLanguage::Cpp, cross_arch)?,
            CompilerKind::C,
        ),
        "c" | "s" | "S" => (
            get_c_compiler(&config.compiler, CLanguage::C, cross_arch)?,
            CompilerKind::C,
        ),
        "rs" => (Command::new("rustc"), CompilerKind::Rust),
        "o" | "wat" => {
            return Ok(None);
        }
        _ => bail!("Don't know how to compile {extension} files"),
    };

    Ok(Some((command, compiler_kind)))
}

/// Returns the value of the `--target` / `-target` flag, if present.
fn get_target(compiler_args: &[String]) -> Result<String> {
    let mut is_next = false;

    for arg in compiler_args {
        if is_next {
            return Ok(arg.clone());
        }

        if arg == "--target" || arg == "-target" {
            is_next = true;
            continue;
        }

        if let Some(target) = arg
            .strip_prefix("--target=")
            .or_else(|| arg.strip_prefix("-target="))
        {
            return Ok(target.to_owned());
        }
    }

    bail!("No --target flag found");
}

/// Newer versions of rustc pass -soname=... to the linker when writing shared objects. This sets
/// DT_SONAME. If DT_SONAME is set, then binaries that are linked against those shared objects will
/// use the value from DT_SONAME to populate DT_NEEDED entries in the executable. If the filename of
/// the .so file doesn't match the DT_SONAME and thus doesn't match the DT_NEEDED in the executable,
/// then the dynamic linker will fail to find the .so file at runtime. None of this is a problem if
/// the DT_SONAME matches the filename. However we put stuff like the name of the linker used into
/// the output filename. So it doesn't really work for us to make them match. Instead, we remove the
/// -soname flag from the run-with script. Without the DT_SONAME, the linker will fall back to using
/// the actual name of the .so file, which is what we want.
/// Also, remove AArch64 Cortex-A53 errata flags injected by recent rustc from the run-with script.
fn post_process_rust_run_script(output_path: &Path) -> Result {
    let run_with_filename = run_with_path(output_path);
    let contents =
        std::fs::read_to_string(&run_with_filename).context("Failed to write run-with script")?;

    let mut out = String::new();
    for line in contents.lines() {
        if !line.contains("-soname") && !line.contains("fix-cortex-a53") {
            out.push_str(line);
            out.push('\n');
        }
    }

    std::fs::write(&run_with_filename, out)
        .with_context(|| format!("Failed to write `{}`", run_with_filename.display()))?;

    Ok(())
}

fn run_with_path(output_path: &Path) -> PathBuf {
    output_path.join("run-with")
}

fn command_as_str(command: &Command) -> String {
    format!(
        "{} {} {}",
        command
            .get_envs()
            .filter_map(|(key, value)| value.map(|value| format!(
                "{}={}",
                key.to_string_lossy(),
                value.to_string_lossy()
            )))
            .join(" "),
        command.get_program().to_string_lossy(),
        command
            .get_args()
            .map(|arg| arg.to_string_lossy())
            .collect_vec()
            .join(" ")
    )
}

fn src_path(filename: &str) -> PathBuf {
    let filename = Path::new(filename);
    base_dir().join("tests").join("sources").join(filename)
}

/// Returns whether both `output_path` all `src_paths` exist and `output_path` has a modification
/// timestamp >= that of all elements of `src_paths`.
fn is_newer<A: AsRef<Path>>(output_path: &Path, mut src_paths: impl Iterator<Item = A>) -> bool {
    let Ok(out) = std::fs::metadata(output_path) else {
        return false;
    };

    let Ok(mod_out) = out.modified() else {
        return false;
    };

    src_paths.all(|src_path| {
        std::fs::metadata(src_path.as_ref())
            .and_then(|src| src.modified())
            .is_ok_and(|mod_src| mod_out >= mod_src)
    })
}

fn parse_deps_file(depfile: &Path) -> std::io::Result<Vec<PathBuf>> {
    let f = std::fs::File::open(depfile)?;
    let mut r = BufReader::new(f);

    let mut buf = String::new();
    let mut started = false;
    let mut deps = Vec::<PathBuf>::new();
    let mut seen = HashSet::<String>::new();

    loop {
        buf.clear();
        if r.read_line(&mut buf)? == 0 {
            break;
        }
        let line = buf.trim_end_matches(['\r', '\n']);

        let frag = if started {
            line
        } else if let Some(i) = line.find(':') {
            started = true;
            &line[i + 1..]
        } else {
            continue;
        };

        let (frag, cont) = if frag.ends_with('\\') {
            (frag.trim_end_matches('\\').trim_end(), true)
        } else {
            (frag, false)
        };

        for t in frag.split_whitespace() {
            if !t.is_empty() && seen.insert(t.to_string()) {
                deps.push(PathBuf::from(t));
            }
        }

        if !cont {
            break;
        }
    }

    Ok(deps)
}

impl Linker {
    /// Links the supplied object files with this configuration and returns the path to the
    /// resulting binary.
    fn link(
        &self,
        basename: &str,
        inputs: &[LinkerInput],
        config: &Config,
        cross_arch: Option<Architecture>,
    ) -> Result<LinkOutput> {
        let output_path = self.output_path(basename, config);
        let mut linker_args = config.linker_args.clone();
        if self.is_wild() {
            linker_args
                .args
                .extend(config.wild_extra_linker_args.args.iter().cloned());
        }
        let mut command = LinkCommand::new(
            self,
            inputs,
            &output_path,
            &linker_args,
            config,
            cross_arch,
            true,
        )?;
        let messages = if !config.should_error && command.can_skip() {
            command.read_messages()?
        } else {
            let messages = if config.should_error {
                command.run_expecting_error(config)?
            } else {
                command.run_with_output_reuse(config)?
            };
            command.write_messages(&messages)?;
            command.write_input_hashes()?;
            messages
        };
        Ok(LinkOutput {
            binary: output_path,
            command,
            linker_used: self.clone(),
            messages,
        })
    }

    fn output_path(&self, basename: &str, config: &Config) -> PathBuf {
        config.build_dir().join(format!("{basename}.{self}"))
    }
}

#[cfg(unix)]
fn run_output_is_input_test(
    reference_output: &LinkOutput,
    cross_arch: Option<Architecture>,
) -> Result {
    use std::os::unix::fs::MetadataExt as _;

    let dir = tempfile::tempdir_in(reference_output.binary.parent().unwrap())?;
    let object = dir.path().join("object.o");
    let expected = dir.path().join("expected.o");
    std::fs::copy(&reference_output.binary, &object)?;
    let original = std::fs::read(&object)?;
    let inode = || std::fs::metadata(&object).map(|meta| meta.ino());
    let relink = |output: &Path, extra_args: &[&str]| {
        let mut command = Command::new(wild_path());
        if let Some(arch) = cross_arch {
            command.arg("-m").arg(arch.elf_emulation_name());
        }
        command
            .args(["-r", "--threads=3"])
            .args(extra_args)
            .arg(&object)
            .arg("-o")
            .arg(output)
            .output()
    };

    let out = relink(&expected, &[])?;
    ensure!(out.status.success(), "Relink failed: {out:?}");

    let before = inode()?;
    let out = relink(&object, &["--update-in-place"])?;
    ensure!(
        out.status.code() == Some(1) && std::fs::read(&object)? == original && inode()? == before,
        "--update-in-place with the output as the input wasn't cleanly rejected: {out:?}"
    );

    let out = relink(&object, &[])?;
    ensure!(
        out.status.success() && inode()? != before,
        "Relinking with the output as the input failed or updated it in place: {out:?}"
    );
    ensure!(
        std::fs::read(&object)? == std::fs::read(&expected)?,
        "Relinking with the output as the input produced different output"
    );

    Ok(())
}

fn make_archive(
    archive_path: &Path,
    objects: &[BuiltObject],
    thin: bool,
    config: &Config,
) -> Result {
    // At least on NixOS, trying to use plain "ar" to create an archive containing GCC objects
    // fails, presumably because it's trying to index the symbols.
    let ar_cmd = if config.platform == PlatformKind::Wasm || config.requires_llvm_lto == Some(true)
    {
        // The host ar may accept these objects without indexing their symbols.
        find_bin(&["llvm-ar"]).context(
            "Wasm and LLVM bitcode archive tests require llvm-ar. Add LLVM's bin directory to PATH",
        )?
    } else if config.requires_linker_plugin
        && matches!(
            config.linker_driver,
            LinkerDriver::Compiler(Compiler::Gcc(_))
        )
    {
        PathBuf::from("gcc-ar")
    } else {
        PathBuf::from("ar")
    };

    let mut cmd = Command::new(ar_cmd);

    if config.platform == PlatformKind::Elf
        && config.requires_linker_plugin
        && let LinkerDriver::Compiler(compiler @ Compiler::Clang(_)) = config.linker_driver
    {
        // GNU ar may not discover LLVMgold automatically, leaving bitcode archives without an
        // index.
        let output = Command::new(compiler.name())
            .arg("-print-file-name=LLVMgold.so")
            .output()
            .context("Failed to locate Clang's LTO plugin")?;

        ensure!(
            output.status.success(),
            "Failed to locate Clang's LTO plugin: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let plugin_path = String::from_utf8(output.stdout).context("Non-UTF-8 LTO plugin path")?;
        let mut plugin_path = PathBuf::from(plugin_path.trim());

        if plugin_path == Path::new("LLVMgold.so") {
            // Older Clang versions omit their own library directory from -print-file-name's
            // search, even though their linker invocation loads the plugin from there.
            let compiler_path = find_bin(&[compiler.name()])?
                .canonicalize()
                .context("Failed to resolve Clang executable")?;
            let candidate = compiler_path.parent().unwrap().join("../lib/LLVMgold.so");

            if candidate.is_file() {
                plugin_path = candidate;
            }
        }

        cmd.arg("--plugin").arg(plugin_path);
    }

    cmd.arg("cr");

    if thin {
        cmd.arg("--thin");

        // For thin archives, we want to test that we properly handle relative paths, so we pass
        // paths that are relative to the directory in which we're creating the archive.
        let archive_dir = archive_path.parent().unwrap();
        cmd.current_dir(archive_dir);
        cmd.arg(archive_path.strip_prefix(archive_dir).unwrap());

        for o in objects {
            cmd.arg(o.path.strip_prefix(archive_dir).unwrap_or(&o.path));
        }
    } else {
        cmd.arg(archive_path).args(objects.iter().map(|o| &o.path));
    }

    if command_line_unchanged(&cmd, archive_path)
        && is_newer(archive_path, objects.iter().map(|o| &o.path))
    {
        return Ok(());
    }

    let _ = std::fs::remove_file(archive_path);
    let output = cmd
        .output()
        .with_context(|| format!("Failed to run archive command: {}", command_as_str(&cmd)))?;

    if !output.status.success() {
        bail!(
            "Failed to create archive: {}\nOutput:\n{}{}",
            command_as_str(&cmd),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    write_cmd_file(&cmd, archive_path)?;
    Ok(())
}

fn make_bsd_archive(archive_path: &Path, objects: &[BuiltObject]) -> Result {
    let _ = std::fs::remove_file(archive_path);

    let mut out_bytes = Vec::new();
    let mut builder = ar::Builder::new(&mut out_bytes);

    for obj in objects {
        let obj_bytes = std::fs::read(&obj.path)?;
        let obj_name = obj
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .context("Invalid object file name")?;

        let header = ar::Header::new(obj_name.as_bytes().to_vec(), obj_bytes.len() as u64);

        builder.append(&header, obj_bytes.as_slice())?;
    }

    std::fs::write(archive_path, out_bytes)?;

    Ok(())
}

impl LinkCommand {
    fn new(
        linker: &Linker,
        inputs: &[LinkerInput],
        output_path: &Path,
        linker_args: &ArgumentSet,
        config: &Config,
        cross_arch: Option<Architecture>,
        include_post_args: bool,
    ) -> Result<LinkCommand> {
        let replay_linker = linker;
        // Compiler drivers translate their options into portable linker arguments. Always use
        // Wild to capture those arguments, including when testing replay with a reference linker.
        let linker = if config.driver_mode == Some(DriverMode::SaveDirResponse) {
            ensure!(
                linker.is_wild() || matches!(config.linker_driver, LinkerDriver::Compiler(_)),
                "save-dir-response with a reference linker requires a compiler driver"
            );
            &Linker::Wild
        } else {
            linker
        };
        let mut command;
        let mut invocation_mode = LinkerInvocationMode::Direct;
        let mut opt_save_dir = None;
        if let Some((script, extra_inputs)) = get_script(inputs) {
            // Workaround for #104 (Text file busy) issue.
            command = Command::new("bash");
            command.env("OUT", output_path);
            command.arg(script);
            command.arg(linker.path(cross_arch));
            add_inputs_to_command(config, extra_inputs, &mut command);
            invocation_mode = LinkerInvocationMode::Script;
        } else {
            let linker_path = linker.path(cross_arch);

            let arch = cross_arch.unwrap_or_else(get_host_architecture);

            match config.linker_driver {
                LinkerDriver::Compiler(linker_driver) => {
                    invocation_mode = LinkerInvocationMode::Cc;

                    if cross_arch.is_some() {
                        command = get_c_compiler(
                            linker_driver.name(),
                            linker_driver.c_language(),
                            cross_arch,
                        )?;
                    } else {
                        command = Command::new(linker_driver.name());
                    }

                    if linker.is_wild() {
                        let save_dir = output_path.with_extension("save");
                        command.env("WILD_SAVE_DIR", &save_dir);
                        opt_save_dir = Some(save_dir);
                    }

                    match linker_driver {
                        Compiler::Clang(_) => {
                            command.arg(format!(
                                "--ld-path={}",
                                linker_path
                                    .to_str()
                                    .expect("Linker path must be valid UTF-8")
                            ));

                            add_cross_args(&mut command, &[], cross_arch, config.platform);
                        }
                        Compiler::Gcc(_) => {
                            match linker {
                                Linker::Wild => {
                                    // GCC unfortunately doesn't provide any way to use a custom
                                    // linker. Their flag for switching linkers only accepts a
                                    // hard-coded list of alternatives and the developers don't seem
                                    // to want any equivalent to clang's --ld-path. The closest we
                                    // can get is to put a file called "ld" in a directory, then
                                    // pass "-B" and that directory.
                                    let bin_dir = wild_path().parent().unwrap();
                                    command.arg("-B").arg(bin_dir);
                                }
                                Linker::ThirdParty(third_party_linker) => {
                                    command
                                        .arg(format!("-fuse-ld={}", third_party_linker.gcc_name));
                                }
                            }
                        }
                    }

                    if config.platform == PlatformKind::Elf && arch == Architecture::AArch64 {
                        // Provide a workaround for ld.lld: error: unknown argument
                        // '--fix-cortex-a53-835769' Bug link: https://gcc.gnu.org/bugzilla/show_bug.cgi?id=105941
                        command.arg("-mno-fix-cortex-a53-835769");
                        // Disable the compiler driver's default erratum fix so only tests
                        // that explicitly request it pass --fix-cortex-a53-843419.
                        if matches!(linker_driver, Compiler::Gcc(_)) {
                            command.arg("-mno-fix-cortex-a53-843419");
                        }
                    }
                }
                LinkerDriver::Direct(direct_config) => {
                    command = Command::new(linker_path);

                    if let Linker::ThirdParty(third_party_linker) = linker {
                        command.args(&third_party_linker.direct_args);
                    }

                    // Only some linkers support -flavor
                    if linker.is_wild() || linker.is_lld() {
                        command.arg("-flavor").arg(config.platform.flavor());
                    }

                    match config.platform {
                        PlatformKind::Elf => {
                            if let Some(arch) = cross_arch {
                                command.arg("-m").arg(arch.elf_emulation_name());
                            }

                            match direct_config.mode.unwrap_or_default() {
                                Mode::Dynamic => {
                                    command
                                        .arg("-dynamic-linker")
                                        .arg(dynamic_linker_path(cross_arch));
                                }
                                Mode::Static => {
                                    command.arg("-static");
                                }
                                Mode::Unspecified => {}
                            }
                        }
                        PlatformKind::MachO => {
                            let (_, sdk) =
                                macos_toolchain().context("Unable to locate macOS toolchain")?;
                            command.arg("-syslibroot").arg(sdk).arg("-lSystem");
                            if linker.is_lld() {
                                let arch = cross_arch.unwrap_or(arch);
                                command.arg("-arch").arg(arch.darwin_arch_name());
                                command.arg("-platform_version");
                                command.arg("macos");
                                command.arg("11.0");
                                command.arg("11.0");
                            }
                        }
                        PlatformKind::MinGW => {
                            command.arg("-m").arg(arch.mingw_emulation_name());
                            // TODO: Requires COMDAT support
                            // command.arg("--gc-sections");
                        }
                        PlatformKind::Wasm => {
                            let primary_wat = config
                                .test_src_dir
                                .join(format!("{}.wat", config.test_name));
                            if primary_wat.exists() {
                                command.arg("--no-entry");
                                // wat2wasm relocatable objects can disagree on target features.
                                command.arg("--no-check-features");
                                if !linker.is_wild() {
                                    // TODO(wasm)
                                    command.arg("--export-all");
                                }
                            }
                        }
                    }
                }
            }

            if config.platform == PlatformKind::Elf && !linker_args.is_relocatable() {
                command.arg(invocation_mode.format_arg("--gc-sections"));
            }

            for arg in &linker_args.args {
                let arg = expand_test_arg_placeholders(arg, config);
                if arg.contains("$DYNAMIC_LINKER") {
                    command.arg(arg.replace("$DYNAMIC_LINKER", dynamic_linker_path(cross_arch)));
                } else {
                    command.arg(arg);
                }
            }

            if let Some(malfunction) = config.active_malfunction.as_ref() {
                command.env(libwild::malfunction::ENV_NAME, malfunction);
            }

            if !linker_args.args.iter().any(|arg| arg == "-o") {
                command.arg("-o").arg(output_path);
            }

            add_inputs_to_command(config, inputs, &mut command);
            if include_post_args {
                command.args(&config.post_linker_args.args);
            }

            if config.platform == PlatformKind::Elf {
                ensure!(
                    matches!(
                        config.linker_driver,
                        LinkerDriver::Direct(DirectConfig {
                            mode: Some(Mode::Static),
                        })
                    ) || linker_args
                        .args
                        .iter()
                        .chain(&config.post_linker_args.args)
                        .any(|arg| is_output_mode_flag(arg)),
                    "{} (configuration {}): specify an explicit output mode in LinkArgs (e.g. -pie, -no-pie, -static, -static-pie, -shared, or -r)",
                    config.test_name,
                    config.config_name,
                );
            }
        }

        if linker.is_wild() {
            // For Script mode, the linker binary is the first script argument and extra flags must
            // not precede `-flavor` inside the script args. Use env vars instead of CLI
            // flags in that case.
            let pass_wild_flags_via_cli = matches!(config.linker_driver, LinkerDriver::Direct(_))
                && invocation_mode != LinkerInvocationMode::Script;
            if pass_wild_flags_via_cli {
                command.arg("--validate-output");
                // TODO: Add a flag or do something so that unsupported flags get ignored. i.e. the
                // equivalent of the line below, but for directly calling libwild. Perhaps rather
                // than printing warnings, libwild should return them, then we as the caller can
                // just choose to not print them.
            } else {
                command.env(libwild::args::WILD_UNSUPPORTED_ENV, "ignore");
                command.env(libwild::args::VALIDATE_ENV, "1");
            }

            if config.should_diff || config.assertions.requires_metrics() {
                if pass_wild_flags_via_cli {
                    command.arg("--write-layout");
                    command.arg("--write-trace");
                } else {
                    command.env(libwild::args::WRITE_LAYOUT_ENV, "1");
                    command.env(libwild::args::WRITE_TRACE_ENV, "1");
                }
            }
        }

        if let Some(directory) = &config.linker_working_directory {
            command.current_dir(expand_test_arg_placeholders(directory, config));
        }

        command.envs(&config.linker_env);

        // Some tests assert error messages in English and we don't support locales anyway.
        command.env("LANGUAGE", "C");

        let mut link_command = LinkCommand {
            command,
            inputs: inputs.to_vec(),
            input_commands: inputs
                .iter()
                .filter_map(|input| input.command.clone())
                .collect(),
            linker: replay_linker.clone(),
            config: config.clone(),
            invocation_mode,
            opt_save_dir,
            output_path: output_path.to_owned(),
        };

        if config.platform == PlatformKind::Elf
            && (config.incremental_batches.is_empty() || !linker.is_wild())
            && !link_command.command.get_args().any(|arg| {
                arg.to_string_lossy().split(',').any(|arg| {
                    arg == "--dependency-file"
                        || arg.starts_with("--dependency-file=")
                        || arg == "--wild-incremental-batch"
                        || arg.starts_with("--wild-incremental-batch=")
                })
            })
        {
            link_command
                .command
                .arg(invocation_mode.format_arg(&format!(
                    "--dependency-file={}",
                    link_command.depfile_path().display()
                )));
        }

        Ok(link_command)
    }

    fn runs_in_process(&self, config: &Config) -> bool {
        self.linker.is_wild()
            && self.invocation_mode == LinkerInvocationMode::Direct
            && config.driver_mode.is_none()
            && config.can_use_wild_in_process()
    }

    fn uses_in_memory_file_system(&self, config: &Config) -> bool {
        self.runs_in_process(config)
            && config.in_memory_file_system
            && std::env::var("WILD_TEST_IN_MEMORY_FS").as_deref() != Ok("0")
    }

    fn parse_args(
        &self,
        file_system: &impl libwild::FileSystem,
    ) -> Result<(libwild::Args, Arc<Mutex<String>>)> {
        let args = self
            .command
            .get_args()
            .map(|a| a.to_str())
            .collect::<Option<Vec<&str>>>()
            .context("Linker args must be valid utf-8")?;
        let get_args = || std::iter::once("wild").chain(args.iter().copied());
        let mut parsed_args = libwild::Args::new(get_args)?;
        parsed_args.set_version("integration-test");
        let warnings = Arc::new(Mutex::new(String::new()));
        parsed_args.on_warning({
            let warnings = warnings.clone();
            Box::new(move |warning| warnings.lock().unwrap().push_str(&format!("{warning}\n")))
        });
        parsed_args.parse(get_args, file_system)?;

        // This call is expected to error for all but the first call.
        let _ = libwild::setup_tracing(&parsed_args);
        Ok((parsed_args, warnings))
    }

    fn run_internal(
        &self,
        config: &Config,
        file_system: impl libwild::FileSystem,
    ) -> Result<LinkerMessages> {
        let (parsed_args, warnings) = self.parse_args(&file_system)?;
        libwild::run_with_file_system(parsed_args, file_system)
            .with_context(|| format!("libwild reported error. Rerun command(s):\n{self}"))?;

        let warnings = warnings.lock().unwrap();
        self.check_messages(&config.expect_stderr, "stderr", &warnings, "", &warnings)?;
        Ok(LinkerMessages {
            stdout: String::new(),
            stderr: warnings.clone(),
        })
    }

    fn run_expecting_error(&mut self, config: &Config) -> Result<LinkerMessages> {
        match std::fs::remove_file(&self.output_path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }

        self.run(config)?;
        match std::fs::symlink_metadata(&self.output_path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
            Ok(_) => bail!("Failed link left a new output file behind. {self}"),
        }

        let previous_output = b"previous linker output\n";
        std::fs::write(&self.output_path, previous_output)?;
        let messages = self.run(config)?;
        match std::fs::symlink_metadata(&self.output_path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
            Ok(metadata) => {
                ensure!(
                    metadata.is_file() && std::fs::read(&self.output_path)? == previous_output,
                    "Failed link modified the pre-existing output without removing it. {self}",
                );
                std::fs::remove_file(&self.output_path)?;
            }
        }
        Ok(messages)
    }

    // Retaining identical files avoids repeated macOS virus scans for links using the OS
    // filesystem.
    fn run_with_output_reuse(&mut self, config: &Config) -> Result<LinkerMessages> {
        let preserve_output = cfg!(target_os = "macos")
            && self.linker.is_wild()
            && config.platform == PlatformKind::MachO
            && !config.test_relink_after_run
            && !self.uses_in_memory_file_system(config)
            && std::fs::symlink_metadata(&self.output_path)
                .is_ok_and(|metadata| metadata.file_type().is_file());
        if !preserve_output {
            return self.run(config);
        }

        let saved_dir = tempfile::tempdir_in(self.output_path.parent().unwrap())?;
        let saved_path = saved_dir.path().join("previous-output");
        std::fs::rename(&self.output_path, &saved_path)?;
        let messages = self.run(config)?;
        let old_content = std::fs::read(&saved_path)?;
        if std::fs::read(&self.output_path).is_ok_and(|new_content| new_content == old_content)
            && std::fs::metadata(&self.output_path)?.permissions()
                == std::fs::metadata(&saved_path)?.permissions()
        {
            std::fs::rename(&saved_path, &self.output_path)?;
        }
        Ok(messages)
    }

    fn run(&mut self, config: &Config) -> Result<LinkerMessages> {
        if let Some(mode) = config.driver_mode {
            match mode {
                DriverMode::SaveDirResponse => return self.run_save_dir_response(config),
            }
        }

        if self.runs_in_process(config) {
            return if self.uses_in_memory_file_system(config) {
                let file_system = test_file_system::TestFileSystem::default();
                let messages = self.run_internal(config, file_system.clone()).context(
                    "Rerun with WILD_TEST_IN_MEMORY_FS=0 to retain files from a failed link",
                )?;
                file_system.persist()?;
                Ok(messages)
            } else {
                self.run_internal(config, libwild::OsFileSystem)
            };
        }

        let output = self
            .command
            .output()
            .with_context(|| format!("Failed to run command: {:?}", self.command))?;

        let stdout =
            std::str::from_utf8(&output.stdout).context("stdout contained invalid UTF-8")?;
        let stderr =
            std::str::from_utf8(&output.stderr).context("stderr contained invalid UTF-8")?;

        self.check_messages(&config.expect_stderr, "stderr", stderr, stdout, stderr)?;
        self.check_messages(&config.expect_stdout, "stdout", stdout, stdout, stderr)?;

        if config.should_error && output.status.success() {
            bail!("Linker returned exit status of 0, when an error was expected. Command:\n{self}",);
        } else if !config.should_error && !output.status.success() {
            bail!("Linker failed:\n{stdout}{stderr}\nRelink with:\n{self}");
        }

        if let Some(save_dir) = self.opt_save_dir.as_ref() {
            let run_with = run_with_path(save_dir);
            if !run_with.exists() {
                // Note, we print self.command here not self. Printing self will print the command
                // to run using the run-with script, which doesn't exist.
                bail!(
                    "run-with script didn't get written. Command:\n{:?}\nOutput:\n\
                    {stdout}{stderr}",
                    self.command
                );
            }
        }

        Ok(LinkerMessages {
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        })
    }

    fn run_save_dir_response(&mut self, config: &Config) -> Result<LinkerMessages> {
        let save_dir = self.output_path.with_extension("save");
        self.command.env("WILD_SAVE_DIR", &save_dir);
        self.opt_save_dir = Some(save_dir.clone());

        let rsp_path = self.output_path.with_extension("rsp");

        // Collect args but skip -flavor (it should be the first arg, not in response file)
        let mut skip_next = false;
        let rsp_contents = self
            .command
            .get_args()
            .filter_map(|arg| {
                if skip_next {
                    skip_next = false;
                    return None;
                }
                let arg_str = arg.to_string_lossy();
                if arg_str == "-flavor" {
                    skip_next = true;
                    return None;
                }
                Some(arg_str.into_owned())
            })
            .collect::<Vec<_>>()
            .join("\n");

        std::fs::write(&rsp_path, format!("{rsp_contents}\n"))
            .with_context(|| format!("Failed to write response file `{}`", rsp_path.display()))?;

        let mut create_save_dir_cmd = Command::new(self.command.get_program());

        // Add -flavor as the first argument if present
        let has_flavor = self
            .command
            .get_args()
            .any(|arg| arg.to_string_lossy() == "-flavor");
        if has_flavor {
            create_save_dir_cmd.arg("-flavor");
            // Find the flavor value
            let mut args = self.command.get_args();
            while let Some(arg) = args.next() {
                if arg.to_string_lossy() == "-flavor" {
                    if let Some(flavor_value) = args.next() {
                        create_save_dir_cmd.arg(flavor_value);
                    }
                    break;
                }
            }
        }

        create_save_dir_cmd.arg(format!("@{}", rsp_path.display()));

        for (key, value) in self.command.get_envs() {
            if let Some(value) = value {
                create_save_dir_cmd.env(key, value);
            } else {
                create_save_dir_cmd.env_remove(key);
            }
        }

        if let Some(dir) = self.command.get_current_dir() {
            create_save_dir_cmd.current_dir(dir);
        }

        create_save_dir_cmd.env("WILD_SAVE_DIR", &save_dir);
        create_save_dir_cmd.env("WILD_SAVE_SKIP_LINKING", "1");

        let output = create_save_dir_cmd.output().with_context(|| {
            format!(
                "Failed to run {}",
                create_save_dir_cmd.get_program().to_string_lossy()
            )
        })?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if !output.status.success() {
            bail!(
                "Failed to run: {}\nOutput:\n{stdout}{stderr}",
                command_as_str(&create_save_dir_cmd)
            );
        }

        let run_with = run_with_path(&save_dir);
        if !run_with.exists() {
            bail!(
                "run-with script wasn't generated at `{}`. Command:\n{}\nOutput:\n{stdout}{stderr}",
                run_with.display(),
                command_as_str(&create_save_dir_cmd),
            );
        }

        // Verify encapsulation of any linker script inputs in save_dir.
        for input in &self.inputs {
            if input.path.extension().is_some_and(|e| e == "ld") {
                let abs_input = std::path::absolute(&input.path)?;
                let rel = abs_input.strip_prefix("/").unwrap_or(&abs_input);
                let saved_script = save_dir.join(rel);
                if saved_script.exists() {
                    let saved_content = std::fs::read_to_string(&saved_script)?;
                    let build_dir_str = config.build_dir().display().to_string();
                    if saved_content.contains(&build_dir_str) {
                        bail!(
                            "Saved linker script `{}` still contains original build directory path `{build_dir_str}`:\n{saved_content}",
                            saved_script.display()
                        );
                    }
                }
            }
        }

        // Temporarily hide original archives and frameworks in config.build_dir() so replay
        // is fully self-contained within save-dir and doesn't rely on the original paths.
        let mut hidden_inputs = Vec::new();
        find_replay_inputs(&config.build_dir(), &save_dir, &mut hidden_inputs);
        struct RestoreOnDrop(Vec<(PathBuf, PathBuf)>);
        impl Drop for RestoreOnDrop {
            fn drop(&mut self) {
                for (orig, hidden) in &self.0 {
                    let _ = std::fs::rename(hidden, orig);
                }
            }
        }

        let mut _restore_guard = RestoreOnDrop(Vec::new());

        for input in hidden_inputs {
            let hidden = input.with_extension("hidden");
            std::fs::rename(&input, &hidden)
                .with_context(|| format!("Failed to hide input `{}`", input.display()))?;
            _restore_guard.0.push((input, hidden));
        }

        let mut run_save_dir_cmd = Command::new("bash");
        run_save_dir_cmd.arg(&run_with);
        let cross_arch = (config.arch != get_host_architecture()).then_some(config.arch);
        run_save_dir_cmd.arg(self.linker.path(cross_arch));
        if let Linker::ThirdParty(linker) = &self.linker {
            run_save_dir_cmd.args(&linker.direct_args);
        }

        run_save_dir_cmd.env("OUT", &self.output_path);
        if self.linker.is_wild() {
            run_save_dir_cmd.env(libwild::args::VALIDATE_ENV, "1");
            run_save_dir_cmd.env(libwild::args::WILD_UNSUPPORTED_ENV, "ignore");
            if config.should_diff || config.assertions.requires_metrics() {
                run_save_dir_cmd.env(libwild::args::WRITE_LAYOUT_ENV, "1");
                run_save_dir_cmd.env(libwild::args::WRITE_TRACE_ENV, "1");
            }
        }

        // The fact that our save-dirs use D is an implementation detail, but it's convenient to
        // stress-test our handling of that variable by setting it to an invalid value here.
        run_save_dir_cmd.env("D", "/definitely/wrong/save-dir");

        let output = run_save_dir_cmd
            .output()
            .with_context(|| format!("Failed to run save-dir script `{}`", run_with.display()))?;

        let stdout = std::str::from_utf8(&output.stdout).context("script stdout is not UTF-8")?;
        let stderr = std::str::from_utf8(&output.stderr).context("script stderr is not UTF-8")?;

        self.check_messages(&config.expect_stderr, "stderr", stderr, stdout, stderr)?;
        self.check_messages(&config.expect_stdout, "stdout", stdout, stdout, stderr)?;

        if !output.status.success() {
            bail!(
                "save-dir run-with script failed:\n{stdout}{stderr}\nRelink with:\n{}",
                run_with.display()
            );
        }

        Ok(LinkerMessages {
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        })
    }
}

fn find_replay_inputs(dir: &Path, save_dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.starts_with(save_dir) {
            continue;
        }
        if path.extension().is_some_and(|e| e == "framework") && !save_dir.starts_with(&path) {
            // Intermediate outputs may themselves live inside a framework bundle. Don't hide
            // an ancestor of the save directory currently being replayed.
            out.push(path);
        } else if path.is_dir() && !path.is_symlink() {
            // Visit the target through its original path so aliases don't hide the same input
            // twice.
            find_replay_inputs(&path, save_dir, out);
        } else if path.extension().is_some_and(|e| e == "a") {
            out.push(path);
        }
    }
}

impl LinkCommand {
    fn check_messages(
        &self,
        expectations: &[ErrorMatcher],
        output_name: &'static str,
        output: &str,
        stdout: &str,
        stderr: &str,
    ) -> Result {
        for expected_error in expectations {
            if expected_error.wild_only && !self.linker.is_wild() {
                continue;
            }

            if !expected_error.matches(output) {
                bail!(
                    "Linker expected to report `{expected_error}` on {output_name}, but didn't. \
                    Command:\n{self}\n\
                    -- stdout --\n{stdout}\n\
                    -- stderr --\n{stderr}\n\
                    -- end --"
                );
            }
        }

        Ok(())
    }

    /// Returns whether we can skip invoking the linker.
    fn can_skip(&self) -> bool {
        if !self.config.incremental_batches.is_empty() {
            return false;
        }

        if self.linker.is_wild() || self.config.driver_mode == Some(DriverMode::SaveDirResponse) {
            return false;
        }

        if !self.output_path.is_file() {
            return false;
        }

        if !self.stdout_path().is_file() || !self.stderr_path().is_file() {
            return false;
        }

        let Ok(previous_hashes) = std::fs::read_to_string(self.hashes_path()) else {
            return false;
        };

        self.input_hashes() == previous_hashes
    }

    /// Returns a report containing the hashes of all the inputs. Also includes the linker
    /// command-line, not hashed, because that's more useful.
    fn input_hashes(&self) -> String {
        // Bump this to force everything to rerun.
        const CACHE_VERSION: u32 = 1;

        let mut hashes = format!("Cache version: {CACHE_VERSION}\n{self}");

        if let Some(directory) = self.command.get_current_dir() {
            write!(hashes, "\nWorking directory: {}", directory.display()).unwrap();
        }

        hashes.push_str("\n\n");

        let mut hash_file = |path: &Path| {
            hashes.push_str(&path.to_string_lossy());
            hashes.push_str(": ");
            match std::fs::read(path) {
                Ok(contents) => {
                    let mut hasher = foldhash::fast::FixedState::default().build_hasher();
                    hasher.write(&contents);
                    write!(&mut hashes, "{:x}", hasher.finish()).unwrap();
                }
                Err(error) => hashes.push_str(&error.to_string()),
            }
            hashes.push('\n');
        };

        for dep in &self.config.tracked_files {
            hash_file(dep);
        }

        if let Ok(deps) = parse_deps_file(&self.depfile_path()) {
            for dep in deps {
                if let Some(directory) = self.command.get_current_dir() {
                    hash_file(&directory.join(dep));
                } else {
                    hash_file(&dep);
                }
            }
        } else {
            for input in &self.inputs {
                hash_file(&input.path);
            }
        }

        hashes
    }

    fn write_input_hashes(&self) -> Result {
        // We always run wild, so we don't need a hash file.
        if self.linker.is_wild() {
            return Ok(());
        }

        let path = self.hashes_path();
        std::fs::write(&path, self.input_hashes())
            .with_context(|| format!("Failed to write `{}`", path.display()))?;
        Ok(())
    }

    fn read_messages(&self) -> Result<LinkerMessages> {
        Ok(LinkerMessages {
            stdout: std::fs::read_to_string(self.stdout_path())?,
            stderr: std::fs::read_to_string(self.stderr_path())?,
        })
    }

    fn write_messages(&self, messages: &LinkerMessages) -> Result {
        std::fs::write(self.stdout_path(), &messages.stdout)?;
        std::fs::write(self.stderr_path(), &messages.stderr)?;
        Ok(())
    }

    fn depfile_path(&self) -> PathBuf {
        add_to_path(&self.output_path, ".deps")
    }

    fn hashes_path(&self) -> PathBuf {
        add_to_path(&self.output_path, ".hashes")
    }

    fn stdout_path(&self) -> PathBuf {
        add_to_path(&self.output_path, ".stdout")
    }

    fn stderr_path(&self) -> PathBuf {
        add_to_path(&self.output_path, ".stderr")
    }
}

/// Returns `path` + `extra`.
fn add_to_path(path: &Path, extra: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(extra);
    PathBuf::from(path)
}

fn add_inputs_to_command(config: &Config, inputs: &[LinkerInput], command: &mut Command) {
    if !config.auto_add_objects {
        return;
    }

    for input in inputs {
        if !input.auto_add {
            continue;
        }
        command.args(input.prefix_arg);
        if let Some(template) = input.template.as_ref() {
            let path_str = input.path.to_str().expect("Non-UTF-8 paths not supported");
            let out_dir = config
                .build_dir()
                .to_str()
                .expect("Non-UTF-8 paths not supported")
                .to_owned();

            let wasi_sysroot = wasi_sysroot_path_str();
            for a in template {
                let arg = a
                    .replace(TEMPLATE_OUT_DIR_PLACEHOLDER, &out_dir)
                    .replace(TEMPLATE_PLACEHOLDER, path_str)
                    .replace(TEMPLATE_WASI_SYSROOT_PLACEHOLDER, &wasi_sysroot);
                command.arg(arg);
            }
        } else {
            command.arg(&input.path);
        }
    }
}

fn get_script(inputs: &[LinkerInput]) -> Option<(PathBuf, &[LinkerInput])> {
    let path = &inputs[0].path;
    if path.is_dir() {
        return Some((run_with_path(path), &inputs[1..]));
    }
    None
}

impl Assertions {
    fn verify_dwarf_values(&self, obj: &object::File, path: &Path, linker_name: &str) -> Result {
        if self.expected_dwarf_values.is_empty() {
            return Ok(());
        }

        let values = lookup_dwarf_values(obj, &self.expected_dwarf_values).with_context(|| {
            format!(
                "Error reading DWARF values in {linker_name} output ({})",
                path.display()
            )
        })?;

        for exp in &self.expected_dwarf_values {
            let values = values[exp.name.as_str()].as_ref().with_context(|| {
                format!(
                    "Failed to find a DWARF DIE named `{}` in {linker_name} output ({})",
                    exp.name,
                    path.display()
                )
            })?;
            let expected_address = if let Some(name) = &exp.assertions.address_symbol {
                Some(
                    obj.symbols()
                        .find(|symbol| symbol.name().ok() == Some(name.as_str()))
                        .with_context(|| format!("Missing DWARF comparison symbol `{name}`"))?
                        .address(),
                )
            } else {
                exp.assertions.address
            };
            if let Some(expected_address) = expected_address {
                let actual = values.address.with_context(|| {
                    format!(
                        "DWARF DIE `{}` has no address in {linker_name} output ({})",
                        exp.name,
                        path.display()
                    )
                })?;
                ensure!(
                    actual == expected_address,
                    "Expected DWARF address 0x{expected_address:x} for `{}` in {linker_name} \
                     output ({}), found 0x{actual:x}",
                    exp.name,
                    path.display()
                );
            }
            if let Some(expected_global) = exp.assertions.frame_base_global {
                let actual = values.frame_base_global.with_context(|| {
                    format!(
                        "DWARF subprogram `{}` has no frame-base global in {linker_name} output \
                         ({})",
                        exp.name,
                        path.display()
                    )
                })?;
                ensure!(
                    actual == expected_global,
                    "Expected DWARF frame-base global {expected_global} for `{}` in {linker_name} \
                     output ({}), found {actual}",
                    exp.name,
                    path.display()
                );
            }
        }
        Ok(())
    }

    fn check(&self, link_output: &LinkOutput) -> Result {
        // If the output file doesn't exist and we have no assertions, then skip parsing the output
        // file. This allows tests like the one that writes to /dev/null to succeed, while still
        // checking that the output file is valid in cases where we don't have any assertions.
        if !link_output.binary.exists() && *self == Self::default() {
            return Ok(());
        }

        self.check_path(&link_output.binary, &link_output.linker_used)?;
        self.check_output_files(link_output)?;
        Ok(())
    }

    fn check_output_files(&self, link_output: &LinkOutput) -> Result {
        let output_dir = link_output.binary.parent().unwrap();

        for matcher in &self.output_file_matches {
            let path = output_dir.join(&matcher.filename);
            let content = std::fs::read_to_string(&path)
                .with_context(|| format!("Failed to read output file `{}`", path.display()))?;

            if !matcher.pattern.is_match(&content) {
                bail!(
                    "Output file `{}` does not match pattern `{}`\nFile contents:\n{}",
                    path.display(),
                    matcher.pattern,
                    content,
                );
            }
        }
        Ok(())
    }

    fn check_path(&self, path: &PathBuf, linker_used: &Linker) -> Result {
        let bytes =
            std::fs::read(path).with_context(|| format!("Failed to read {}", path.display()))?;

        if let Some(max_size) = self.max_file_size {
            ensure!(
                bytes.len() <= max_size,
                "Output file `{}` is {} bytes, exceeding MaxFileSize of {max_size} bytes",
                path.display(),
                bytes.len(),
            );
        }

        // For Wasm modules.
        if bytes.starts_with(b"\0asm") {
            return self.check_wasm_path(path, linker_used);
        }

        let obj = object::File::parse(bytes.as_slice())?;

        // For Mach-O.
        if matches!(obj, object::File::MachO64(_)) {
            return self.check_macho_path(&obj, &bytes, linker_used);
        }

        self.verify_dwarf_values(&obj, path, linker_used.name())?;
        self.verify_file_kind(&obj)?;
        verify_symbol_assertions(&obj, &self.expected_symtab_entries, obj.symbols(), "symtab")?;
        verify_symbol_assertions(
            &obj,
            &self.expected_dynsym_entries,
            obj.dynamic_symbols(),
            "dynsym",
        )?;
        self.verify_elf_entry(&obj)?;
        Self::verify_symbols_absent(&self.no_sym, obj.symbols(), "symtab")?;
        self.verify_expected_sections(&obj)?;
        self.verify_expected_relocs(&obj)?;
        self.verify_absent_sections(&obj)?;
        self.verify_section_bytes(&obj)?;
        self.verify_min_alloc_address(&obj)?;
        Self::verify_eh_frame_terminator(&obj, linker_used)?;
        self.verify_relr_count(&obj)?;
        self.verify_gdb_index_cu_count(&obj)?;
        self.verify_gdb_index_symbols(&obj)?;
        self.verify_gdb_index_distinct_addr_cus(&obj)?;
        self.verify_strings(&bytes)?;
        verify_elf_section_header_zero(&obj)?;
        verify_no_overlapping_sections(&obj)?;
        if !self.skip_overlap_segments_check {
            verify_no_overlapping_segments(&obj)?;
        }

        match obj {
            object::File::Elf64(elf_obj) => self.verify_elf(&elf_obj, linker_used)?,
            object::File::Elf32(elf_obj) => self.verify_elf(&elf_obj, linker_used)?,
            object::File::Pe64(_pe_obj) => {}
            _ => bail!("Unsupported object file format"),
        }

        if linker_used.is_wild() {
            self.verify_max_thunks(path)?;
        }
        Ok(())
    }

    fn check_macho_path(&self, obj: &object::File, bytes: &[u8], linker_used: &Linker) -> Result {
        // Allowlist of assertion fields implemented for Mach-O.
        let supported = Assertions {
            max_file_size: self.max_file_size,
            expected_symtab_entries: self.expected_symtab_entries.clone(),
            expected_dynsym_entries: self.expected_dynsym_entries.clone(),
            expected_entry: self.expected_entry.clone(),
            expected_load_command_sizes: self.expected_load_command_sizes.clone(),
            expected_function_starts: self.expected_function_starts.clone(),
            expected_data_in_code: self.expected_data_in_code.clone(),
            expected_load_dylibs: self.expected_load_dylibs.clone(),
            expected_id_dylib: self.expected_id_dylib.clone(),
            no_sym: self.no_sym.clone(),
            no_dynsym: self.no_dynsym.clone(),
            does_not_contain: self.does_not_contain.clone(),
            contains_strings: self.contains_strings.clone(),
            expect_dynamic: self.expect_dynamic,
            expected_sections: self.expected_sections.clone(),
            absent_sections: self.absent_sections.clone(),
            expected_section_bytes: self.expected_section_bytes.clone(),
            output_file_matches: self.output_file_matches.clone(),
            ..Default::default()
        };
        ensure!(
            *self == supported,
            "One or more assertions are not supported for MachO"
        );

        self.verify_file_kind(obj)?;
        verify_symbol_assertions(obj, &self.expected_symtab_entries, obj.symbols(), "symtab")?;
        let exports = verify_macho_exports(obj, bytes)?;
        verify_macho_export_assertions(&exports, &self.expected_dynsym_entries)?;

        // Only explicitly expected re-exports may skip the nlist assertions.
        let regular_exports = self
            .expected_dynsym_entries
            .iter()
            .filter(|expected| expected.assertions.reexport.is_none())
            .cloned()
            .collect_vec();

        verify_symbol_assertions(obj, &regular_exports, obj.symbols(), "Mach-O symbol table")?;

        for absent in self.no_dynsym.iter().chain(&self.no_sym) {
            ensure!(
                !exports.contains_key(absent.as_bytes()),
                "Symbol `{absent}` should not exist in Mach-O exports trie"
            );
        }

        self.verify_macho_entry(obj)?;
        self.verify_macho_load_command_sizes(obj)?;
        verify_macho_function_starts(obj, bytes, self.expected_function_starts.as_deref())?;
        verify_macho_data_in_code(obj, bytes, self.expected_data_in_code.as_deref())?;
        self.verify_macho_load_dylibs(obj)?;
        verify_macho_dylib(obj, bytes, self.expected_id_dylib.as_ref())?;
        Self::verify_symbols_absent(&self.no_sym, obj.symbols(), "symtab")?;
        self.verify_expected_sections(obj)?;
        self.verify_absent_sections(obj)?;
        self.verify_section_bytes(obj)?;
        self.verify_strings(bytes)?;
        verify_no_overlapping_sections(obj)?;
        verify_no_overlapping_segments(obj)?;
        verify_chained_fixups_segment_offsets(obj, bytes)?;
        verify_macho_zerofill_offsets(obj)?;
        verify_macho_tlv_template_layout(obj)?;

        if linker_used.is_wild() {
            verify_macho_linkedit_tail(obj, bytes)?;
            verify_macho_tlv_descriptor_bindings(obj, bytes)?;
            verify_uuid(obj, bytes)?;
        }
        Ok(())
    }

    fn check_wasm_path(&self, path: &Path, linker_used: &Linker) -> Result {
        // Allowlist of assertion fields implemented for Wasm.
        let supported = Assertions {
            max_file_size: self.max_file_size,
            expected_sections: self.expected_sections.clone(),
            absent_sections: self.absent_sections.clone(),
            does_not_contain: self.does_not_contain.clone(),
            contains_strings: self.contains_strings.clone(),
            output_file_matches: self.output_file_matches.clone(),
            expected_symtab_entries: self.expected_symtab_entries.clone(),
            no_sym: self.no_sym.clone(),
            expected_func_imports: self.expected_func_imports.clone(),
            expected_func_import_count: self.expected_func_import_count,
            expect_shared_memory: self.expect_shared_memory,
            expected_memory_import: self.expected_memory_import.clone(),
            expected_table_import: self.expected_table_import.clone(),
            expected_func_type_count: self.expected_func_type_count,
            expected_table_maximum: self.expected_table_maximum,
            expected_module_name: self.expected_module_name.clone(),
            expected_data_segment_count: self.expected_data_segment_count,
            expected_tag_count: self.expected_tag_count,
            expected_data_segment_names: self.expected_data_segment_names.clone(),
            expected_wasm_relocs: self.expected_wasm_relocs.clone(),
            expected_section_bytes: self.expected_section_bytes.clone(),
            expected_dwarf_values: self.expected_dwarf_values.clone(),
            ..Default::default()
        };
        ensure!(
            *self == supported,
            "One or more assertions are not supported for Wasm"
        );

        validate_wasm(path, linker_used.name())?;
        ensure!(
            self.expected_sections
                .iter()
                .all(|s| s.assertions == SectionAssertions::default()),
            "Section property assertions are not supported for Wasm"
        );

        let info = WasmModuleInfo::parse(path)?;
        let linker_name = linker_used.name();
        let expected_sections: Vec<String> = self
            .expected_sections
            .iter()
            .map(|s| s.section_name.clone())
            .collect();
        info.ensure_sections(&expected_sections, linker_name)?;
        info.ensure_absent_sections(&self.absent_sections, linker_name)?;
        info.ensure_func_imports(
            &self.expected_func_imports,
            self.expected_func_import_count,
            linker_name,
        )?;
        info.ensure_func_type_count(self.expected_func_type_count, linker_name)?;
        info.ensure_func_types_unique(linker_name)?;
        info.ensure_exports(&self.expected_symtab_entries, &self.no_sym, linker_name)?;
        info.ensure_shared_memory(self.expect_shared_memory, linker_name)?;
        info.ensure_memory_import(self.expected_memory_import.as_ref(), linker_name)?;
        info.ensure_table_import(self.expected_table_import.as_ref(), linker_name)?;
        info.ensure_table(self.expected_table_maximum, linker_name)?;
        info.ensure_module_name(self.expected_module_name.as_ref(), linker_name)?;
        info.ensure_data_segment_count(self.expected_data_segment_count, linker_name)?;
        info.ensure_tag_count(self.expected_tag_count, linker_name)?;
        info.ensure_data_segment_names(&self.expected_data_segment_names, linker_name)?;
        info.ensure_relocs(&self.expected_wasm_relocs, linker_name)?;
        let obj = object::File::parse(info.bytes.as_slice()).context("Failed to parse Wasm")?;
        self.verify_dwarf_values(&obj, path, linker_name)?;
        self.verify_section_bytes(&obj)?;
        self.verify_strings(&info.bytes)?;
        Ok(())
    }

    fn expected_entry_address(&self, obj: &object::File) -> Result<Option<u64>> {
        let Some(expected_entry) = &self.expected_entry else {
            return Ok(None);
        };

        if let Ok(num) = parse_number(expected_entry) {
            return Ok(Some(num));
        }

        let symbol = obj
            .symbols()
            .find(|symbol| symbol.name() == Ok(expected_entry))
            .with_context(|| format!("Entry symbol `{expected_entry}` is not defined"))?;

        Ok(Some(symbol.address()))
    }

    fn verify_elf_entry(&self, obj: &object::File) -> Result {
        let Some(expected_address) = self.expected_entry_address(obj)? else {
            return Ok(());
        };

        let actual_address = match obj {
            object::File::Elf64(file) => file.elf_header().e_entry.get(file.endianness()),
            object::File::Elf32(file) => file.elf_header().e_entry.get(file.endianness()).into(),
            _ => bail!("ExpectEntry is only supported for ELF and Mach-O"),
        };
        ensure!(
            actual_address == expected_address,
            "Expected entry point `{}` at {expected_address:#x}, but ELF e_entry was {actual_address:#x}",
            self.expected_entry.as_deref().unwrap()
        );

        Ok(())
    }

    fn verify_macho_load_dylibs(&self, obj: &object::File) -> Result {
        if self.expected_load_dylibs.is_empty() {
            return Ok(());
        }

        let object::File::MachO64(file) = obj else {
            bail!("ExpectLoadDylib requires 64-bit Mach-O");
        };

        let e = file.endianness();
        let mut commands = file.macho_load_commands()?;
        let mut libraries = Vec::new();

        while let Some(command) = commands.next()? {
            if command.cmd() == object::macho::LC_LOAD_DYLIB {
                let dylib = command.dylib()?.context("Missing dylib command")?;
                libraries.push((
                    command.string(e, dylib.dylib.name)?,
                    dylib.dylib.current_version.get(e),
                    dylib.dylib.compatibility_version.get(e),
                ));
            }
        }

        for expected in &self.expected_load_dylibs {
            let name = &expected.name;
            let (_, actual_current, actual_compatibility) = libraries
                .iter()
                .filter(|(actual_name, _, _)| *actual_name == name.as_bytes())
                .exactly_one()
                .with_context(|| format!("Expected exactly one LC_LOAD_DYLIB for `{name}`"))?;
            expected.verify_versions("LC_LOAD_DYLIB", *actual_current, *actual_compatibility)?;
        }

        Ok(())
    }

    fn verify_macho_load_command_sizes(&self, obj: &object::File) -> Result {
        if self.expected_load_command_sizes.is_empty() {
            return Ok(());
        }
        let object::File::MachO64(file) = obj else {
            bail!("ExpectLoadCommandSize is only supported for 64-bit Mach-O");
        };

        for (expected_command, expected_sizes) in &self.expected_load_command_sizes {
            let mut commands = file.macho_load_commands()?;
            let mut actual_sizes = Vec::new();
            while let Some(command) = commands.next()? {
                if command.cmd().name() == Some(expected_command.as_str()) {
                    actual_sizes.push(command.cmdsize());
                }
            }
            ensure!(
                actual_sizes == *expected_sizes,
                "Expected {expected_command} command sizes {expected_sizes:?}, got {actual_sizes:?}"
            );
        }
        Ok(())
    }

    fn verify_macho_entry(&self, obj: &object::File) -> Result {
        let Some(expected_address) = self.expected_entry_address(obj)? else {
            return Ok(());
        };

        let object::File::MachO64(file) = obj else {
            bail!("ExpectEntry is only supported for 64-bit ELF and Mach-O");
        };

        let e = file.endianness();
        let mut segments = Vec::new();
        let mut entryoff = None;
        let mut commands = file.macho_load_commands()?;

        while let Some(command) = commands.next()? {
            match command.variant()? {
                LoadCommandVariant::Segment64(segment, _) => {
                    segments.push((
                        segment.vmaddr.get(e),
                        segment.vmsize.get(e),
                        segment.fileoff.get(e),
                        String::from_utf8_lossy(segment.name()).into_owned(),
                    ));
                }
                LoadCommandVariant::EntryPoint(entry) => {
                    entryoff = Some(entry.entryoff.get(e));
                }
                _ => {}
            }
        }

        let entryoff = entryoff.context("Missing LC_MAIN")?;
        let (text_vmaddr, _, text_fileoff, _) = segments
            .iter()
            .find(|(_, _, _, name)| name == object::macho::SEG_TEXT)
            .context("Missing __TEXT segment")?;

        let image_base = text_vmaddr
            .checked_sub(*text_fileoff)
            .context("__TEXT file offset is greater than its VM address")?;

        let actual_address = image_base + entryoff;
        let (_, _, _, segment_name) = segments
            .iter()
            .find(|(vmaddr, vmsize, _, _)| (*vmaddr..vmaddr + vmsize).contains(&actual_address))
            .with_context(|| {
                format!("LC_MAIN refers to unmapped virtual address {actual_address:#x}")
            })?;

        ensure!(
            actual_address == expected_address,
            "Expected entry point `{}` at {expected_address:#x}, but LC_MAIN refers to {actual_address:#x} in segment `{segment_name}`",
            self.expected_entry.as_deref().unwrap()
        );

        Ok(())
    }

    fn verify_expected_sections(&self, obj: &object::File) -> Result {
        for expected in &self.expected_sections {
            let section = obj
                .section_by_name(&expected.section_name)
                .with_context(|| {
                    format!("Expected section `{}` not found", expected.section_name)
                })?;

            if let Some(expected_flags) = expected.assertions.flags {
                let flags = match section.flags() {
                    object::SectionFlags::Elf { sh_flags, .. } => {
                        SectionFlags::from_bits_retain(sh_flags.0)
                    }
                    _ => SectionFlags::empty(),
                };
                ensure!(
                    flags == expected_flags,
                    "Section `{}` flags mismatch: expected {:?}, got {:?}",
                    expected.section_name,
                    expected_flags,
                    flags
                );
            }

            if let Some(expected_type) = expected.assertions.stype {
                let ptype = match section.flags() {
                    object::SectionFlags::Elf { sh_type, .. } => sh_type.0,
                    _ => 0,
                };
                ensure!(
                    ptype == expected_type,
                    "Section `{}` type mismatch: expected {:#x}, got {:#x}",
                    expected.section_name,
                    expected_type,
                    ptype
                );
            }

            if let Some(expected_address) = expected.assertions.address {
                let actual_address = section.address();
                ensure!(
                    actual_address == expected_address,
                    "Section `{}` address mismatch: expected {:#x}, got {:#x}",
                    expected.section_name,
                    expected_address,
                    actual_address
                );
            }

            if let Some(expected_index) = expected.assertions.index {
                let index = section.index().0;
                ensure!(
                    index == expected_index,
                    "Section `{}` index mismatch: expected {:#x}, got {:#x}",
                    expected.section_name,
                    expected_index,
                    index
                );
            }

            if let Some(expected_size) = expected.assertions.size {
                let actual_size = section.size();
                ensure!(
                    actual_size == expected_size,
                    "Section `{}` size mismatch: expected {}, got {}",
                    expected.section_name,
                    expected_size,
                    actual_size
                );
            }
        }
        Ok(())
    }

    fn verify_expected_relocs(&self, obj: &object::File) -> Result {
        for expected in &self.expected_relocs {
            let section = obj
                .section_by_name(&expected.section_name)
                .with_context(|| format!("Section `{}` not found", expected.section_name))?;
            let expected_offset = if let Some(offset) = expected.assertions.offset {
                section.address() + offset
            } else {
                let name = expected
                    .assertions
                    .at
                    .as_deref()
                    .expect("validated location");
                obj.symbols()
                    .find(|s| s.name() == Ok(name))
                    .with_context(|| format!("ExpectReloc symbol `{name}` not found"))?
                    .address()
            };
            let mut actual = Vec::new();
            let mut found = false;
            let is_dyn_reloc_section =
                matches!(expected.section_name.as_str(), ".rel.dyn" | ".rela.dyn");
            let relocs: Box<dyn Iterator<Item = (u64, object::Relocation)>> =
                if is_dyn_reloc_section {
                    Box::new(obj.dynamic_relocations().into_iter().flatten())
                } else {
                    Box::new(section.relocations())
                };
            for (offset, reloc) in relocs {
                let target_name = match reloc.target() {
                    object::RelocationTarget::Symbol(sym_idx) => {
                        let symbol = obj.symbol_by_index(sym_idx)?;
                        if symbol.kind() == object::SymbolKind::Section {
                            obj.section_by_index(
                                symbol
                                    .section_index()
                                    .context("Section symbol has no section")?,
                            )?
                            .name()?
                        } else {
                            symbol.name()?
                        }
                    }
                    object::RelocationTarget::Absolute => "",
                    _ => continue,
                };

                if target_name == expected.assertions.target {
                    let r_type = match reloc.flags() {
                        object::RelocationFlags::Elf { r_type } => Some(r_type.0),
                        _ => None,
                    };
                    if offset == expected_offset
                        && expected.assertions.r_type.is_none_or(|t| r_type == Some(t))
                        && expected
                            .assertions
                            .addend
                            .is_none_or(|a| reloc.addend() == a)
                    {
                        found = true;
                        break;
                    } else {
                        actual.push(format!(
                            "{offset:#x} -> {target_name}, type={r_type:?}, addend={}",
                            reloc.addend()
                        ));
                    }
                }
            }

            ensure!(
                found,
                "Expected relocation in `{}` at {expected_offset:#x} matching {:?}, got: {:?}",
                expected.section_name,
                expected.assertions,
                actual,
            );
        }
        Ok(())
    }

    fn verify_absent_sections(&self, obj: &object::File) -> Result {
        for name in &self.absent_sections {
            ensure!(
                obj.section_by_name(name).is_none(),
                "Section `{name}` should not exist but was found"
            );
        }
        Ok(())
    }

    fn verify_min_alloc_address(&self, obj: &object::File) -> Result {
        let Some(expected) = self.min_alloc_address else {
            return Ok(());
        };
        let min_address = obj
            .sections()
            .filter(|section| match section.flags() {
                object::SectionFlags::Elf { sh_flags, .. } => {
                    (sh_flags.0 & object::elf::SHF_ALLOC.0) != 0
                }
                _ => false,
            })
            .map(|section| section.address())
            .min();
        ensure!(
            min_address == Some(expected),
            "Minimum alloc section address mismatch: expected {expected:#x}, got {min_address:#x?}"
        );
        Ok(())
    }

    fn verify_gdb_index_cu_count(&self, obj: &object::File) -> Result {
        let Some(expected) = self.expected_gdb_index_cu_count else {
            return Ok(());
        };
        let data = gdb_index_section_data(obj, "ExpectGdbIndexCuCount")?;
        let hdr = GdbIndexOffsets::parse(&data)?;
        let cu_count = (hdr.tu_list - hdr.cu_list) / 16;
        ensure!(
            cu_count == expected,
            "ExpectGdbIndexCuCount: expected {expected} CUs, got {cu_count}"
        );
        Ok(())
    }

    fn verify_gdb_index_symbols(&self, obj: &object::File) -> Result {
        if self.expected_gdb_index_symbols.is_empty() {
            return Ok(());
        }
        let data = gdb_index_section_data(obj, "ExpectGdbIndexSymbol")?;
        let hdr = GdbIndexOffsets::parse(&data)?;
        let num_slots = (hdr.constant_pool - hdr.symbol_table) / 8;

        // Walk the hash table to collect all indexed symbol names.
        let mut found: HashSet<&str> = HashSet::new();
        for i in 0..num_slots {
            let so = hdr.symbol_table + i * 8;
            if so + 8 > data.len() {
                break;
            }
            let name_rel = u32::from_le_bytes(data[so..so + 4].try_into().unwrap()) as usize;
            let cv_rel = u32::from_le_bytes(data[so + 4..so + 8].try_into().unwrap()) as usize;
            if name_rel == 0 && cv_rel == 0 {
                continue;
            }
            let abs = hdr.constant_pool + name_rel;
            if abs >= data.len() {
                continue;
            }
            let end = data[abs..]
                .iter()
                .position(|&b| b == 0)
                .map_or(data.len(), |p| abs + p);
            if let Ok(name) = std::str::from_utf8(&data[abs..end]) {
                found.insert(name);
            }
        }

        for expected in &self.expected_gdb_index_symbols {
            ensure!(
                found.contains(expected.as_str()),
                "ExpectGdbIndexSymbol: `{expected}` not found in .gdb_index.\n\
                 Found symbols: {:?}",
                {
                    let mut v: Vec<_> = found.iter().collect();
                    v.sort();
                    v
                }
            );
        }
        Ok(())
    }

    fn verify_gdb_index_distinct_addr_cus(&self, obj: &object::File) -> Result {
        let Some(expected) = self.expected_gdb_index_distinct_addr_cus else {
            return Ok(());
        };
        let data = gdb_index_section_data(obj, "ExpectGdbIndexDistinctAddrCus")?;
        let hdr = GdbIndexOffsets::parse(&data)?;
        // Each address entry is 20 bytes: low_address(u64) + high_address(u64) + cu_index(u32).
        let entry_size = 20;
        let area = &data[hdr.address_area..hdr.symbol_table];
        let mut distinct_cus: HashSet<u32> = HashSet::new();
        for chunk in area.chunks_exact(entry_size) {
            let cu_index = u32::from_le_bytes(chunk[16..20].try_into().unwrap());
            distinct_cus.insert(cu_index);
        }
        ensure!(
            distinct_cus.len() >= expected,
            "ExpectGdbIndexDistinctAddrCus: expected at least {expected} distinct CU indices \
             in address area, got {} (indices: {:?})",
            distinct_cus.len(),
            {
                let mut v: Vec<_> = distinct_cus.iter().copied().collect();
                v.sort_unstable();
                v
            }
        );
        Ok(())
    }

    fn verify_section_bytes(&self, obj: &object::File) -> Result {
        for expected in &self.expected_section_bytes {
            let section = obj
                .section_by_name(&expected.section_name)
                .with_context(|| format!("Section `{}` not found", expected.section_name))?;

            let data = if let Some(range) = &expected.match_range {
                section.data()?.get(range.clone()).with_context(|| {
                    format!(
                        "Section `{}` range {range:?} is out of bounds",
                        expected.section_name
                    )
                })?
            } else {
                section.data()?
            };

            ensure!(
                data == expected.expected_bytes.as_slice(),
                "Section `{}` at offset {} bytes mismatch: expected {:02x?}, got {:02x?}",
                expected.section_name,
                expected.match_range.as_ref().map_or(0, |range| range.start),
                expected.expected_bytes,
                data,
            );
        }
        Ok(())
    }

    fn verify_eh_frame_terminator(obj: &object::File, linker: &Linker) -> Result {
        // BFD fails this check for at least one of our tests.
        if linker.is_bfd() {
            return Ok(());
        }

        // This check is mostly so that we don't enforce terminator checks when a test uses a linker
        // script to just concatenate .eh_frame without proper processing.
        if obj.section_by_name(".eh_frame_hdr").is_none() {
            return Ok(());
        }

        let Some(section) = obj.section_by_name(".eh_frame") else {
            return Ok(());
        };

        if let object::SectionFlags::Elf { sh_type, .. } = section.flags()
            && sh_type == object::elf::SHT_NOBITS
        {
            return Ok(());
        }

        let data = section.data()?;
        let mut reader = gimli::EndianSlice::new(data, gimli::LittleEndian);
        while !reader.is_empty() {
            let (length, _) = reader.read_initial_length()?;
            if length == 0 {
                ensure!(
                    reader.is_empty(),
                    "Section `.eh_frame` has a terminator before the end"
                );
                return Ok(());
            }
            reader.skip(length)?;
        }

        bail!("Section `.eh_frame` has no terminator")
    }

    fn verify_relr_count(&self, obj: &object::File) -> Result {
        let Some(expected_count) = self.relr_count else {
            return Ok(());
        };
        let Some(section) = obj.section_by_name(".relr.dyn") else {
            bail!("RelrCount: section `.relr.dyn` not found");
        };
        let data = section.data()?;
        let mut count: u64 = 0;
        if obj.is_64() {
            let mut i = 0;
            while i + 8 <= data.len() {
                let val = u64::from_le_bytes(data[i..i + 8].try_into().unwrap());
                if val & 1 == 0 {
                    // Address entry — encodes 1 relocation.
                    count += 1;
                } else {
                    // Bitmap entry — count set bits excluding LSB marker.
                    count += u64::from((val >> 1).count_ones());
                }
                i += 8;
            }
        } else {
            let mut i = 0;
            while i + 4 <= data.len() {
                let val = u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
                if val & 1 == 0 {
                    // Address entry — encodes 1 relocation.
                    count += 1;
                } else {
                    // Bitmap entry — count set bits excluding LSB marker.
                    count += u64::from((val >> 1).count_ones());
                }
                i += 4;
            }
        }
        ensure!(
            count >= expected_count,
            "RelrCount: expected at least {} RELR relocations, got {}",
            expected_count,
            count,
        );
        Ok(())
    }

    fn verify_elf<'data, File: object::read::elf::FileHeader<Endian = object::Endianness>>(
        &self,
        elf_obj: &object::read::elf::ElfFile<'data, File>,
        linker_used: &Linker,
    ) -> Result {
        self.verify_comment_section(elf_obj, linker_used)?;
        self.verify_load_alignment(elf_obj)?;
        self.verify_dynamic_entries(elf_obj)?;
        Self::verify_symbols_absent(&self.no_sym, elf_obj.dynamic_symbols(), "dynsym")?;
        Self::verify_symbols_absent(&self.no_dynsym, elf_obj.dynamic_symbols(), "dynsym")?;
        self.verify_program_headers(elf_obj)?;
        self.verify_section_entry_sizes(elf_obj)?;
        Ok(())
    }

    fn verify_section_entry_sizes<
        File: object::read::elf::FileHeader<Endian = object::Endianness>,
    >(
        &self,
        obj: &object::read::elf::ElfFile<'_, File>,
    ) -> Result {
        for expected in &self.expected_sections {
            if expected.assertions.max_entries.is_none() && expected.assertions.entsize.is_none() {
                continue;
            }

            let section = obj
                .section_by_name(&expected.section_name)
                .with_context(|| format!("Section `{}` not found", expected.section_name))?;
            let entry_size: u64 = section.elf_section_header().sh_entsize(obj.endian()).into();

            if let Some(expected_entsize) = expected.assertions.entsize {
                ensure!(
                    entry_size == expected_entsize,
                    "Section `{}` entry size mismatch: expected {}, got {}",
                    expected.section_name,
                    expected_entsize,
                    entry_size,
                );
            }

            if let Some(max_entries) = expected.assertions.max_entries {
                let entry_size = if entry_size == 0 { 1 } else { entry_size };
                let actual_entries = section.size() / entry_size;
                ensure!(
                    actual_entries <= max_entries,
                    "Section `{}` has {} entries, expected at most {}. \
                    Bitmap packing may not be working correctly.",
                    expected.section_name,
                    actual_entries,
                    max_entries,
                );
            }
        }

        Ok(())
    }

    fn verify_max_thunks(&self, binary_path: &Path) -> Result {
        let layout_path = linker_layout::layout_path(binary_path);
        let layout_bytes = std::fs::read(&layout_path);
        if layout_bytes.is_err() && !self.requires_metrics() {
            return Ok(());
        }
        let layout_bytes = layout_bytes.with_context(|| {
            format!("Failed to read layout file for `{}`", layout_path.display())
        })?;
        let layout = linker_layout::Layout::from_bytes(&layout_bytes)
            .with_context(|| format!("Failed to read layout from `{}`", layout_path.display()))?;
        let actual = layout.metrics.thunk_count;
        ensure!(
            actual <= self.max_thunks,
            "Too many thunks allocated: expected at most {}, but got {}",
            self.max_thunks,
            actual,
        );
        Ok(())
    }

    fn verify_comment_section<'data>(
        &self,
        obj: &impl object::Object<'data>,
        linker_used: &Linker,
    ) -> Result {
        // Verify that the linker identity string is null-terminated.
        let comment_section = obj.section_by_name(".comment");
        if let Some(section) = comment_section {
            let data = section.data()?;
            if !data.is_empty() && data.last() != Some(&0) {
                bail!(".comment section is not null-terminated");
            }
        }

        if self.expected_comments.is_empty() && obj.kind() != ObjectKind::Relocatable {
            match linker_used {
                Linker::Wild => {
                    if !was_linked_with_wild(obj) {
                        bail!("Object was supposed to be linked with wild, but is missing comment");
                    }
                }
                Linker::ThirdParty(linker) => {
                    if was_linked_with_wild(obj) {
                        bail!(
                            "Object was supposed to be linked with {linker}, but .comment \
                             indicates it was linked with Wild"
                        );
                    }
                }
            }
            return Ok(());
        }
        let actual_comments = read_comments(obj)?;
        for expected in &self.expected_comments {
            if let Some(expected) = expected.strip_suffix('*') {
                if !actual_comments
                    .iter()
                    .any(|actual| actual.starts_with(expected))
                {
                    bail!("Expected .comment starting with `{expected}`");
                }
            } else if !actual_comments.iter().any(|actual| actual == expected) {
                bail!("Expected .comment `{expected}`");
            }
        }

        Ok(())
    }

    fn verify_strings(&self, bytes: &[u8]) -> Result {
        for needle in &self.does_not_contain {
            if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                bail!("Binary contains `{needle}` when it shouldn't");
            }
        }
        for needle in &self.contains_strings {
            if !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                bail!("Binary doesn't contain `{needle}` when it should");
            }
        }
        Ok(())
    }

    fn verify_load_alignment<
        'data,
        File: object::read::elf::FileHeader<Endian = object::Endianness>,
    >(
        &self,
        obj: &object::read::elf::ElfFile<'data, File>,
    ) -> Result {
        let mut expected_load_alignments = self.expected_load_alignments.iter();
        let endian = obj.endian();
        let segments = obj.elf_program_headers();
        for segment in segments {
            if segment.p_type(endian) == object::elf::PT_LOAD {
                let alignment = segment.p_align(endian).into();
                let Some(expected) = expected_load_alignments.next() else {
                    return Ok(());
                };

                if alignment != *expected {
                    bail!("Expected LOAD segment alignment {expected:#x}, but got {alignment:#x}");
                }
            }
        }

        if expected_load_alignments.count() > 0 {
            bail!("No LOAD segment found");
        }

        Ok(())
    }

    fn verify_symbols_absent<'a, I>(
        absent_syms: &HashSet<String>,
        symbols: I,
        table_name: &str,
    ) -> Result
    where
        I: Iterator,
        I::Item: object::ObjectSymbol<'a>,
    {
        if absent_syms.is_empty() {
            return Ok(());
        }

        for sym in symbols {
            if let Ok(name) = sym.name()
                && absent_syms.contains(name)
            {
                bail!("Symbol `{name}` was supposed to be absent, but was found in {table_name}");
            }
        }

        Ok(())
    }

    fn verify_file_kind(&self, obj: &object::File) -> Result {
        // For now, our file-kind identification is limited to just whether there's a dynamic symbol
        // table.
        if self.expect_dynamic {
            ensure!(
                obj.dynamic_symbol_table().is_some() || obj.section_by_name(".dynsym").is_some(),
                "Expected a dynamic symbol table"
            );
        }

        Ok(())
    }

    fn verify_dynamic_entries<
        'data,
        File: object::read::elf::FileHeader<Endian = object::Endianness>,
    >(
        &self,
        obj: &object::read::elf::ElfFile<'data, File>,
    ) -> Result {
        if self.expected_dynamic_entries.is_empty()
            && self.absent_dynamic_entries.is_empty()
            && self.expected_plt_marking.is_none()
        {
            return Ok(());
        }

        let Some(dynamic_section) = obj.section_by_name(".dynamic") else {
            if !self.expected_dynamic_entries.is_empty() || self.expected_plt_marking == Some(true)
            {
                bail!(
                    "Expected dynamic entries {:?} but no .dynamic section found",
                    self.expected_dynamic_entries
                );
            }
            return Ok(());
        };

        let data = dynamic_section.data()?;
        let endian = obj.endian();
        let Ok(entries) = object::pod::slice_from_all_bytes::<File::Dyn>(data) else {
            bail!("Unexpected .dynamic section length {:#x}", data.len());
        };
        let mut found_tags: HashMap<&str, usize> = HashMap::new();

        for entry in entries {
            let tag = entry.d_tag(endian);
            if let Some(name) = dynamic_tag_name(tag, obj.architecture()) {
                *found_tags.entry(name).or_default() += 1;
            }

            if tag == object::elf::DT_NULL {
                break;
            }
        }

        for expected in &self.expected_dynamic_entries {
            let tag = &expected.tag;
            if !found_tags.contains_key(tag.as_str()) {
                bail!(
                    "Expected dynamic entry `{tag}` not found. Found: {:?}",
                    found_tags
                );
            }
            if let Some(count) = expected.count {
                let actual = found_tags[tag.as_str()];
                ensure!(
                    actual == count,
                    "Expected {count} `{tag}` entries, found {actual}"
                );
            }
        }

        for absent in &self.absent_dynamic_entries {
            if found_tags.contains_key(absent.as_str()) {
                bail!("Dynamic entry `{absent}` should be absent but was found");
            }
        }

        if let Some(marked) = self.expected_plt_marking {
            Self::verify_plt_marking(obj, entries, marked)?;
        }

        Ok(())
    }

    fn verify_plt_marking<
        'data,
        File: object::read::elf::FileHeader<Endian = object::Endianness>,
    >(
        obj: &object::read::elf::ElfFile<'data, File>,
        entries: &[File::Dyn],
        marked: bool,
    ) -> Result {
        ensure!(
            obj.architecture() == object::Architecture::X86_64,
            "ExpectPltMarking requires x86-64"
        );
        let endian = obj.endian();
        let tag_value = |name| {
            entries
                .iter()
                .take_while(|entry| entry.d_tag(endian) != object::elf::DT_NULL)
                .find(|entry| {
                    dynamic_tag_name(entry.d_tag(endian), obj.architecture()) == Some(name)
                })
                .map(|entry| entry.d_val(endian).into())
        };

        let (plt, plt_data) = if marked {
            let plt = tag_value("DT_X86_64_PLT").context("Missing DT_X86_64_PLT")?;
            let size = tag_value("DT_X86_64_PLTSZ").context("Missing DT_X86_64_PLTSZ")?;
            let entry_size = tag_value("DT_X86_64_PLTENT").context("Missing DT_X86_64_PLTENT")?;
            ensure!(
                entry_size == 16 && size > 0 && size % entry_size == 0,
                "Invalid marked PLT size {size} or entry size {entry_size}"
            );

            let data = obj
                .sections()
                .find_map(|section| section.data_range(plt, size).transpose())
                .transpose()?
                .context("Marked PLT range is not backed by a section")?;
            (plt, data)
        } else {
            for name in ["DT_X86_64_PLT", "DT_X86_64_PLTSZ", "DT_X86_64_PLTENT"] {
                ensure!(tag_value(name).is_none(), "Unexpected {name}");
            }
            (0, &[][..])
        };

        let section = obj.section_by_name(".rela.plt");
        let data = section
            .as_ref()
            .map(|section| section.data())
            .transpose()?
            .unwrap_or_default();
        let relocs = object::pod::slice_from_all_bytes::<object::elf::Rela64<_>>(data)
            .map_err(|_| error!("Invalid .rela.plt length"))?;
        let mut jump_slots = 0;

        for reloc in relocs {
            if reloc.r_type(endian, false) != object::elf::R_X86_64_JUMP_SLOT {
                continue;
            }
            jump_slots += 1;
            let branch = reloc.r_addend.get(endian) as u64;
            if !marked {
                ensure!(branch == 0, "Unmarked JUMP_SLOT has a nonzero addend");
                continue;
            }

            let offset = usize::try_from(branch.wrapping_sub(plt))?;
            let instruction = plt_data
                .get(offset..)
                .and_then(|data| data.get(..6))
                .context("JUMP_SLOT addend is outside the marked PLT")?;
            ensure!(
                instruction[..2] == [0xff, 0x25],
                "JUMP_SLOT addend does not point to an indirect jump"
            );

            let displacement = i32::from_le_bytes(instruction[2..].try_into().unwrap());
            ensure!(
                branch
                    .wrapping_add(6)
                    .wrapping_add_signed(i64::from(displacement))
                    == reloc.r_offset.get(endian),
                "Marked PLT jump does not reference its JUMP_SLOT"
            );
        }

        ensure!(
            !marked || jump_slots > 0,
            "Marked PLT has no JUMP_SLOT relocations"
        );
        Ok(())
    }

    fn verify_program_headers<
        'data,
        File: object::read::elf::FileHeader<Endian = object::Endianness>,
    >(
        &self,
        obj: &object::read::elf::ElfFile<'data, File>,
    ) -> Result {
        if self.expected_program_headers.is_empty() && self.absent_program_headers.is_empty() {
            return Ok(());
        }

        let endian = obj.endian();

        let headers = obj.elf_program_headers();
        let mut header_sections = Vec::with_capacity(headers.len());
        let mut header_types = HashSet::new();
        for header in headers {
            header_sections.push(Self::get_sections_in_segment(obj, header));
            header_types.insert(header.p_type(endian).0);
        }

        for expected in &self.expected_program_headers {
            let mut found = false;
            for (header, actual_sections) in headers.iter().zip(&header_sections) {
                if header.p_type(endian).0 == expected.ptype as u32 {
                    let assertions = &expected.assertions;
                    let expected_sections = &assertions.sections;

                    if let Some(expected_flags) = assertions.flags
                        && header.p_flags(endian).0 != expected_flags.bits()
                    {
                        continue;
                    }

                    if let Some(expected_paddr) = assertions.paddr
                        && header.p_paddr(endian).into() != expected_paddr
                    {
                        continue;
                    }

                    if let Some(expected_vaddr) = assertions.vaddr
                        && header.p_vaddr(endian).into() != expected_vaddr
                    {
                        continue;
                    }

                    if let Some(expected_file_size) = assertions.file_size
                        && header.p_filesz(endian).into() != expected_file_size
                    {
                        continue;
                    }

                    if let Some(expected_mem_size) = assertions.mem_size
                        && header.p_memsz(endian).into() != expected_mem_size
                    {
                        continue;
                    }

                    if let Some(expected_offset) = assertions.offset
                        && header.p_offset(endian).into() != expected_offset
                    {
                        continue;
                    }

                    if expected_sections.is_empty() {
                        found = true;
                        break;
                    } else {
                        let mut has_wildcard = false;
                        let mut sections_found = 0;

                        for section in expected_sections {
                            if section == "*" {
                                sections_found += 1;
                                has_wildcard = true;
                                continue;
                            }
                            if actual_sections.contains(&section.as_str()) {
                                sections_found += 1;
                            }
                        }

                        if sections_found == expected_sections.len()
                            && (has_wildcard || actual_sections.len() == expected_sections.len())
                        {
                            found = true;
                            break;
                        }
                    }
                }
            }

            if !found {
                bail!(
                    "Expected program header `{}' with flags {:?}, sections {:?}, mem-size {:?} filesize {:?} and offset {:?} not found.",
                    expected.ptype,
                    expected.assertions.flags,
                    expected.assertions.sections,
                    expected.assertions.mem_size,
                    expected.assertions.file_size,
                    expected.assertions.offset,
                );
            }
        }

        for header in &self.absent_program_headers {
            if header_types.contains(&(*header as u32)) {
                bail!("Program header `{header}' should be absent but was found.");
            }
        }

        Ok(())
    }

    fn get_sections_in_segment<
        'data,
        File: object::read::elf::FileHeader<Endian = object::Endianness>,
    >(
        obj: &object::read::elf::ElfFile<'data, File>,
        header: &File::ProgramHeader,
    ) -> HashSet<&'data str> {
        let endian = obj.endian();
        let p_vaddr = header.p_vaddr(endian).into();
        let p_memsz = header.p_memsz(endian).into();
        let p_offset = header.p_offset(endian).into();
        let p_filesz = header.p_filesz(endian).into();

        let mut sections = HashSet::new();
        for section in obj.sections() {
            let Ok(name) = section.name() else {
                continue;
            };

            let sh_addr = section.address();
            let sh_size = section.size();
            let (sh_offset, sh_filesz) = section.file_range().unwrap_or((0, 0));

            let is_alloc = match section.flags() {
                object::SectionFlags::Elf { sh_flags, .. } => {
                    (sh_flags.0 & object::elf::SHF_ALLOC.0) != 0
                }
                _ => section.flags() != object::SectionFlags::None,
            };

            if header.p_type(endian) == object::elf::PT_RISCV_ATTRIBUTES {
                let in_file = !is_alloc
                    && sh_offset >= p_offset
                    && sh_offset.saturating_add(sh_filesz) <= p_offset.saturating_add(p_filesz)
                    && p_filesz > 0
                    && sh_filesz > 0;
                if in_file {
                    sections.insert(name);
                }
                continue;
            }

            if !is_alloc {
                continue;
            }

            let in_mem = is_alloc
                && sh_addr >= p_vaddr
                && sh_addr + sh_size <= p_vaddr + p_memsz
                && p_memsz > 0;
            let in_file = sh_offset >= p_offset
                && sh_offset.saturating_add(sh_filesz) <= p_offset.saturating_add(p_filesz)
                && p_filesz > 0
                && sh_filesz > 0;

            if in_mem || in_file {
                sections.insert(name);
            }
        }
        sections
    }

    /// Returns whether we have assertions configured that require metrics to be enabled. Even if
    /// this returns false, if diffing is enabled, we'll collect metrics and check them.
    fn requires_metrics(&self) -> bool {
        // If max_thunks is 0 (the default), then we consider checking it to be optional. e.g. it
        // won't be checked for the test that writes the output to /dev/null.
        self.max_thunks > 0
    }
}

fn parse_number(s: &str) -> Result<u64> {
    if let Some(hex) = s.strip_prefix("0x") {
        return Ok(u64::from_str_radix(hex, 16)?);
    }

    if s.bytes().all(|byte| byte.is_ascii_digit()) {
        return Ok(s.parse()?);
    }

    bail!("Failed to parse `{s}` as a number");
}

/// Parsed offsets from a `.gdb_index` header, version-agnostic.
struct GdbIndexOffsets {
    cu_list: usize,
    tu_list: usize,
    address_area: usize,
    symbol_table: usize,
    constant_pool: usize,
}

impl GdbIndexOffsets {
    /// Parse from section data. Handles both the 6-field header (versions <= 7)
    /// and the 7-field header (versions 8+, which adds a shortcut table offset).
    fn parse(data: &[u8]) -> Result<Self> {
        ensure!(data.len() >= 24, ".gdb_index too small for header");
        let version = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let cu_list = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
        let tu_list = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        let address_area = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        let symbol_table = u32::from_le_bytes(data[16..20].try_into().unwrap()) as usize;
        let constant_pool = if version >= 8 {
            ensure!(
                data.len() >= 28,
                ".gdb_index v{version} too small for header"
            );
            // Version 8+: header has a shortcut_table_offset between symbol_table and
            // constant_pool.
            u32::from_le_bytes(data[24..28].try_into().unwrap()) as usize
        } else {
            // Version <= 7: no shortcut table; constant_pool immediately follows
            // symbol_table_offset.
            u32::from_le_bytes(data[20..24].try_into().unwrap()) as usize
        };
        Ok(Self {
            cu_list,
            tu_list,
            address_area,
            symbol_table,
            constant_pool,
        })
    }
}

fn gdb_index_section_data(obj: &object::File, directive: &str) -> Result<Vec<u8>> {
    let section = obj
        .section_by_name(".gdb_index")
        .with_context(|| format!("{directive}: .gdb_index section not found"))?;
    Ok(section.data()?.to_vec())
}

fn verify_elf_section_header_zero(obj: &object::File) -> Result {
    // Can't use Object::sections() since it skips header zero.
    let section_type = match obj {
        object::File::Elf32(elf) => elf
            .elf_section_table()
            .iter()
            .next()
            .map(|section| section.sh_type.get(elf.endian())),
        object::File::Elf64(elf) => elf
            .elf_section_table()
            .iter()
            .next()
            .map(|section| section.sh_type.get(elf.endian())),
        _ => return Ok(()),
    };

    if let Some(section_type) = section_type {
        ensure!(
            section_type == object::elf::SHT_NULL,
            "Section header zero must be SHT_NULL, got {section_type:?}",
        );
    }
    Ok(())
}

fn verify_no_overlapping_sections(obj: &object::File) -> Result {
    let mut ranges = Vec::new();
    for section in obj.sections() {
        if let Some((start, size)) = section.file_range()
            && size != 0
        {
            ranges.push((start, start + size, section.name()?.to_owned()));
        }
        section.data()?;
    }

    ranges.sort_unstable_by_key(|range| range.0);
    for ((_, previous_end, previous_name), (start, _, name)) in ranges.iter().tuple_windows() {
        if start < previous_end {
            bail!("Section {name} overlaps with section {previous_name}");
        }
    }

    Ok(())
}

fn verify_no_overlapping_segments(obj: &object::File) -> Result {
    let mut segments = Vec::new();
    let mut extract_segments = |i, start: u64, size: u64, p_type| {
        if p_type == object::elf::PT_LOAD && size > 0 {
            segments.push((i, start, start + size));
        }
    };

    match obj {
        object::File::Elf64(elf_obj) => {
            for (i, seg) in elf_obj.elf_program_headers().iter().enumerate() {
                extract_segments(
                    i,
                    seg.p_vaddr(elf_obj.endian()),
                    seg.p_memsz(elf_obj.endian()),
                    seg.p_type(elf_obj.endian()),
                );
            }
        }
        object::File::Elf32(elf_obj) => {
            for (i, seg) in elf_obj.elf_program_headers().iter().enumerate() {
                extract_segments(
                    i,
                    seg.p_vaddr(elf_obj.endian()).into(),
                    seg.p_memsz(elf_obj.endian()).into(),
                    seg.p_type(elf_obj.endian()),
                );
            }
        }
        _ => return Ok(()),
    }

    let sorted_segments = segments.into_iter().sorted_by_key(|seg| seg.1);

    for ((idx1, start1, end1), (idx2, start2, end2)) in sorted_segments.tuple_windows() {
        if start2 < end1 {
            bail!(
                "Program segment {} (vaddr={:#x}..{:#x}) overlaps with \
                             segment {} (vaddr={:#x}..{:#x})",
                idx1,
                start1,
                end1,
                idx2,
                start2,
                end2
            );
        }
    }
    Ok(())
}

/// Verifies that `--only-keep-debug` output preserves symbols, section addresses, and build ID from
/// the normal link, while converting allocatable non-NOTE sections to SHT_NOBITS.
fn verify_only_keep_debug(stripped_path: &Path, debug_path: &Path) -> Result {
    let stripped_bytes = std::fs::read(stripped_path).with_context(|| {
        format!(
            "Failed to read stripped output: {}",
            stripped_path.display()
        )
    })?;
    let debug_bytes = std::fs::read(debug_path)
        .with_context(|| format!("Failed to read debug output: {}", debug_path.display()))?;

    let stripped_obj = object::File::parse(stripped_bytes.as_slice())
        .context("Failed to parse stripped output")?;
    let debug_obj =
        object::File::parse(debug_bytes.as_slice()).context("Failed to parse debug output")?;

    // Compare symbol addresses. --strip-debug retains .symtab (only removes .debug_*
    // sections), and --only-keep-debug retains the full symbol table. Empirically, across
    // Wild, ld.bfd, and ld.lld, both outputs have identical .symtab entries. Every symbol
    // in the stripped output must exist in the debug output with the same address.
    let debug_symbols: HashMap<Vec<u8>, u64> = debug_obj
        .symbols()
        .filter(|s| !s.name_bytes().unwrap_or_default().is_empty())
        .map(|s| (s.name_bytes().unwrap_or_default().to_vec(), s.address()))
        .collect();

    for sym in stripped_obj.symbols() {
        let name = sym.name_bytes().unwrap_or_default();
        if name.is_empty() || sym.is_undefined() {
            continue;
        }
        if let Some(&debug_addr) = debug_symbols.get(name) {
            ensure!(
                sym.address() == debug_addr,
                "Symbol `{}` address mismatch: stripped=0x{:x}, debug=0x{:x}",
                String::from_utf8_lossy(name),
                sym.address(),
                debug_addr,
            );
        } else {
            bail!(
                "Symbol `{}` present in stripped output but missing from debug output",
                String::from_utf8_lossy(name),
            );
        }
    }

    // Compare section addresses. The debug output is a strict superset of the stripped
    // output's sections (it additionally has .debug_* sections). Every section in the
    // stripped output must exist in the debug output at the same address. Non-alloc
    // sections (.comment, .symtab, etc.) have sh_addr=0 in both, so they match trivially.
    let debug_sections: HashMap<String, u64> = debug_obj
        .sections()
        .filter_map(|s| s.name().ok().map(|n| (n.to_string(), s.address())))
        .collect();

    for sec in stripped_obj.sections() {
        let name = sec.name().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let debug_addr = debug_sections.get(name).ok_or_else(|| {
            error!("Section `{name}` present in stripped output but missing from debug output")
        })?;
        ensure!(
            sec.address() == *debug_addr,
            "Section `{name}` address mismatch: stripped=0x{:x}, debug=0x{:x}",
            sec.address(),
            debug_addr,
        );
    }

    // Build-id validation: both outputs should have matching build-id content.
    let stripped_build_id = stripped_obj.section_by_name(".note.gnu.build-id");
    let debug_build_id = debug_obj.section_by_name(".note.gnu.build-id");
    match (stripped_build_id, debug_build_id) {
        (Some(stripped_sec), Some(debug_sec)) => {
            ensure!(
                stripped_sec.data()? == debug_sec.data()?,
                ".note.gnu.build-id content mismatch between stripped and debug output"
            );
        }
        (None, None) => {}
        (Some(_), None) => {
            bail!(".note.gnu.build-id present in stripped output but missing from debug output");
        }
        (None, Some(_)) => {
            bail!(".note.gnu.build-id present in debug output but absent from stripped output");
        }
    }

    // Verify alloc non-NOTE sections in debug output are NOBITS (hollowed out).
    for sec in debug_obj.sections() {
        let flags = sec.flags();
        if let object::SectionFlags::Elf { sh_flags, sh_type } = flags {
            let is_alloc = (sh_flags.0 & object::elf::SHF_ALLOC.0) != 0;
            let is_note = sh_type == object::elf::SHT_NOTE;
            if is_alloc && !is_note {
                ensure!(
                    sh_type == object::elf::SHT_NOBITS,
                    "Section `{}` is SHF_ALLOC and not NOTE, expected SHT_NOBITS, got type {:?}",
                    sec.name().unwrap_or("?"),
                    sh_type,
                );
            }
        }
    }

    // Verify debug sections are retained and non-empty.
    for debug_section_name in &[".debug_info", ".debug_abbrev", ".debug_line", ".debug_str"] {
        let sec = debug_obj
            .section_by_name(debug_section_name)
            .with_context(|| format!("Debug section `{debug_section_name}` missing from output"))?;
        ensure!(
            sec.size() > 0,
            "Debug section `{debug_section_name}` exists but is empty",
        );
    }

    // Verify .symtab is retained in the debug output.
    ensure!(
        debug_obj.section_by_name(".symtab").is_some(),
        ".symtab section missing from debug output",
    );

    Ok(())
}

#[derive(Debug)]
struct MachOExport {
    address: Option<u64>,
    reexport: Option<(u64, Vec<u8>)>,
    flags: object::macho::ExportSymbolFlags,
}

fn verify_macho_export_assertions(
    exports: &HashMap<Vec<u8>, MachOExport>,
    assertions: &[ExpectedSymtabEntry],
) -> Result {
    for expected in assertions {
        let export = exports.get(expected.name.as_bytes()).with_context(|| {
            format!(
                "Missing expected symbol in Mach-O exports trie: {}",
                expected.name
            )
        })?;

        if let Some(ordinal) = expected.assertions.reexport {
            let (actual_ordinal, import_name) = export
                .reexport
                .as_ref()
                .with_context(|| format!("Expected re-export for {}", expected.name))?;

            ensure!(
                *actual_ordinal == ordinal,
                "Incorrect re-export ordinal for {}: expected {ordinal}, got {actual_ordinal}",
                expected.name
            );

            ensure!(
                import_name.is_empty() || import_name == expected.name.as_bytes(),
                "Unexpected re-export target for {}: {}",
                expected.name,
                String::from_utf8_lossy(import_name)
            );
        }

        if let Some(expected_address) = expected.assertions.absolute_address {
            ensure!(
                export.address == Some(expected_address),
                "Expected Mach-O export `{}` to have address {expected_address:#x}, but it had \
                 {:?}",
                expected.name,
                export.address
            );
        }

        if let Some(expected_binding) = expected.assertions.binding.as_deref() {
            ensure!(
                matches!(expected_binding, "global" | "weak"),
                "Mach-O export `{}` has invalid expected binding `{expected_binding}`; expected \
                 global or weak",
                expected.name
            );

            let actual_binding = if export
                .flags
                .contains(object::macho::EXPORT_SYMBOL_FLAGS_WEAK_DEFINITION)
            {
                "weak"
            } else {
                "global"
            };

            ensure!(
                actual_binding == expected_binding,
                "Expected Mach-O export `{}` to have binding `{expected_binding}`, but it had \
                 `{actual_binding}`",
                expected.name
            );
        }
    }
    Ok(())
}

fn verify_macho_exports(obj: &object::File, bytes: &[u8]) -> Result<HashMap<Vec<u8>, MachOExport>> {
    let object::File::MachO64(file) = obj else {
        return Ok(HashMap::new());
    };

    let e = file.endianness();
    let mut load_commands = file.macho_load_commands()?;
    let mut text_vmaddr = None;
    let mut linkedit_range = None;
    let mut exports_command = None;

    while let Some(load_command) = load_commands.next()? {
        match load_command.variant()? {
            LoadCommandVariant::Segment64(segment, _) => match segment.name() {
                name if name == SEG_TEXT.as_bytes() => {
                    text_vmaddr = Some(segment.vmaddr.get(e));
                }
                name if name == SEG_LINKEDIT.as_bytes() => {
                    let start = segment.fileoff.get(e);
                    let end = start
                        .checked_add(segment.filesize.get(e))
                        .context("Mach-O __LINKEDIT range overflow")?;
                    linkedit_range = Some(start..end);
                }
                _ => {}
            },
            LoadCommandVariant::LinkeditData(command)
                if command.cmd.get(e) == LC_DYLD_EXPORTS_TRIE =>
            {
                ensure!(
                    exports_command.replace(command).is_none(),
                    "Multiple LC_DYLD_EXPORTS_TRIE commands"
                );
            }
            _ => {}
        }
    }

    let Some(command) = exports_command else {
        return Ok(HashMap::new());
    };

    // An empty export policy can produce a zero-sized trie with no root node.
    if command.datasize.get(e) == 0 {
        return Ok(HashMap::new());
    }

    let image_base = text_vmaddr.context("Missing Mach-O __TEXT segment")?;
    let linkedit_range = linkedit_range.context("Missing Mach-O __LINKEDIT segment")?;
    let data_start = u64::from(command.dataoff.get(e));

    let data_end = data_start
        .checked_add(u64::from(command.datasize.get(e)))
        .context("Mach-O exports trie range overflow")?;

    ensure!(
        data_start >= linkedit_range.start && data_end <= linkedit_range.end,
        "Mach-O exports trie range {data_start:#x}..{data_end:#x} is outside __LINKEDIT \
         {:#x}..{:#x}",
        linkedit_range.start,
        linkedit_range.end
    );

    let mut exports = HashMap::new();
    for export in command.exports_trie(e, bytes)? {
        let export = export?;
        let name = export.name().to_vec();

        let flags = export.flags();
        let (address, reexport) = match export.data() {
            ExportData::Regular { address } => {
                let address = if flags.kind() == object::macho::EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE {
                    *address
                } else {
                    image_base
                        .checked_add(*address)
                        .context("Mach-O export address overflow")?
                };
                (Some(address), None)
            }
            ExportData::Reexport {
                dylib_ordinal,
                import_name,
            } => {
                ensure!(*dylib_ordinal != 0, "Invalid re-export ordinal");
                (None, Some((*dylib_ordinal, import_name.to_vec())))
            }
            ExportData::StubAndResolver { .. } => bail!("Unsupported Mach-O export"),
        };

        let old = exports.insert(
            name.clone(),
            MachOExport {
                address,
                reexport,
                flags,
            },
        );

        ensure!(
            old.is_none(),
            "Duplicate symbol in Mach-O exports trie: {}",
            String::from_utf8_lossy(&name)
        );
    }

    Ok(exports)
}

fn verify_macho_function_starts(
    obj: &object::File,
    bytes: &[u8],
    expected: Option<&str>,
) -> Result {
    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    let e = file.endianness();
    let mut commands = file.macho_load_commands()?;
    let mut functions = None;
    let mut text_address = None;
    let mut linkedit_range = None;

    while let Some(command) = commands.next()? {
        match command.variant()? {
            LoadCommandVariant::LinkeditData(data) if command.cmd() == LC_FUNCTION_STARTS => {
                ensure!(
                    functions.replace(data).is_none(),
                    "Duplicate LC_FUNCTION_STARTS"
                );
            }
            LoadCommandVariant::Segment64(segment, _) if segment.name() == b"__TEXT" => {
                text_address = Some(segment.vmaddr.get(e));
            }
            LoadCommandVariant::Segment64(segment, _) if segment.name() == b"__LINKEDIT" => {
                let start = segment.fileoff.get(e);
                linkedit_range = Some(start..start + segment.filesize.get(e));
            }
            _ => {}
        }
    }

    if expected == Some("none") {
        ensure!(functions.is_none(), "Unexpected LC_FUNCTION_STARTS");
        return Ok(());
    }

    let Some(functions) = functions else {
        ensure!(expected.is_none(), "Missing LC_FUNCTION_STARTS");
        return Ok(());
    };

    let start = u64::from(functions.dataoff.get(e));
    let end = start + u64::from(functions.datasize.get(e));
    let linkedit_range = linkedit_range.context("Missing __LINKEDIT")?;

    ensure!(
        start >= linkedit_range.start && end <= linkedit_range.end,
        "Function starts outside __LINKEDIT"
    );
    ensure!(
        start % 8 == 0 && end % 8 == 0,
        "Unaligned function starts table"
    );

    let data = bytes
        .get(start as usize..end as usize)
        .context("Invalid function starts range")?;

    // Decode independently of the writer and require a terminator followed only by padding.
    let mut remaining = object::read::Bytes(data);
    loop {
        let delta = remaining
            .read_uleb128()
            .map_err(|_| error!("Missing function starts terminator"))?;
        if delta == 0 {
            ensure!(
                remaining.0.iter().all(|byte| *byte == 0),
                "Nonzero function starts padding"
            );
            break;
        }
    }

    let actual = functions
        .function_starts(e, bytes, text_address.context("Missing __TEXT")?)?
        .collect::<Result<Vec<_>, _>>()?;
    ensure!(
        actual.windows(2).all(|pair| pair[0] < pair[1]),
        "Function starts are not strictly increasing"
    );

    if let Some(expected) = expected {
        let (expected, allow_extra) = expected
            .strip_suffix(" ...")
            .map_or((expected, false), |expected| (expected, true));
        let mut addresses = expected
            .split_whitespace()
            .map(|location| macho_symbol_location_address(obj, location))
            .collect::<Result<Vec<_>>>()?;

        addresses.sort_unstable();
        addresses.dedup();

        if allow_extra {
            ensure!(
                addresses
                    .iter()
                    .all(|address| actual.binary_search(address).is_ok()),
                "Expected function starts to include {addresses:x?}, got {actual:x?}"
            );
        } else {
            ensure!(
                actual == addresses,
                "Expected function starts {addresses:x?}, got {actual:x?}"
            );
        }
    }

    Ok(())
}

fn verify_macho_data_in_code(obj: &object::File, bytes: &[u8], expected: Option<&str>) -> Result {
    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    let e = file.endianness();
    let mut commands = file.macho_load_commands()?;
    let mut table = None;
    let mut text_address = None;
    let mut linkedit_range = None;

    while let Some(command) = commands.next()? {
        match command.variant()? {
            LoadCommandVariant::LinkeditData(data) if command.cmd() == LC_DATA_IN_CODE => {
                ensure!(table.replace(data).is_none(), "Duplicate LC_DATA_IN_CODE");
            }
            LoadCommandVariant::Segment64(segment, _) if segment.name() == b"__TEXT" => {
                text_address = Some(segment.vmaddr.get(e));
            }
            LoadCommandVariant::Segment64(segment, _) if segment.name() == b"__LINKEDIT" => {
                let start = segment.fileoff.get(e);
                linkedit_range = Some(start..start + segment.filesize.get(e));
            }
            _ => {}
        }
    }

    if expected == Some("none") {
        ensure!(table.is_none(), "Unexpected LC_DATA_IN_CODE");
        return Ok(());
    }

    let Some(table) = table else {
        ensure!(expected.is_none(), "Missing LC_DATA_IN_CODE");
        return Ok(());
    };

    let start = u64::from(table.dataoff.get(e));
    let end = start + u64::from(table.datasize.get(e));
    if start != end {
        let linkedit_range = linkedit_range.context("Missing __LINKEDIT")?;
        ensure!(
            start >= linkedit_range.start && end <= linkedit_range.end,
            "Data in code table outside __LINKEDIT"
        );
    }

    let data = bytes
        .get(start as usize..end as usize)
        .context("Invalid data in code range")?;
    let actual = object::pod::slice_from_all_bytes::<
        object::macho::DataInCodeEntry<object::Endianness>,
    >(data)
    .map_err(|()| error!("Data in code table size is not a multiple of the entry size"))?
    .iter()
    .map(|entry| {
        (
            entry.offset.get(e),
            entry.length.get(e),
            entry.kind.get(e).0,
        )
    })
    .collect_vec();
    ensure!(
        actual.is_sorted_by_key(|(offset, ..)| *offset),
        "Data in code entries are not sorted by offset"
    );

    let Some(expected) = expected else {
        return Ok(());
    };

    let text_address = text_address.context("Missing __TEXT")?;
    let expected = expected
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let [location, length, kind] = entry
                .split_whitespace()
                .collect_array()
                .with_context(|| format!("Invalid data in code entry `{entry}`"))?;
            let offset = macho_symbol_location_address(obj, location)?
                .checked_sub(text_address)
                .with_context(|| format!("`{location}` is before __TEXT"))?;
            Ok((u32::try_from(offset)?, length.parse()?, kind.parse()?))
        })
        .collect::<Result<Vec<(u32, u16, u16)>>>()?;

    ensure!(
        actual == expected,
        "Expected data in code entries {expected:x?}, got {actual:x?}"
    );

    Ok(())
}

/// Returns the address of a location written as a symbol name, optionally followed by a signed
/// decimal byte offset (e.g. `_main+8`).
fn macho_symbol_location_address(obj: &object::File, location: &str) -> Result<u64> {
    let (name, offset) = location
        .rfind(['+', '-'])
        .and_then(|index| {
            location[index..]
                .parse::<i64>()
                .ok()
                .map(|offset| (&location[..index], offset))
        })
        .unwrap_or((location, 0));
    obj.symbols()
        .find(|symbol| symbol.name() == Ok(name))
        .map(|symbol| symbol.address())
        .with_context(|| format!("Missing symbol `{name}`"))?
        .checked_add_signed(offset)
        .with_context(|| format!("Invalid address `{name}{offset:+}`"))
}

fn verify_macho_linkedit_tail(obj: &object::File, bytes: &[u8]) -> Result {
    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    let e = file.endianness();
    let mut commands = file.macho_load_commands()?;
    let mut exports = None;
    let mut functions = None;
    let mut data_in_code = None;
    let mut symtab = None;
    let mut signature = None;
    let mut linkedit = None;

    while let Some(command) = commands.next()? {
        match command.variant()? {
            LoadCommandVariant::LinkeditData(data) if command.cmd() == LC_DYLD_EXPORTS_TRIE => {
                exports = Some(data);
            }
            LoadCommandVariant::LinkeditData(data) if command.cmd() == LC_FUNCTION_STARTS => {
                functions = Some(data);
            }
            LoadCommandVariant::LinkeditData(data) if command.cmd() == LC_DATA_IN_CODE => {
                data_in_code = Some(data);
            }
            LoadCommandVariant::LinkeditData(data) if command.cmd() == LC_CODE_SIGNATURE => {
                signature = Some(data);
            }
            LoadCommandVariant::Symtab(data) => symtab = Some(data),
            LoadCommandVariant::Segment64(segment, _) if segment.name() == b"__LINKEDIT" => {
                linkedit = Some(segment);
            }
            _ => {}
        }
    }

    let exports = exports.context("Missing LC_DYLD_EXPORTS_TRIE")?;
    let symtab = symtab.context("Missing LC_SYMTAB")?;
    let signature = signature.context("Missing LC_CODE_SIGNATURE")?;
    let linkedit = linkedit.context("Missing __LINKEDIT")?;

    let exports_end = u64::from(exports.dataoff.get(e)) + u64::from(exports.datasize.get(e));
    let mut metadata_end = exports_end.next_multiple_of(8);
    if let Some(functions) = functions {
        ensure!(
            u64::from(functions.dataoff.get(e)) == metadata_end,
            "Unexpected gap before function starts"
        );
        metadata_end += u64::from(functions.datasize.get(e));
    }
    if let Some(data_in_code) = data_in_code {
        ensure!(
            u64::from(data_in_code.dataoff.get(e)) == metadata_end,
            "Unexpected gap before data in code"
        );
        metadata_end += u64::from(data_in_code.datasize.get(e));
    }
    ensure!(
        u64::from(symtab.symoff.get(e)) == metadata_end,
        "Unused allocation before Mach-O symbol table"
    );

    let symtab_end = u64::from(symtab.symoff.get(e))
        + u64::from(symtab.nsyms.get(e))
            * size_of::<object::macho::Nlist64<object::Endianness>>() as u64;
    ensure!(
        u64::from(symtab.stroff.get(e)) == symtab_end,
        "Unexpected gap after Mach-O symbol table"
    );

    let strtab_end = u64::from(symtab.stroff.get(e)) + u64::from(symtab.strsize.get(e));
    ensure!(
        u64::from(signature.dataoff.get(e)) == strtab_end.next_multiple_of(16),
        "Unexpected gap before Mach-O code signature"
    );

    let end = u64::from(signature.dataoff.get(e)) + u64::from(signature.datasize.get(e));
    ensure!(
        end == bytes.len() as u64,
        "Code signature must end the file"
    );

    ensure!(
        linkedit.fileoff.get(e) + linkedit.filesize.get(e) == end,
        "__LINKEDIT file size does not reflect final metadata sizes"
    );

    ensure!(
        linkedit.vmsize.get(e) == linkedit.filesize.get(e),
        "__LINKEDIT memory size does not reflect final metadata sizes"
    );

    Ok(())
}

fn verify_macho_dylib(
    obj: &object::File,
    bytes: &[u8],
    expected: Option<&ExpectedDylib>,
) -> Result {
    use object::macho;
    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    let e = file.endianness();
    let header = file.macho_header();

    if header.filetype.get(e) != macho::MH_DYLIB {
        ensure!(expected.is_none(), "ExpectIdDylib requires MH_DYLIB output");
        return Ok(());
    }

    ensure!(
        !header.flags.get(e).contains(macho::MH_PIE),
        "Dylib has MH_PIE set"
    );

    let mut commands = file.macho_load_commands()?;
    let mut identity = None;
    let mut signature = None;

    while let Some(command) = commands.next()? {
        ensure!(
            !matches!(command.cmd(), macho::LC_MAIN | macho::LC_LOAD_DYLINKER),
            "Dylib contains an executable-only load command"
        );

        match command.variant()? {
            LoadCommandVariant::IdDylib(dylib) => {
                ensure!(
                    identity
                        .replace(command.string(e, dylib.dylib.name)?)
                        .is_none(),
                    "Duplicate LC_ID_DYLIB"
                );

                if let Some(expected) = expected {
                    expected.verify_versions(
                        "LC_ID_DYLIB",
                        dylib.dylib.current_version.get(e),
                        dylib.dylib.compatibility_version.get(e),
                    )?;
                }
            }
            LoadCommandVariant::Segment64(segment, _) => {
                ensure!(segment.name() != b"__PAGEZERO", "Dylib contains __PAGEZERO");
                if segment.name() == b"__TEXT" {
                    ensure!(
                        segment.vmaddr.get(e) == 0,
                        "Dylib __TEXT must start at zero"
                    );
                }
            }
            LoadCommandVariant::LinkeditData(data) if command.cmd() == LC_CODE_SIGNATURE => {
                signature = Some(data);
            }
            _ => {}
        }
    }

    let name = identity.context("Missing LC_ID_DYLIB")?;

    ensure!(!name.is_empty(), "Empty dylib install name");

    if let Some(expected) = expected {
        ensure!(
            name == expected.name.as_bytes(),
            "Unexpected dylib install name: {}",
            String::from_utf8_lossy(name)
        );
    }

    let signature = signature
        .context("Missing dylib code signature")?
        .code_signature(e, bytes)?;

    let mut blobs = signature.blobs();
    let mut checked = false;

    while let Some(blob) = blobs.next()? {
        if let Some(directory) = blob.code_directory()? {
            let exec = directory
                .exec_seg()
                .context("Missing code signature executable segment fields")?;

            ensure!(
                !exec
                    .exec_seg_flags
                    .get(object::BigEndian)
                    .contains(macho::CS_EXECSEG_MAIN_BINARY),
                "Dylib signature marks a main executable"
            );

            checked = true;
        }
    }

    ensure!(checked, "Missing code directory");
    Ok(())
}

fn verify_macho_zerofill_offsets(obj: &object::File) -> Result {
    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    for section in file.sections() {
        // Use raw header because file_range() returns None for zero-fill sections regardless of
        // their offset field.
        let header = section.macho_section();
        if matches!(
            header.flags.get(file.endianness()).typ(),
            object::macho::S_ZEROFILL
                | object::macho::S_GB_ZEROFILL
                | object::macho::S_THREAD_LOCAL_ZEROFILL
        ) {
            let offset = header.offset.get(file.endianness());
            ensure!(
                offset == 0,
                "Mach-O zero-fill section `{}` must have file offset zero, got {offset:#x}",
                section.name()?,
            );
        }
    }

    Ok(())
}

fn verify_macho_tlv_template_layout(obj: &object::File) -> Result {
    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    const MACHO64_POINTER_ALIGNMENT: u64 = 8;

    let mut sections = Vec::new();
    for section in obj.sections() {
        let object::SectionFlags::MachO { flags, .. } = section.flags() else {
            bail!("Expected Mach-O section flags");
        };

        sections.push((
            section.name()?,
            flags.typ(),
            section.align(),
            section.address(),
        ));
    }

    let descriptors = sections
        .iter()
        .copied()
        .filter(|(_, ty, _, _)| *ty == S_THREAD_LOCAL_VARIABLES)
        .collect_vec();

    ensure!(
        file.macho_header()
            .flags
            .get(file.endianness())
            .contains(MH_HAS_TLV_DESCRIPTORS)
            != descriptors.is_empty(),
        "MH_HAS_TLV_DESCRIPTORS must be set in Mach-O header flag for S_THREAD_LOCAL_VARIABLES"
    );

    ensure!(
        descriptors
            .iter()
            .all(|(_, _, align, address)| *align >= MACHO64_POINTER_ALIGNMENT
                && address.is_multiple_of(*align)),
        "Mach-O TLV descriptors must satisfy a minimum alignment of pointer size {MACHO64_POINTER_ALIGNMENT}: {}",
        descriptors
            .iter()
            .map(|(name, _, align, address)| { format!("{name} {address:#x} alignment: {align}") })
            .join(", ")
    );

    let is_tlv_template = |ty| matches!(ty, S_THREAD_LOCAL_REGULAR | S_THREAD_LOCAL_ZEROFILL);

    let (Some(start), Some(end)) = (
        sections
            .iter()
            .position(|&(_, ty, _, _)| is_tlv_template(ty)),
        sections
            .iter()
            .rposition(|&(_, ty, _, _)| is_tlv_template(ty)),
    ) else {
        return Ok(());
    };

    let template = &sections[start..=end];
    let types = template
        .iter()
        .map(|&(_, ty, _, _)| ty)
        .dedup()
        .collect_vec();
    let max_align = template
        .iter()
        .map(|(_, _, align, _)| *align)
        .max()
        .expect("Mach-O TLV template sections should have a maximum alignment");

    ensure!(
        matches!(
            types.as_slice(),
            [S_THREAD_LOCAL_REGULAR | S_THREAD_LOCAL_ZEROFILL]
                | [S_THREAD_LOCAL_REGULAR, S_THREAD_LOCAL_ZEROFILL]
        ),
        "Mach-O TLV template sections must be contiguous: {}",
        template
            .iter()
            .map(|(name, ty, _, _)| format!("{name} ({ty:?})"))
            .join(", ")
    );

    ensure!(
        template.iter().all(|(_, _, align, _)| *align == max_align),
        "Mach-O TLV template sections must use maximum alignment {max_align}: {}",
        template
            .iter()
            .map(|(name, _, align, _)| { format!("{name} alignment: {align}") })
            .join(", ")
    );

    ensure!(
        template
            .iter()
            .all(|(_, _, align, address)| address.is_multiple_of(*align)),
        "Mach-O TLV template section addresses must satisfy their maximum alignment: {}",
        template
            .iter()
            .map(|(name, _, align, address)| { format!("{name} {address:#x} alignment: {align}") })
            .join(", ")
    );

    Ok(())
}

fn verify_macho_tlv_descriptor_bindings(obj: &object::File, bytes: &[u8]) -> Result {
    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    const DESCRIPTOR_SIZE: u64 = 24;
    let mut pending = HashSet::new();
    for section in obj.sections() {
        if !matches!(section.flags(), object::SectionFlags::MachO { flags, .. }
            if flags.typ() == S_THREAD_LOCAL_VARIABLES)
        {
            continue;
        }

        ensure!(
            section.size().is_multiple_of(DESCRIPTOR_SIZE),
            "Invalid TLV descriptor section size for `{}`: {}",
            section.name()?,
            section.size()
        );

        for offset in (0..section.size()).step_by(DESCRIPTOR_SIZE as usize) {
            pending.insert(
                section
                    .address()
                    .checked_add(offset)
                    .context("TLV descriptor thunk address overflow")?,
            );
        }
    }

    if pending.is_empty() {
        return Ok(());
    }

    let e = file.endianness();
    let mut load_commands = file.macho_load_commands()?;
    let mut segments = Vec::new();
    let mut dylibs = Vec::new();
    let mut chained_fixups = None;
    while let Some(load_command) = load_commands.next()? {
        match load_command.variant()? {
            LoadCommandVariant::Segment64(segment, _) => segments.push(segment),
            LoadCommandVariant::Dylib(dylib) => {
                dylibs.push(load_command.string(e, dylib.dylib.name)?);
            }
            LoadCommandVariant::LinkeditData(linkedit)
                if linkedit.cmd.get(e) == LC_DYLD_CHAINED_FIXUPS =>
            {
                chained_fixups = Some(linkedit.chained_fixups(e, bytes)?);
            }
            _ => {}
        }
    }

    let chained_fixups = chained_fixups.context("Missing chained fixups for TLV descriptors")?;
    let imports: Vec<_> = chained_fixups.imports(e)?.try_collect()?;
    let load_addr = segments
        .iter()
        .find(|segment| segment.name() == SEG_TEXT.as_bytes())
        .map(|segment| segment.vmaddr.get(e))
        .context("Missing __TEXT segment")?;

    // dyld overwrites these pointers during TLV setup with `__tlv_get_addr`, so let's explicitly
    // check for `__tlv_bootstrap` since execution can't verify the binds themselves.
    for chained_segment in chained_fixups.segments(e)? {
        let chained_segment = chained_segment?;
        let segment = segments
            .get(chained_segment.index() as usize)
            .context("Invalid chained fixups segment index")?;
        let segment_data = segment
            .data(e, bytes)
            .ok()
            .context("Invalid Mach-O segment data")?;
        for fixup in chained_segment.fixups(e, load_addr, segment_data) {
            let (offset, fixup) = fixup?;
            let address = segment
                .vmaddr
                .get(e)
                .checked_add(offset)
                .context("Chained fixup address overflow")?;
            if !pending.remove(&address) {
                continue;
            }
            let Fixup::Bind(bind) = fixup else {
                bail!("Expected TLV descriptor thunk bind at {address:#x}");
            };
            let import = imports
                .get(bind.ordinal as usize)
                .context("Invalid TLV descriptor thunk import ordinal")?;
            let dylib = import
                .dylib
                .index()
                .and_then(|ordinal| dylibs.get(ordinal as usize - 1))
                .context("Invalid TLV descriptor thunk library ordinal")?;
            let addend = import.addend.checked_add(i64::from(bind.addend));
            ensure!(
                import.name == b"__tlv_bootstrap"
                    && *dylib == b"/usr/lib/libSystem.B.dylib"
                    && addend == Some(0),
                "Expected __tlv_bootstrap from libSystem with zero addend at {address:#x}"
            );
        }
    }

    if let Some(address) = pending.iter().min() {
        bail!("Missing TLV descriptor thunk bind at {address:#x}");
    }
    Ok(())
}

fn verify_chained_fixups_segment_offsets(obj: &object::File, bytes: &[u8]) -> Result {
    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    let e = file.endianness();
    let mut load_commands = file.macho_load_commands()?;
    let mut segments = Vec::new();
    let mut chained_fixups = None;

    while let Some(load_command) = load_commands.next()? {
        match load_command.variant()? {
            LoadCommandVariant::Segment64(segment, _) => {
                segments.push(segment);
            }
            LoadCommandVariant::LinkeditData(linkedit)
                if linkedit.cmd.get(e) == LC_DYLD_CHAINED_FIXUPS =>
            {
                chained_fixups = Some(linkedit);
            }
            _ => {}
        }
    }

    let Some(chained_fixups) = chained_fixups else {
        return Ok(());
    };

    let load_addr = segments
        .iter()
        .find(|segment| segment.name() == SEG_TEXT.as_bytes())
        .map(|segment| segment.vmaddr.get(e))
        .context("Missing __TEXT segment")?;

    let dataoff = usize::try_from(chained_fixups.dataoff.get(e))?;
    let datasize = usize::try_from(chained_fixups.datasize.get(e))?;
    let dataend = dataoff
        .checked_add(datasize)
        .context("Chained fixups data range overflow")?;
    let blob = bytes
        .get(dataoff..dataend)
        .context("Invalid chained fixups data range")?;

    let starts_offset = usize::try_from(u32::from_le_bytes(blob[4..8].try_into()?))?;
    let starts_in_image = blob
        .get(starts_offset..)
        .context("Invalid chained fixups starts_offset")?;
    let seg_count = usize::try_from(u32::from_le_bytes(starts_in_image[..4].try_into()?))?;
    ensure!(
        seg_count == segments.len(),
        "Chained fixups segment count does not match load commands"
    );
    let seg_info_offsets = &starts_in_image[4..];

    for (i, offset_bytes) in seg_info_offsets
        .as_chunks::<4>()
        .0
        .iter()
        .take(seg_count)
        .enumerate()
    {
        let seg_info_offset = usize::try_from(u32::from_le_bytes(*offset_bytes))?;
        if seg_info_offset == 0 {
            continue;
        }

        let starts_in_segment = starts_in_image
            .get(seg_info_offset..)
            .context("Invalid chained fixups seg_info_offset")?;
        let segment_offset = u64::from_le_bytes(starts_in_segment[8..16].try_into()?);
        let expected_segment_offset = segments[i]
            .vmaddr
            .get(e)
            .checked_sub(load_addr)
            .context("Chained fixups segment address is before __TEXT")?;

        ensure!(
            segment_offset == expected_segment_offset,
            "Chained fixups segment {i} has segment_offset {segment_offset:#x}, \
            expected offset {expected_segment_offset:#x}"
        );
    }

    Ok(())
}

fn verify_uuid(obj: &object::File, bytes: &[u8]) -> Result {
    const CS_HASH_SIZE: usize = 32;

    let object::File::MachO64(file) = obj else {
        return Ok(());
    };

    let e = file.endianness();
    let mut load_commands = file.macho_load_commands()?;
    let mut code_signature = None;
    let mut uuid = None;

    while let Some(load_command) = load_commands.next()? {
        match load_command.variant()? {
            LoadCommandVariant::LinkeditData(linkedit)
                if linkedit.cmd.get(e) == LC_CODE_SIGNATURE =>
            {
                code_signature = Some(linkedit);
            }
            LoadCommandVariant::Uuid(uuid_cmd) => {
                uuid = Some(uuid_cmd);
            }
            _ => {}
        }
    }

    let code_signature = code_signature.context("Missing LC_CODE_SIGNATURE")?;
    let uuid = uuid.context("Missing LC_UUID")?;

    let uuid_size = uuid.uuid.len();
    let uuid_start = bytes
        .element_offset(&uuid.uuid[0])
        .context("Invalid UUID offset")?;
    let uuid_end = uuid_start
        .checked_add(uuid_size)
        .context("Invalid UUID size")?;

    let code_signature_offset = usize::try_from(code_signature.dataoff.get(e))?;
    let code_signature_end = code_signature_offset
        .checked_add(usize::try_from(code_signature.datasize.get(e))?)
        .context("Invalid code signature size")?;
    let code_signature_data = bytes
        .get(code_signature_offset..code_signature_end)
        .context("Invalid code signature range")?;

    let parsed_signature = code_signature.code_signature(e, bytes)?;
    ensure!(
        parsed_signature.header().length.get(object::BigEndian) as usize
            == code_signature_data.len(),
        "Code signature length differs from its allocation"
    );

    let mut signature_layout = None;
    for blob in parsed_signature.blobs() {
        if let Some(directory) = blob?.code_directory()? {
            let header = directory.header();
            ensure!(
                matches!(header.page_size, 12 | 14),
                "Unsupported code signature page size"
            );
            let block_size = 1usize << header.page_size;
            let hashes_size = code_signature_offset
                .div_ceil(block_size)
                .checked_mul(CS_HASH_SIZE)
                .context("Invalid code signature hashes size")?;
            ensure!(
                header.n_code_slots.get(object::BigEndian) as usize
                    == code_signature_offset.div_ceil(block_size),
                "Code signature page count does not match its final offset"
            );
            ensure!(
                directory.code_limit() == code_signature_offset as u64,
                "Code signature limit does not match its final offset"
            );
            ensure!(
                header.hash_offset.get(object::BigEndian) as usize + hashes_size
                    == header.length.get(object::BigEndian) as usize,
                "Code directory size does not match its page count"
            );
            signature_layout = Some((block_size, hashes_size));
        }
    }
    let (block_size, hashes_size) = signature_layout.context("Missing code directory")?;

    let hashes_start = code_signature_data
        .len()
        .checked_sub(hashes_size)
        .context("Invalid code signature hashes range")?;
    let signed_data = bytes
        .get(..code_signature_offset)
        .context("Invalid code signature offset")?;
    let final_hashes = signed_data
        .chunks(block_size)
        .flat_map(Sha256::digest)
        .collect_vec();
    ensure!(
        code_signature_data[hashes_start..] == final_hashes,
        "Code signature hashes do not match final signed data"
    );

    // Our UUID hash includes the entire signature, with page hashes for a zeroed LC_UUID.
    let mut zero_uuid_data = signed_data.to_vec();
    zero_uuid_data
        .get_mut(uuid_start..uuid_end)
        .context("UUID range overlaps code signature")?
        .fill(0);
    let zero_uuid_hashes = zero_uuid_data
        .chunks(block_size)
        .flat_map(Sha256::digest)
        .collect_vec();
    let mut zero_uuid_signature = code_signature_data.to_vec();
    zero_uuid_signature[hashes_start..].copy_from_slice(&zero_uuid_hashes);
    let expected_hash = blake3::hash(&zero_uuid_signature);

    let mut expected_uuid = [0; _];
    expected_uuid.copy_from_slice(&expected_hash.as_bytes()[..uuid_size]);
    expected_uuid[6] = (expected_uuid[6] & 0x0f) | 0x30;
    expected_uuid[8] = (expected_uuid[8] & 0x3f) | 0x80;

    ensure!(
        uuid.uuid == expected_uuid,
        "LC_UUID does not match expected hash"
    );
    Ok(())
}

#[allow(clippy::wildcard_imports)]
fn dynamic_tag_name(
    tag: object::elf::DynamicTag,
    architecture: object::Architecture,
) -> Option<&'static str> {
    use object::elf::*;
    Some(match tag {
        DT_NULL => "DT_NULL",
        DT_NEEDED => "DT_NEEDED",
        DT_PLTRELSZ => "DT_PLTRELSZ",
        DT_PLTGOT => "DT_PLTGOT",
        DT_HASH => "DT_HASH",
        DT_STRTAB => "DT_STRTAB",
        DT_SYMTAB => "DT_SYMTAB",
        DT_RELA => "DT_RELA",
        DT_RELASZ => "DT_RELASZ",
        DT_RELAENT => "DT_RELAENT",
        DT_RELR => "DT_RELR",
        DT_RELRSZ => "DT_RELRSZ",
        DT_RELRENT => "DT_RELRENT",
        DT_ANDROID_RELR => "DT_ANDROID_RELR",
        DT_ANDROID_RELRSZ => "DT_ANDROID_RELRSZ",
        DT_ANDROID_RELRENT => "DT_ANDROID_RELRENT",
        DT_STRSZ => "DT_STRSZ",
        DT_SYMENT => "DT_SYMENT",
        DT_INIT => "DT_INIT",
        DT_FINI => "DT_FINI",
        DT_SONAME => "DT_SONAME",
        DT_RPATH => "DT_RPATH",
        DT_SYMBOLIC => "DT_SYMBOLIC",
        DT_REL => "DT_REL",
        DT_RELSZ => "DT_RELSZ",
        DT_RELENT => "DT_RELENT",
        DT_PLTREL => "DT_PLTREL",
        DT_DEBUG => "DT_DEBUG",
        DT_TEXTREL => "DT_TEXTREL",
        DT_JMPREL => "DT_JMPREL",
        DT_BIND_NOW => "DT_BIND_NOW",
        DT_INIT_ARRAY => "DT_INIT_ARRAY",
        DT_FINI_ARRAY => "DT_FINI_ARRAY",
        DT_INIT_ARRAYSZ => "DT_INIT_ARRAYSZ",
        DT_FINI_ARRAYSZ => "DT_FINI_ARRAYSZ",
        DT_RUNPATH => "DT_RUNPATH",
        DT_FLAGS => "DT_FLAGS",
        DT_PREINIT_ARRAY => "DT_PREINIT_ARRAY",
        DT_PREINIT_ARRAYSZ => "DT_PREINIT_ARRAYSZ",
        DT_FLAGS_1 => "DT_FLAGS_1",
        DT_GNU_FLAGS_1 => "DT_GNU_FLAGS_1",
        DT_GNU_HASH => "DT_GNU_HASH",
        // TODO: Use the constants from `object` once available.
        DynamicTag(0x70000000) if architecture == object::Architecture::X86_64 => "DT_X86_64_PLT",
        DynamicTag(0x70000001) if architecture == object::Architecture::X86_64 => "DT_X86_64_PLTSZ",
        DynamicTag(0x70000003) if architecture == object::Architecture::X86_64 => {
            "DT_X86_64_PLTENT"
        }
        DT_AARCH64_BTI_PLT if architecture == object::Architecture::Aarch64 => "DT_AARCH64_BTI_PLT",
        DT_RELACOUNT => "DT_RELACOUNT",
        DT_RELCOUNT => "DT_RELCOUNT",
        DT_VERSYM => "DT_VERSYM",
        DT_VERDEF => "DT_VERDEF",
        DT_VERDEFNUM => "DT_VERDEFNUM",
        DT_VERNEED => "DT_VERNEED",
        DT_VERNEEDNUM => "DT_VERNEEDNUM",
        _ => return None,
    })
}

fn lookup_line_for_symbol(obj: &object::File, sym_address: u64) -> Result<Option<u64>> {
    lookup_line_for_symbol_impl(obj, sym_address, None)
}

/// Looks up the DWARF line for a Wasm function.
///
/// For functions without a locals declaration, clang's line program starts at the first
/// instruction, which is one byte after the function body's start. So accept the first row at or
/// after the function address rather than requiring an exact match.
fn lookup_line_for_wasm_symbol(
    obj: &object::File,
    sym_address: u64,
    sym_size: u64,
) -> Result<Option<u64>> {
    lookup_line_for_symbol_impl(obj, sym_address, Some(sym_size))
}

fn lookup_line_for_symbol_impl(
    obj: &object::File,
    sym_address: u64,
    wasm_symbol_size: Option<u64>,
) -> Result<Option<u64>> {
    let load_section = |id: gimli::SectionId| -> Result<std::borrow::Cow<[u8]>> {
        match obj.section_by_name(id.name()) {
            Some(section) => section
                .uncompressed_data()
                .map_err(|e| libwild::error::Error::from(format!("Failed to read section: {e}"))),
            None => Ok(std::borrow::Cow::Borrowed(&[])),
        }
    };

    let dwarf_sections = gimli::DwarfSections::load(&load_section)?;

    let borrow_section: &dyn for<'a> Fn(
        &'a std::borrow::Cow<[u8]>,
    ) -> gimli::EndianSlice<'a, gimli::LittleEndian> =
        &|section| gimli::EndianSlice::new(section, gimli::LittleEndian);

    let dwarf = dwarf_sections.borrow(borrow_section);

    let mut iter = dwarf.units();
    while let Some(header) = iter.next()? {
        let unit = dwarf.unit(header)?;
        let Some(program) = unit.line_program.clone() else {
            continue;
        };

        let mut rows = program.rows();
        while let Some((_header, row)) = rows.next_row()? {
            if row.address() > sym_address {
                let row_is_in_symbol = wasm_symbol_size
                    .is_some_and(|size| row.address() < sym_address.saturating_add(size));
                if row_is_in_symbol && !row.end_sequence() {
                    return Ok(row.line().map(|l| l.get()));
                }
                break;
            }
            if row.address() == sym_address && !row.end_sequence() {
                return Ok(row.line().map(|l| l.get()));
            }
        }
    }

    Ok(None)
}

fn verify_symbol_assertions<'a, I>(
    obj: &object::File,
    assertions: &[ExpectedSymtabEntry],
    symbols: I,
    context_name: &str,
) -> Result
where
    I: Iterator,
    I::Item: object::ObjectSymbol<'a>,
{
    if assertions.is_empty() {
        return Ok(());
    }

    let mut missing = assertions
        .iter()
        .map(|exp| (exp.name.as_str(), exp))
        .collect::<HashMap<_, _>>();

    let mut source_file = String::new();

    for sym in symbols {
        let Ok(name) = sym.name() else {
            continue;
        };

        if sym.kind() == object::SymbolKind::File {
            source_file = name.to_owned();
        }

        let exp = missing.remove(name);

        let Some(exp) = exp else {
            continue;
        };

        if let Some(expected) = &exp.assertions.source_file {
            ensure!(
                &source_file == expected,
                "Expected symbol `{name}` to have source file `{expected}`, got `{source_file}`"
            );
        }

        let address = symbol_address(obj, &sym)?;

        if let Some(exp_name) = exp.assertions.section_name.as_ref() {
            match sym.section() {
                object::SymbolSection::Section(index) => {
                    let section = obj.section_by_index(index)?;
                    let section_name = section.name()?;

                    if section_name != exp_name {
                        bail!(
                            "Expected symbol `{}` to be in section `{exp_name}`, \
                                but it was in `{section_name}`",
                            exp.name
                        );
                    }

                    if let Some(expected_segment_name) = exp.assertions.segment_name.as_deref() {
                        let segment_name = section.segment_name()?;
                        if segment_name != Some(expected_segment_name) {
                            let segment_name = segment_name.unwrap_or("<none>");
                            bail!(
                                "Expected symbol `{}` to be in segment `{expected_segment_name}`, \
                                 but it was in `{segment_name}`",
                                exp.name
                            );
                        }
                    }

                    if let Some(expected_offset) = exp.assertions.section_offset {
                        let actual_offset = address.wrapping_sub(section.address());
                        if expected_offset != actual_offset {
                            bail!(
                                "Expected symbol `{}` to be at offset {expected_offset} \
                                    in section `{exp_name}`, but it was actually at offset {}",
                                exp.name,
                                actual_offset as i64
                            );
                        }
                    }
                }
                other => bail!(
                    "Expected symbol `{}` to be in section `{exp_name}`, \
                     but it was {other:?}",
                    exp.name
                ),
            }
        }

        if let Some(expected_is_abs) = exp.assertions.is_abs {
            let section = sym.section();
            let is_abs = section == object::SymbolSection::Absolute;

            ensure!(
                is_abs == expected_is_abs,
                "Expected symbol `{}` to have is_abs={expected_is_abs}, but it was {section:?}",
                exp.name
            );
        }

        if let Some(expected_is_common) = exp.assertions.is_common {
            let section = sym.section();
            let is_common = section == object::SymbolSection::Common;

            ensure!(
                is_common == expected_is_common,
                "Expected symbol `{}` to have is_common={expected_is_common}, \
                 but it was {section:?}",
                exp.name
            );
        }

        if let Some(expected_alignment) = exp.assertions.alignment {
            if sym.section() == object::SymbolSection::Common {
                let actual_alignment = common_symbol_alignment(obj, &sym)?;
                if actual_alignment != expected_alignment {
                    bail!(
                        "Expected COMMON symbol `{}` to have alignment {expected_alignment:#x}, \
                         but its alignment was {actual_alignment:#x}",
                        exp.name
                    );
                }
            } else {
                let addr = address;
                if !addr.is_multiple_of(expected_alignment) {
                    bail!(
                        "Expected symbol `{}` to have address aligned to {expected_alignment:#x}, \
                         but its address was {addr:#x}",
                        exp.name
                    );
                }
            }
        }

        // Check assertions not related to sections.
        if let Some(mut expected_address) = exp.assertions.absolute_address {
            if !obj.is_64() {
                expected_address &= u64::from(u32::MAX);
            }
            let actual_address = address;
            if expected_address != actual_address {
                bail!(
                    "Expected symbol `{}` to have address {expected_address:#x}, \
                                but it actually had address {actual_address:#x}",
                    exp.name
                );
            }
        }

        if let Some(expected_size) = exp.assertions.size {
            let actual_size = sym.size();
            if expected_size != actual_size {
                bail!(
                    "Expected symbol `{}` to have size {expected_size}, \
                                but it actually had size {actual_size}",
                    exp.name
                );
            }
        }

        if let Some(expected_binding) = exp.assertions.binding.as_deref() {
            if !matches!(expected_binding, "local" | "global" | "weak") {
                bail!(
                    "Invalid binding value `{expected_binding}` for symbol `{}`. \
                     Must be one of: local, global, weak",
                    exp.name
                );
            }
            let actual_binding = if sym.is_weak() {
                "weak"
            } else if sym.is_global() {
                "global"
            } else {
                "local"
            };
            if expected_binding != actual_binding {
                bail!(
                    "Expected symbol `{}` to have binding `{expected_binding}`, \
                     but it actually had binding `{actual_binding}`",
                    exp.name
                );
            }
        }

        if let Some(expected_type) = exp.assertions.symbol_type.as_deref() {
            let expected_type_value = match expected_type {
                "notype" => object::elf::STT_NOTYPE,
                "object" => object::elf::STT_OBJECT,
                "func" => object::elf::STT_FUNC,
                "section" => object::elf::STT_SECTION,
                "file" => object::elf::STT_FILE,
                "common" => object::elf::STT_COMMON,
                "tls" => object::elf::STT_TLS,
                "ifunc" => object::elf::STT_GNU_IFUNC,
                _ => bail!(
                    "Invalid type value `{expected_type}` for symbol `{}`. Must be one of: \
                     notype, object, func, section, file, common, tls, ifunc",
                    exp.name
                ),
            };

            let object::SymbolFlags::Elf { st_info, .. } = sym.flags() else {
                bail!(
                    "Cannot assert ELF symbol type `{expected_type}` for non-ELF symbol `{}`",
                    exp.name
                );
            };

            let actual_type = st_info.st_type();
            if actual_type != expected_type_value {
                bail!(
                    "Expected symbol `{}` to have type `{expected_type}`, but it actually had \
                     type `{actual_type:?}`",
                    exp.name
                );
            }
        }

        if let Some(expected_line) = exp.assertions.line {
            let actual_line = lookup_line_for_symbol(obj, address)
                .with_context(|| format!("Error reading line info for `{name}` (0x{address:x})"))?
                .with_context(|| format!("Missing line info for `{name}` (0x{address:x})"))?;

            if actual_line != expected_line {
                bail!(
                    "Expected symbol `{name}` to be on line {expected_line}, \
                     but it was on line {actual_line}"
                );
            }
        }
    }

    let missing = missing.into_keys().collect_vec();
    if !missing.is_empty() {
        bail!(
            "Missing expected symbol(s) in {context_name}: {}",
            missing.join(", ")
        );
    }

    Ok(())
}

fn symbol_address<'data>(
    obj: &object::File,
    sym: &impl object::ObjectSymbol<'data>,
) -> Result<u64> {
    Ok(match (obj, sym.section()) {
        // `object`'s COFF address accessor returns zero for symbols without a section.
        (object::File::Pe64(pe), object::SymbolSection::Absolute) => u64::from(
            pe.symbol_by_index(sym.index())?
                .coff_symbol()
                .value
                .get(LittleEndian),
        ),
        _ => sym.address(),
    })
}

/// ELF stores a COMMON symbol's alignment as its value, which `object` doesn't expose.
fn common_symbol_alignment<'data>(
    obj: &object::File,
    sym: &impl object::ObjectSymbol<'data>,
) -> Result<u64> {
    use object::read::elf::Sym as _;

    Ok(match obj {
        object::File::Elf32(elf) => elf
            .symbol_by_index(sym.index())?
            .elf_symbol()
            .st_value(elf.endian())
            .into(),
        object::File::Elf64(elf) => elf
            .symbol_by_index(sym.index())?
            .elf_symbol()
            .st_value(elf.endian()),
        _ => bail!("Checking the alignment of a COMMON symbol is only supported for ELF"),
    })
}

/// Returns whether the supplied object indicates that it was linked with wild.
fn was_linked_with_wild<'data>(obj: &impl object::Object<'data>) -> bool {
    let Ok(actual_comments) = read_comments(obj) else {
        return false;
    };
    actual_comments
        .iter()
        .any(|comment| comment.starts_with("Linker: Wild "))
}

fn read_comments<'data>(
    obj: &impl object::Object<'data>,
) -> Result<Vec<std::borrow::Cow<'data, str>>> {
    let Some(comment_section) = obj.section_by_name(".comment") else {
        if obj.kind() == ObjectKind::Relocatable {
            return Ok(vec![]);
        } else {
            bail!("Missing .comment section");
        }
    };
    let data = comment_section.data()?;
    Ok(data
        .split(|b| *b == 0)
        .map(|c| String::from_utf8_lossy(c))
        .filter(|c| !c.is_empty())
        .collect())
}

impl LinkerDriver {
    fn parse(arg: &str) -> Result<LinkerDriver> {
        match arg {
            "gcc" => Ok(LinkerDriver::Compiler(Compiler::Gcc(CLanguage::C))),
            "g++" => Ok(LinkerDriver::Compiler(Compiler::Gcc(CLanguage::Cpp))),
            "clang" => Ok(LinkerDriver::Compiler(Compiler::Clang(CLanguage::C))),
            "clang++" => Ok(LinkerDriver::Compiler(Compiler::Clang(CLanguage::Cpp))),
            "" | "none" => Ok(LinkerDriver::Direct(Default::default())),
            other => bail!("Unsupported linker driver `{other}`"),
        }
    }

    fn direct_mut(&mut self) -> Result<&mut DirectConfig> {
        match self {
            LinkerDriver::Compiler(_) => {
                bail!("Config option is incompatible with LinkerDriver::Compiler")
            }
            LinkerDriver::Direct(direct_config) => Ok(direct_config),
        }
    }
}

impl Compiler {
    fn name(&self) -> &str {
        match self {
            Compiler::Gcc(CLanguage::C) => "gcc",
            Compiler::Gcc(CLanguage::Cpp) => "g++",
            Compiler::Clang(CLanguage::C) => "clang",
            Compiler::Clang(CLanguage::Cpp) => "clang++",
        }
    }

    fn c_language(self) -> CLanguage {
        match self {
            Compiler::Gcc(lang) | Compiler::Clang(lang) => lang,
        }
    }
}

impl Display for LinkCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let build_features = match self.config.platform {
            PlatformKind::MachO => "--features macho",
            PlatformKind::MinGW => "--features coff",
            PlatformKind::Wasm => "--features wasm",
            PlatformKind::Elf => "",
        };

        if let Some(save_dir) = self.opt_save_dir.as_ref()
            && save_dir.exists()
            && self.linker == Linker::Wild
        {
            write!(
                f,
                "WILD_WRITE_LAYOUT=1 WILD_WRITE_TRACE=1 OUT={} \
                    {}/run-with cargo run {build_features} --bin wild -- --",
                self.output_path.display(),
                save_dir.display()
            )?;
            return Ok(());
        }

        for sub in &self.input_commands {
            writeln!(f, "{sub}")?;
        }

        // A bit of indentation makes it easier to see the start of the command, especially when it
        // wraps over several lines and there are multiple commands.
        write!(f, "        ")?;

        for (key, value) in self.command.get_envs() {
            write!(
                f,
                "{}={} ",
                key.to_str().unwrap_or("??"),
                value.and_then(|value| value.to_str()).unwrap_or_default(),
            )?;
        }

        let mut command_str = self.command.get_program().to_string_lossy();

        let mut args = self
            .command
            .get_args()
            .map(|a| a.to_string_lossy())
            .collect_vec();

        if command_str == "bash" {
            command_str = args.remove(0);
        }

        match (self.invocation_mode, &self.linker) {
            (LinkerInvocationMode::Cc, Linker::Wild) => {
                write!(
                    f,
                    "cargo build {build_features}; {} {}",
                    command_str,
                    args.join(" ")
                )
            }
            (LinkerInvocationMode::Direct, Linker::Wild) => {
                write!(
                    f,
                    "cargo run {build_features} --bin wild -- {}",
                    args.join(" ")
                )
            }
            (LinkerInvocationMode::Script, Linker::Wild) => {
                // The first argument is the linker, which we're replacing with `cargo run --`.
                args.remove(0);

                write!(
                    f,
                    "{} cargo run {build_features} --bin wild -- -- {}",
                    command_str,
                    args.join(" ")
                )
            }
            _ => {
                write!(f, "{} {}", command_str, args.join(" "))
            }
        }
    }
}

impl Display for ProgramInputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Display::fmt(&self.name(), f)
    }
}

impl Display for Linker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Linker::Wild => Display::fmt(&"wild", f),
            Linker::ThirdParty(info) => Display::fmt(info.name, f),
        }
    }
}

impl Display for InputType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InputType::Object => write!(f, "object"),
            InputType::Relocatable => write!(f, "relocatable"),
            InputType::Archive => write!(f, "archive"),
            InputType::ThinArchive => write!(f, "thin archive"),
            InputType::BsdArchive => write!(f, "bsd archive"),
            InputType::SharedObject => write!(f, "shared"),
            InputType::LinkerScript => write!(f, "linker script"),
            InputType::AugmentLinkerScript => write!(f, "augment linker script"),
            InputType::FatArchive => write!(f, "fat archive"),
            InputType::FatArchive64 => write!(f, "fat archive 64"),
            InputType::FatObject => write!(f, "fat object"),
            InputType::FatObject64 => write!(f, "fat object 64"),
            InputType::FatDylib => write!(f, "fat dylib"),
            InputType::FatDylib64 => write!(f, "fat dylib 64"),
        }
    }
}

impl Display for ThirdPartyLinker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Display::fmt(self.name, f)
    }
}

fn clone_command(command: &Command) -> Command {
    let mut out = Command::new(command.get_program());
    out.args(command.get_args());
    for (k, v) in command.get_envs() {
        if let Some(v) = v {
            out.env(k, v);
        } else {
            out.env_remove(k);
        }
    }
    if let Some(dir) = command.get_current_dir() {
        out.current_dir(dir);
    }

    out
}

impl Clone for LinkCommand {
    fn clone(&self) -> Self {
        Self {
            command: clone_command(&self.command),
            input_commands: self.input_commands.clone(),
            linker: self.linker.clone(),
            invocation_mode: self.invocation_mode,
            opt_save_dir: self.opt_save_dir.clone(),
            output_path: self.output_path.clone(),
            inputs: self.inputs.clone(),
            config: self.config.clone(),
        }
    }
}

fn diff_shared_objects(config: &Config, programs: &[Program]) -> Result {
    // If we're using a single linker for all shared objects, then there's nothing to diff.
    if config.so_single_linker.is_some() {
        return Ok(());
    }

    // All our programs should have the same number of shared objects and they should be in the same
    // order. We use this to group shared objects at the corresponding index so that we can then
    // diff them.
    let mut so_groups = Vec::new();
    for program in programs {
        for (i, so) in program.shared_objects.iter().enumerate() {
            if i >= so_groups.len() {
                so_groups.push(Vec::new());
            }
            so_groups[i].push(so);
        }
    }
    for so_group in so_groups {
        let filenames = so_group.iter().map(|i| i.path.clone()).collect_vec();
        diff_files_report_command(
            config,
            filenames,
            // Shared objects should always have a command.
            so_group.last().unwrap().command.as_ref().unwrap(),
        )?;
    }
    Ok(())
}

fn diff_executables(config: &Config, programs: &[Program]) -> Result {
    let filenames = programs
        .iter()
        .map(|p| p.link_output.binary.clone())
        .collect_vec();
    diff_files_report_command(config, filenames, programs.last().unwrap())
}

fn normalise_report(report: &linker_diff::Report) -> String {
    static BUILD_DIR_REGEX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("(?<a>[` ])/.*tests/build/").unwrap());
    static ADDRESS_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new("0x[0-9a-f]{3}").unwrap());
    // Position of ^ markers depends on width of address on previous line.
    static MARKER_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new("^ *\\^+([^^]+)$").unwrap());

    let mut out = String::new();
    for line in report.to_string().lines() {
        let line_out = if line.contains("tests/build") {
            BUILD_DIR_REGEX.replace_all(line, "$a")
        } else if ADDRESS_REGEX.is_match(line) {
            // Lines containing hex addresses aren't likely to be consistent between different
            // systems.
            continue;
        } else if let Some(captures) = MARKER_REGEX.captures(line) {
            Cow::Owned(captures[1].to_owned())
        } else {
            Cow::Borrowed(line)
        };
        out.push_str(line_out.trim());
        out.push('\n');
    }
    out
}

/// Set variable to "update" to update expected outputs of snapshot tests.
const SNAPSHOT_VAR: &str = "WILD_SNAPSHOT";
const SNAPSHOT_UPDATE: &str = "update";

fn handle_snapshot(path: &Path, actual: &str) -> Result {
    let expected = std::fs::read_to_string(path).unwrap_or_default();
    if expected == actual {
        return Ok(());
    }

    let behaviour = std::env::var(SNAPSHOT_VAR).unwrap_or_default();

    match behaviour.as_str() {
        SNAPSHOT_UPDATE => {
            std::fs::write(path, actual)
                .with_context(|| format!("Failed to write `{}`", path.display()))?;
        }
        "" => {
            bail!(
                "Output changed\n{diff}\nRun with {SNAPSHOT_VAR}={SNAPSHOT_UPDATE} to update",
                diff = diff_lines(&expected, actual)
            );
        }
        other => bail!("Unsupported value {SNAPSHOT_VAR}=\"{other}\""),
    }

    Ok(())
}

fn diff_lines(expected: &str, actual: &str) -> String {
    let mut out = String::new();

    for diff in diff::lines(expected, actual) {
        match diff {
            diff::Result::Left(s) => {
                writeln!(&mut out, "-{s}").unwrap();
            }
            diff::Result::Both(a, _) => {
                writeln!(&mut out, " {a}").unwrap();
            }
            diff::Result::Right(s) => {
                writeln!(&mut out, "+{s}").unwrap();
            }
        }
    }

    out
}

fn diff_files_report_command(
    config: &Config,
    files: Vec<PathBuf>,
    command_display: &dyn Display,
) -> Result {
    if !config.should_diff || files.len() < 2 {
        return Ok(());
    }

    let diff_config = create_diff_config(config, files)?;

    diff_files(config, &diff_config).with_context(|| {
        format!(
            "Diff reported error: {command_display}\nTo revalidate:\n\
            cargo run --bin linker-diff -- {}",
            diff_config.to_arg_string()
        )
    })
}

/// Diff the supplied files. The last file should be the one that we produced.
fn diff_files(config: &Config, diff_config: &linker_diff::Config) -> Result {
    let report = produce_diff_report(diff_config)?;

    if let Some(malfunction) = config.active_malfunction.as_ref() {
        if !report.has_problems() {
            bail!("No diff reported when running with malfunction `{malfunction}`");
        }

        let path = config.test_src_dir.join(format!(
            "{config_name}.{arch}.exp",
            arch = config.arch,
            config_name = config.config_name,
        ));

        return handle_snapshot(&path, &normalise_report(&report));
    }

    if report.has_problems() {
        bail!("Validation failed.\n{report}");
    }
    Ok(())
}

fn create_diff_config(config: &Config, files: Vec<PathBuf>) -> Result<linker_diff::Config> {
    let mut diff_config = linker_diff::Config::default();
    diff_config.colour = if config.active_malfunction.is_some() {
        linker_diff::ColourMode::Never
    } else {
        linker_diff::ColourMode::Always
    };
    diff_config.wild_defaults = true;
    diff_config
        .ignore
        .extend(config.diff_ignore.iter().cloned());
    diff_config
        .ignore
        .extend(config.test_config.diff_ignore.iter().cloned());
    if config.platform == PlatformKind::Wasm
        && config
            .test_src_dir
            .join(format!("{}.wat", config.test_name))
            .exists()
    {
        // `.wat` tests pass `--export-all` to `wasm-ld` but not Wild.
        diff_config.ignore.push("wasm.export.missing.*".to_owned());
    }
    diff_config
        .equiv
        .extend(config.section_equiv.iter().cloned());
    diff_config.match_any = config.diff_match_any;
    diff_config.references = files;
    diff_config.file = diff_config
        .references
        .pop()
        .context("Tried to diff zero files")?;

    Ok(diff_config)
}

fn produce_diff_report(diff_config: &linker_diff::Config) -> Result<linker_diff::Report> {
    linker_diff::Report::from_config(diff_config.clone())
        .map_err(Error::from_anyhow)
        .with_context(|| {
            format!(
                "Report::from_config failed for the following files: {}",
                diff_config
                    .references
                    .iter()
                    .map(|f| f.to_string_lossy())
                    .join(" ")
            )
        })
}

fn setup_wild_ld_symlink() -> Result {
    let wild = wild_path();
    let wild_ld_path = wild.with_file_name("ld");
    if let Err(error) = create_symlink(wild, &wild_ld_path)
        && error.kind() != std::io::ErrorKind::AlreadyExists
    {
        Err(error).with_context(|| {
            format!(
                "Failed to symlink `{}` to `{}`",
                wild_ld_path.display(),
                wild.display()
            )
        })?;
    }
    Ok(())
}

#[cfg(unix)]
fn create_symlink(target: &Path, dest_path: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, dest_path)
}

#[cfg(windows)]
fn create_symlink(target: &Path, dest_path: &Path) -> std::io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, dest_path)
    } else {
        std::os::windows::fs::symlink_file(target, dest_path)
    }
}

fn find_bin(names: &[&str]) -> Result<PathBuf> {
    names
        .iter()
        .find_map(|n| which::which(n).ok())
        .with_context(|| {
            format!(
                "Failed to find any of the following on the path: {}",
                names.join(", ")
            )
        })
}

fn xcrun_path(args: &[&str]) -> core::result::Result<PathBuf, String> {
    let command = format!("xcrun {}", args.join(" "));
    let output = Command::new("xcrun")
        .args(args)
        .output()
        .map_err(|error| format!("failed to run `{command}`: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "`{command}` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|error| format!("`{command}` returned invalid UTF-8: {error}"))?;
    PathBuf::from(stdout.trim())
        .canonicalize()
        .map_err(|error| format!("failed to resolve `{}`: {error}", stdout.trim()))
}

fn macos_toolchain() -> core::result::Result<&'static (PathBuf, PathBuf), &'static str> {
    static TOOLCHAIN: OnceLock<core::result::Result<(PathBuf, PathBuf), String>> = OnceLock::new();

    TOOLCHAIN
        .get_or_init(|| {
            Ok((
                xcrun_path(&["--sdk", "macosx", "--find", "ld"])?,
                xcrun_path(&["--sdk", "macosx", "--show-sdk-path"])?,
            ))
        })
        .as_ref()
        .map_err(String::as_str)
}

fn find_cross_paths(name: &str) -> HashMap<Architecture, PathBuf> {
    [
        Architecture::AArch64,
        Architecture::RiscV64,
        Architecture::LoongArch64,
        Architecture::Ppc64,
        Architecture::RiscV32,
    ]
    .into_iter()
    .map(|arch| {
        // Use the GNU triple prefix (`powerpc64le`), not the short arch name (`ppc64le`).
        let path = PathBuf::from(format!("/usr/{}-linux-gnu/bin/{name}", arch.triple_arch()));
        if path.exists() {
            (arch, path)
        } else {
            (arch, PathBuf::from(name))
        }
    })
    .collect()
}

fn setup_symlink() {
    static INIT: Once = Once::new();

    INIT.call_once(|| {
        setup_wild_ld_symlink().unwrap();
    });
}

fn should_print_timing() -> bool {
    static VALUE: OnceLock<bool> = OnceLock::new();
    *VALUE.get_or_init(|| std::env::var("WILD_TEST_PRINT_TIMING").is_ok())
}

impl LinkerInvocationMode {
    fn format_arg(self, arg: &str) -> String {
        match self {
            LinkerInvocationMode::Direct | LinkerInvocationMode::Script => arg.to_owned(),
            LinkerInvocationMode::Cc => {
                format!("-Wl,{arg}")
            }
        }
    }
}

impl ErrorMatcher {
    fn new(pattern: &str) -> Result<Self> {
        let regex = regex::Regex::new(pattern)?;
        Ok(Self {
            regex,
            wild_only: false,
        })
    }

    fn matches(&self, stderr: &str) -> bool {
        self.regex.is_match(stderr)
    }

    fn wild_only(pattern: &str) -> Result<Self> {
        Ok(Self {
            wild_only: true,
            ..Self::new(pattern)?
        })
    }
}

impl Display for ErrorMatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.regex.as_str())
    }
}

impl PartialEq for ErrorMatcher {
    fn eq(&self, other: &Self) -> bool {
        self.regex.as_str() == other.regex.as_str()
    }
}

impl Eq for ErrorMatcher {}

fn available_linkers_for_linux() -> Result<Vec<Linker>> {
    let mut linkers = vec![Linker::ThirdParty(ThirdPartyLinker {
        // TODO: Rename to "bfd" and get rid of gcc_name.
        name: "ld",
        gcc_name: "bfd",
        path: find_bin(&["ld.bfd", "ld"])?,
        cross_paths: find_cross_paths("ld"),
        direct_args: Vec::new(),
        enabled_by_default: true,
    })];

    if let Ok(path) = find_bin(&["ld.lld"]) {
        linkers.push(Linker::ThirdParty(ThirdPartyLinker {
            name: "lld",
            gcc_name: "lld",
            path,
            cross_paths: find_cross_paths("ld.lld"),
            direct_args: Vec::new(),
            enabled_by_default: true,
        }));
    }

    // We don't need gold and mold for our tests, they're just there for the odd occasion when we're
    // curious and looking for extra data points as to how other linkers handle a particular case.
    if let Ok(path) = find_bin(&["gold"]) {
        linkers.push(Linker::ThirdParty(ThirdPartyLinker {
            name: "gold",
            gcc_name: "gold",
            path,
            cross_paths: find_cross_paths("gold"),
            direct_args: Vec::new(),
            enabled_by_default: false,
        }));
    }
    if let Ok(path) = find_bin(&["mold"]) {
        linkers.push(Linker::ThirdParty(ThirdPartyLinker {
            name: "mold",
            gcc_name: "mold",
            path,
            cross_paths: find_cross_paths("mold"),
            direct_args: Vec::new(),
            enabled_by_default: false,
        }));
    }

    linkers.push(Linker::Wild);

    Ok(linkers)
}

fn available_linkers_for_mac() -> Result<LinkerCatalog> {
    let mut linkers = Vec::new();
    let (path, _) = macos_toolchain().context("Apple linker `ld` is required for Mach-O tests")?;

    linkers.push(Linker::ThirdParty(ThirdPartyLinker {
        name: "ld",
        gcc_name: "ld",
        path: path.clone(),
        cross_paths: HashMap::new(),
        direct_args: Vec::new(),
        enabled_by_default: true,
    }));

    if let Ok(path) = find_bin(&["ld64.lld"]) {
        linkers.push(Linker::ThirdParty(ThirdPartyLinker {
            name: "lld",
            gcc_name: "lld",
            path,
            cross_paths: find_cross_paths("ld64.lld"),
            direct_args: Vec::new(),
            enabled_by_default: true,
        }));
    }

    linkers.push(Linker::Wild);

    Ok(LinkerCatalog {
        available: linkers,
        unavailable: Vec::new(),
    })
}

fn available_linkers_for_mingw() -> Result<Vec<Linker>> {
    // BFD support for Windows is *not ideal*, LLD is more sensible reference.
    let mut linkers = vec![Linker::ThirdParty(ThirdPartyLinker {
        name: "lld",
        gcc_name: "lld",
        path: find_bin(&["ld.lld"])?,
        cross_paths: find_cross_paths("ld.lld"),
        direct_args: Vec::new(),
        enabled_by_default: true,
    })];

    if let Ok(path) = find_bin(&["x86_64-w64-mingw32-ld.bfd", "x86_64-w64-mingw32-ld"]) {
        linkers.push(Linker::ThirdParty(ThirdPartyLinker {
            // TODO: Rename to "bfd" and get rid of gcc_name.
            name: "ld",
            gcc_name: "bfd",
            path,
            // cross_paths: find_cross_paths("ld"),
            cross_paths: HashMap::new(),
            direct_args: Vec::new(),
            enabled_by_default: false,
        }));
    }

    linkers.push(Linker::Wild);

    Ok(linkers)
}

fn available_linkers_for_wasm() -> Vec<Linker> {
    let mut linkers = Vec::new();

    if let Ok(path) = find_bin(&["wasm-ld"]) {
        linkers.push(Linker::ThirdParty(ThirdPartyLinker {
            name: "wasm-ld",
            gcc_name: "wasm-ld",
            path,
            cross_paths: HashMap::new(),
            direct_args: Vec::new(),
            enabled_by_default: true,
        }));
    }

    linkers.push(Linker::Wild);

    linkers
}

impl ExpectedInstructions {
    fn assemble(
        &self,
        config: &Config,
        cross_arch: Option<Architecture>,
        index: usize,
    ) -> Result<ExpectedSectionBytes> {
        let source_path = config
            .build_dir()
            .join(format!("expected-instructions-{index}.s"));

        let source = format!(".text\n{}\n", self.instructions.replace(';', "\n"));

        if std::fs::read_to_string(&source_path).ok().as_deref() != Some(&source) {
            std::fs::write(&source_path, &source)?;
        }

        let object = build_obj(
            &FilenameArgumentPair::new(&source_path, ArgumentSet::empty()),
            config,
            &Linker::Wild,
            InputType::Object,
            cross_arch,
        )?;

        let bytes = std::fs::read(&object.path)?;
        let obj = object::File::parse(bytes.as_slice())?;

        let section = obj
            .section_by_name(".text")
            .context("Expected instructions have no text section")?;

        ensure!(
            section.relocations().next().is_none(),
            "Expected instructions contain unresolved relocations; use explicit displacements or local labels"
        );

        let expected_bytes = section.data()?.to_vec();

        ensure!(
            !expected_bytes.is_empty(),
            "Expected instructions assembled to no bytes"
        );

        let end = self
            .offset
            .checked_add(expected_bytes.len())
            .context("Expected instruction range overflows")?;

        Ok(ExpectedSectionBytes {
            section_name: self.section_name.clone(),
            expected_bytes,
            match_range: Some(self.offset..end),
        })
    }
}

fn prepare_expected_instructions(config: &mut Config, cross_arch: Option<Architecture>) -> Result {
    if config.expected_instructions.is_empty() {
        return Ok(());
    }

    let assembly_config = config.config_for_deps();

    for (index, expected) in config.expected_instructions.iter().enumerate() {
        let assertion = expected
            .assemble(&assembly_config, cross_arch, index)
            .with_context(|| {
                format!(
                    "ExpectInstructions:{} {} {}",
                    expected.section_name, expected.offset, expected.instructions
                )
            })?;
        config.assertions.expected_section_bytes.push(assertion);
    }

    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct IncrementalBatch {
    name: String,
    replacements: Vec<FilenameArgumentPair>,
    expected_exit: Option<i32>,
    errors: Vec<ErrorMatcher>,
    assertions: Assertions,
}

impl IncrementalBatch {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            replacements: Vec::new(),
            expected_exit: None,
            errors: Vec::new(),
            assertions: Assertions::default(),
        }
    }
}

fn parse_incremental_directive(
    batches: &mut Vec<IncrementalBatch>,
    directive: &str,
    arg: &str,
) -> Result {
    if directive == "IncrementalBatch" {
        ensure!(!arg.is_empty(), "IncrementalBatch requires a name");

        ensure!(
            !batches.iter().any(|b| b.name == arg),
            "Duplicate incremental batch `{arg}`"
        );

        batches.push(IncrementalBatch::new(arg));
        return Ok(());
    }

    if batches.is_empty() {
        batches.push(IncrementalBatch::new("initial-update"));
    }

    let batch = batches.last_mut().unwrap();

    match directive {
        "Incremental" => {
            let (source, args) = arg.split_once(':').unwrap_or((arg, ""));
            ensure!(!source.is_empty(), "Incremental requires a source filename");

            ensure!(
                !batch
                    .replacements
                    .iter()
                    .any(|r| r.path == Path::new(source)),
                "Duplicate replacement `{source}` in batch `{}`",
                batch.name
            );

            batch.replacements.push(FilenameArgumentPair::new(
                Path::new(source),
                ArgumentSet::parse(args),
            ));
        }

        "IncrementalExpectSym" => batch
            .assertions
            .expected_symtab_entries
            .push(ExpectedSymtabEntry::parse(arg)?),
        "IncrementalNoSym" => {
            batch.assertions.no_sym.insert(arg.to_owned());
        }

        "IncrementalExpectExit" => {
            ensure!(
                batch.errors.is_empty() && batch.expected_exit.is_none(),
                "Conflicting incremental exit/error expectations"
            );

            let code: i32 = arg.parse()?;

            ensure!(
                (0..=255).contains(&code),
                "Incremental exit code must be between 0 and 255"
            );

            batch.expected_exit = Some(code);
        }

        "IncrementalExpectError" => {
            ensure!(
                batch.expected_exit.is_none(),
                "Conflicting incremental exit/error expectations"
            );

            batch.errors.push(ErrorMatcher::new(arg)?);
        }

        _ => bail!("Unknown incremental directive `{directive}`"),
    }

    Ok(())
}

fn run_incremental(
    program: &ProgramInputs,
    config: &Config,
    cross_arch: Option<Architecture>,
) -> Result {
    ensure!(
        config.platform == PlatformKind::Elf && config.arch == Architecture::X86_64,
        "Incremental directives require ELF/x86-64"
    );

    let mut link_config = config.clone();
    link_config.test_hard_links = false;

    ensure!(
        matches!(config.linker_driver, LinkerDriver::Direct(_))
            && config.driver_mode.is_none()
            && link_config.can_use_wild_in_process()
            && config.auto_add_objects
            && config.remove_sections.is_empty()
            && config.run_dyn_sym.is_none()
            && !config.test_relink_after_run
            && !config.assertions.requires_metrics(),
        "Incremental directives require a direct in-process link without other specialised link modes or layout metrics"
    );

    ensure!(
        !config.should_diff,
        "Incremental tests require DiffEnabled:false because updated layout metadata is unavailable"
    );

    ensure!(
        config
            .available_linkers
            .iter()
            .any(|l| l.is_wild() && config.is_linker_enabled(l)),
        "Incremental tests require Wild"
    );

    let plans = plan_incremental_batches(program, config)?;

    let inputs = program.build_inputs(&Linker::Wild, config, cross_arch)?;

    let shared_objects = inputs
        .iter()
        .filter(|input| input.path.extension().is_some_and(|ext| ext == "so"))
        .cloned()
        .collect::<Vec<_>>();

    let backup_dir = tempfile::tempdir_in(config.build_dir())?;
    let mut restore = RestoreInputs { files: Vec::new() };
    let mut accepted = BTreeMap::new();

    for index in plans.iter().flat_map(|plan| plan.keys()) {
        if accepted.contains_key(index) {
            continue;
        }

        let target = &inputs[*index].path;

        ensure!(
            !restore.files.iter().any(|(path, _)| path == target),
            "Multiple direct inputs use `{}`",
            target.display()
        );

        let saved = backup_dir.path().join(format!("{index}.o"));
        std::fs::copy(target, &saved)?;
        restore.files.push((target.clone(), saved.clone()));
        accepted.insert(*index, saved);
    }

    let output = Linker::Wild.output_path(program.name(), config);
    let mut args = config.linker_args.clone();
    args.args
        .extend(config.wild_extra_linker_args.args.iter().cloned());
    args.args.push("--no-fork".to_owned());

    let command = LinkCommand::new(
        &Linker::Wild,
        &inputs,
        &output,
        &args,
        config,
        cross_arch,
        true,
    )?;

    let (args, warnings) = command.parse_args(&OsFileSystem)?;
    let linker = libwild::Linker::new();
    let mut session = linker.run_incremental_with_options(&args, config.incremental_options)?;

    let mut programs = config
        .available_linkers
        .iter()
        .filter(|linker| !linker.is_wild() && config.is_linker_enabled(linker))
        .map(|linker| {
            Ok(Program {
                link_output: linker.link(program.name(), &inputs, config, cross_arch)?,
                assertions: &config.assertions,
                shared_objects: shared_objects.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;

    programs.push(Program {
        link_output: LinkOutput {
            binary: output,
            command,
            linker_used: Linker::Wild,
            messages: LinkerMessages {
                stdout: String::new(),
                stderr: warnings.lock().unwrap().clone(),
            },
        },
        assertions: &config.assertions,
        shared_objects: shared_objects.clone(),
    });

    check_programs(config, &programs, cross_arch, EXIT_SUCCESS)
        .context("Initial incremental link")?;

    let mut runner = IncrementalBatchRunner {
        program,
        config,
        cross_arch,
        inputs: &inputs,
        active_paths: inputs.iter().map(|input| input.path.clone()).collect(),
        programs,
    };

    for (batch_index, (batch, plan)) in config.incremental_batches.iter().zip(&plans).enumerate() {
        runner
            .run_batch(&mut session, batch_index, batch, plan)
            .with_context(|| format!("Incremental batch `{}`", batch.name))?;
    }

    restore.restore()?;
    Ok(())
}

fn plan_incremental_batches(
    program: &ProgramInputs,
    config: &Config,
) -> Result<Vec<BTreeMap<usize, FilenameArgumentPair>>> {
    let mut sources = vec![(
        0,
        FilenameArgumentPair::new(&program.source_file, ArgumentSet::empty()),
    )];

    let mut input_index = 1;

    for step in &config.build_steps {
        if let BuildStep::Input(dep) = step {
            ensure!(
                matches!(
                    dep.input_type,
                    InputType::Object
                        | InputType::Archive
                        | InputType::ThinArchive
                        | InputType::BsdArchive
                        | InputType::SharedObject
                ),
                "Incremental directives support object, archive and shared-library inputs only"
            );

            if dep.input_type == InputType::Object
                && dep.auto_add
                && let [file] = dep.files.as_slice()
            {
                sources.push((input_index, file.clone()));
            }

            input_index += 1;
        }
    }

    for (_, source) in &mut sources {
        source.path = config
            .source_path(source.path.to_str().context("Non-UTF-8 source")?)
            .canonicalize()?;
    }

    config
        .incremental_batches
        .iter()
        .enumerate()
        .map(|(index, batch)| {
            ensure!(
                batch.errors.is_empty() || index + 1 == config.incremental_batches.len(),
                "IncrementalExpectError must be in the final batch"
            );

            ensure!(
                !batch.replacements.is_empty(),
                "Empty incremental batch `{}`",
                batch.name
            );

            let mut plan = BTreeMap::new();

            for replacement in &batch.replacements {
                let path = config
                    .source_path(replacement.path.to_str().context("Non-UTF-8 source")?)
                    .canonicalize()?;

                let mut matches = sources.iter().filter(|(_, source)| source.path == path);

                let (index, original) = matches.next().with_context(|| {
                    format!(
                        "Incremental source `{}` is not a direct object input",
                        replacement.path.display()
                    )
                })?;

                ensure!(
                    matches.next().is_none(),
                    "Ambiguous incremental source `{}`",
                    replacement.path.display()
                );

                ensure!(
                    matches!(
                        path.extension().and_then(|e| e.to_str()),
                        Some("c" | "cc" | "s" | "S")
                    ),
                    "Incremental recompilation only supports C, C++ and assembly sources"
                );

                let mut file = original.clone();
                file.args.args.extend(replacement.args.args.iter().cloned());

                ensure!(
                    plan.insert(*index, file).is_none(),
                    "Duplicate object in batch `{}`",
                    batch.name
                );
            }

            Ok(plan)
        })
        .collect::<Result<Vec<_>>>()
}

struct IncrementalBatchRunner<'a, 'config> {
    program: &'a ProgramInputs,
    config: &'config Config,
    cross_arch: Option<Architecture>,
    inputs: &'a [LinkerInput],
    active_paths: Vec<PathBuf>,
    programs: Vec<Program<'config>>,
}

impl IncrementalBatchRunner<'_, '_> {
    fn run_batch(
        &mut self,
        session: &mut libwild::incremental::Session<'_>,
        batch_index: usize,
        batch: &IncrementalBatch,
        plan: &BTreeMap<usize, FilenameArgumentPair>,
    ) -> Result {
        let candidates =
            compile_incremental_replacements(self.config, self.cross_arch, batch_index, plan)?;
        let wild = &self.programs.last().unwrap().link_output;
        let mut original = std::fs::File::open(&wild.binary)?;
        #[cfg(unix)]
        let before = original.metadata()?;

        let hard_link = if self.config.test_hard_links {
            let directory = tempfile::tempdir_in(wild.binary.parent().unwrap())?;
            std::fs::hard_link(&wild.binary, directory.path().join("previous"))?;
            Some((directory, std::fs::read(&wild.binary)?))
        } else {
            None
        };

        for (index, path) in &candidates {
            install_replacement(path, &self.inputs[*index].path)?;
        }

        let paths = candidates
            .iter()
            .map(|(index, path)| libwild::incremental::Replacement {
                current_path: &self.active_paths[*index],
                replacement_path: path,
            })
            .collect::<Vec<_>>();

        let result = session.update(&paths);

        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;

            let after = std::fs::metadata(&wild.binary)?;

            ensure!(
                ((before.dev(), before.ino()) != (after.dev(), after.ino()))
                    == (result.is_ok() && self.config.test_hard_links),
                "Unexpected incremental output inode"
            );
        }

        if let Some((_, previous)) = &hard_link {
            let mut bytes = Vec::new();
            original.read_to_end(&mut bytes)?;

            ensure!(
                bytes == *previous,
                "Incremental update modified its hard link"
            );
        }

        if batch.errors.is_empty() {
            result?;

            for (index, path) in candidates {
                self.active_paths[index] = path;
            }

            for reference in self
                .programs
                .iter_mut()
                .filter(|p| !p.link_output.linker_used.is_wild())
            {
                reference.link_output = reference.link_output.linker_used.link(
                    self.program.name(),
                    self.inputs,
                    self.config,
                    self.cross_arch,
                )?;
            }

            for program in &self.programs {
                batch.assertions.check(&program.link_output)?;
            }

            check_programs(
                self.config,
                &self.programs,
                self.cross_arch,
                batch.expected_exit.unwrap_or(EXIT_SUCCESS),
            )?;
        } else {
            let error = result
                .err()
                .context("Incremental update unexpectedly succeeded")?
                .to_string();

            for matcher in &batch.errors {
                ensure!(
                    matcher.matches(&error),
                    "Expected error matching `{}`, got: {error}",
                    matcher.regex
                );
            }

            let error = session
                .update::<&Path>(&[])
                .expect_err("Failed update left session usable");

            ensure!(
                error.to_string().contains("session is invalid"),
                "Unexpected error from invalid session: {error:?}"
            );
        }

        Ok(())
    }
}

fn compile_incremental_replacements(
    config: &Config,
    cross_arch: Option<Architecture>,
    batch_index: usize,
    plan: &BTreeMap<usize, FilenameArgumentPair>,
) -> Result<BTreeMap<usize, PathBuf>> {
    let mut candidates = BTreeMap::new();

    for (index, file) in plan {
        let directory = config
            .build_dir()
            .join("incremental")
            .join(batch_index.to_string())
            .join(index.to_string());

        std::fs::create_dir_all(&directory)?;

        let object = build_obj_in_dir(
            file,
            &config.config_for_deps(),
            &Linker::Wild,
            InputType::Object,
            cross_arch,
            &directory,
        )?;

        candidates.insert(*index, object.path);
    }

    Ok(candidates)
}

fn install_replacement(source: &Path, target: &Path) -> Result {
    let temporary =
        tempfile::NamedTempFile::new_in(target.parent().context("Input has no parent directory")?)?;
    std::fs::copy(source, temporary.path())?;
    temporary.persist(target)?;
    Ok(())
}

struct RestoreInputs {
    files: Vec<(PathBuf, PathBuf)>,
}

impl RestoreInputs {
    fn restore(&mut self) -> Result {
        while let Some((target, saved)) = self.files.last() {
            std::fs::rename(saved, target)?;
            self.files.pop();
        }

        Ok(())
    }
}

impl Drop for RestoreInputs {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn run_with_config(
    program_inputs: &ProgramInputs,
    config: &Config,
    cross_arch: Option<Architecture>,
) -> Result {
    if !config.incremental_batches.is_empty() {
        return run_incremental(program_inputs, config, cross_arch);
    }

    let programs = config
        .available_linkers
        .iter()
        .filter(|linker| config.is_linker_enabled(linker))
        .map(|linker| {
            let start = Instant::now();
            let result = program_inputs
                .build(linker, config, cross_arch)
                .with_context(|| {
                    format!(
                        "Test failed: `{program_inputs}` \
                        with linker `{linker}` config `{}`",
                        config.config_name
                    )
                });
            let is_cache_hit = result
                .as_ref()
                .is_ok_and(|p| p.link_output.command.can_skip());
            if !is_cache_hit && should_print_timing() {
                println!(
                    "{program_inputs}-{config} with {linker} took {} ms",
                    start.elapsed().as_millis()
                );
            }
            result
        })
        .collect::<Result<Vec<_>>>()?;

    check_programs(config, &programs, cross_arch, EXIT_SUCCESS)
}

fn check_programs(
    config: &Config,
    programs: &[Program<'_>],
    cross_arch: Option<Architecture>,
    expected_exit: i32,
) -> Result {
    if config.expect_stdout.is_empty() {
        check_unexpected_linker_output(programs, "stdout", |messages| &messages.stdout)?;
    }

    if config.expect_stderr.is_empty() {
        check_unexpected_linker_output(programs, "stderr", |messages| &messages.stderr)?;
    }

    // If we expect an error, then don't try to diff or run the output.
    if config.should_error {
        return Ok(());
    }

    let start = Instant::now();

    if config.should_diff || config.should_run {
        for program in programs {
            if !program.link_output.binary.exists() {
                bail!("Linker failed to write binary. {program}");
            }
        }
    }

    for program in programs {
        program
            .assertions
            .check(&program.link_output)
            .with_context(|| format!("Output binary assertions failed. {program}"))?;
    }

    // ppc64le: full output-diff parity against the reference linker is pending (glink /
    // DT_PPC64_GLINK emission and section alignment aren't matched yet), so we validate that
    // binaries link and run, but don't byte-compare them. Drop this carve-out as parity lands.
    if config.test_config.run_all_diffs && config.arch != Architecture::Ppc64 {
        diff_shared_objects(config, programs)?;
        diff_executables(config, programs)?;
    }

    if should_print_timing() {
        println!("{config} diff took {} ms", start.elapsed().as_millis());
    }

    for program in programs {
        if config.should_run {
            // If RunDynSym is set, execute our binary by loading it dynamically and calling the
            // configured function.
            if let Some(func) = config.run_dyn_sym.as_ref() {
                // Wasm: `run` already passes `--invoke` to wasmtime.
                if config.platform == PlatformKind::Wasm {
                    program
                        .link_output
                        .run_with_exit(cross_arch, expected_exit)
                        .with_context(|| format!("Failed to run program. {program}"))?;
                } else if cross_arch.is_none() && !is_musl_used() {
                    // As we are loading the library directly into our process, our binary cannot be
                    // cross compiled. Also, if we are on a musl libc system, we cannot
                    // use dlopen() as the integration test is a statically linked binary.
                    // In those cases test execution is skipped.

                    // TODO: To support those other cases: a small "wrapper executable" can be cross
                    // compiled and dynamically linked to load the shared library instead.
                    program
                        .link_output
                        .run_as_dynlib(func)
                        .with_context(|| format!("Failed to load shared library. {program}"))?;
                }
            } else {
                program
                    .link_output
                    .run_with_exit(cross_arch, expected_exit)
                    .with_context(|| format!("Failed to run program. {program}"))?;
            }
        } else if config.run_dyn_sym.is_some() {
            // RunEnabled is false but RunDynSym is set.
            // That is definitely not intended, so just bail.
            bail!("RunDynSym is set but RunEnabled:false. {program}");
        }
    }

    Ok(())
}

/// Checks that if wild has output, that it exactly matches at least one of the reference linkers.
fn check_unexpected_linker_output(
    programs: &[Program<'_>],
    output_name: &str,
    output: impl Copy + Fn(&LinkerMessages) -> &str,
) -> Result {
    check_unexpected_intermediate_output(programs, output_name, output)?;

    let wild = programs.last().unwrap();

    let wild_out = output(&wild.link_output.messages);

    if wild_out.is_empty() {
        return Ok(());
    }

    if programs.iter().any(|reference| {
        !reference.link_output.linker_used.is_wild()
            && output(&reference.link_output.messages) == wild_out
    }) {
        return Ok(());
    }

    let all_outputs = programs
        .iter()
        .map(|candidate| {
            format!(
                "-- {} {output_name} --\n{}",
                candidate.link_output.linker_used,
                output(&candidate.link_output.messages)
            )
        })
        .join("\n");

    bail!(
        "Unexpected output on {output_name} from Wild:\n{wild_out}\n\
         {all_outputs}\nCommand:\n{}",
        wild.link_output.command
    );
}

fn check_unexpected_intermediate_output(
    programs: &[Program<'_>],
    output_name: &str,
    output: impl Copy + Fn(&LinkerMessages) -> &str,
) -> Result {
    let intermediate_count = programs
        .iter()
        .map(|program| program.shared_objects.len())
        .max()
        .unwrap_or(0);

    for index in 0..intermediate_count {
        let intermediates = programs
            .iter()
            .filter_map(|program| program.shared_objects.get(index))
            .collect_vec();

        let wild = intermediates.last().unwrap();

        let wild_out = output(wild.messages.as_ref().unwrap());

        if wild_out.is_empty()
            || intermediates.iter().any(|reference| {
                let command = reference.command.as_ref().unwrap();
                !command.linker.is_wild()
                    && output(reference.messages.as_ref().unwrap()) == wild_out
            })
        {
            continue;
        }

        let all_outputs = intermediates
            .iter()
            .map(|candidate| {
                let command = candidate.command.as_ref().unwrap();
                format!(
                    "-- {} {output_name} --\n{}",
                    command.linker,
                    output(candidate.messages.as_ref().unwrap())
                )
            })
            .join("\n");

        bail!(
            "Unexpected output on {output_name} from Wild intermediate link:\n{wild_out}\n\
             {all_outputs}\nCommand:\n{}",
            wild.command.as_ref().unwrap()
        );
    }

    Ok(())
}

fn run_integration_test(
    arch: Architecture,
    program_inputs: &ProgramInputs,
    mut config: Config,
    test_config: &TestConfig,
) -> Result<libtest_mimic::Completion> {
    setup_symlink();

    let filename = &program_inputs.source_file;

    let host_arch = get_host_architecture();

    if arch != host_arch
        && config.platform != PlatformKind::Wasm
        && !test_config.qemu_arch.contains(&arch)
    {
        return Ok(libtest_mimic::Completion::ignored_with(
            "Architecture disabled",
        ));
    }

    if cfg!(target_os = "freebsd")
        && matches!(
            config.linker_driver,
            LinkerDriver::Compiler(Compiler::Gcc(..))
        )
    {
        return Ok(libtest_mimic::Completion::ignored_with(
            "GCC on FreeBSD can only drive linkers (bfd, lld, gold) installed system-wide.",
        ));
    }

    let cross_arch = (arch != get_host_architecture()).then_some(arch);

    // For cross-platform tests (e.g., Mac binaries on Linux), link but don't execute
    if !config.platform.can_execute_on_host() {
        config.should_run = false;
    }

    config.rustc_channel = test_config.rustc_channel;

    if !test_config.allow_rust_musl_target && config.requires_rust_musl {
        return Ok(libtest_mimic::Completion::ignored_with(
            "Test doesn't support musl-libc",
        ));
    }

    if config.requires_wasi_libc && wasi_sysroot().is_none() {
        if full_test_platform_required() {
            bail!(
                "RequiresWasiLibc is set, but wasi-libc was not found. Install the wasi-libc \
                 package or set WASI_SYSROOT to a sysroot containing lib/wasm32-wasi/libc.a"
            );
        }
        return Ok(libtest_mimic::Completion::ignored_with(
            "wasi-libc not found (install wasi-libc or set WASI_SYSROOT)",
        ));
    }

    if config.requires_zstd_compression && !cfg!(feature = "zstd") {
        return Ok(libtest_mimic::Completion::ignored_with(
            "The `zstd` feature is disabled",
        ));
    }

    if let Err(error) = verify_platform_requirements(&config, cross_arch, Path::new(filename)) {
        if full_test_platform_required() {
            return Err(error);
        }
        return Ok(libtest_mimic::Completion::ignored_with(error.to_string()));
    }

    if !cfg!(debug_assertions) && config.active_malfunction.is_some() {
        return Ok(libtest_mimic::Completion::ignored_with(
            "Malfunction tests are allowed only in Debug profile",
        ));
    }

    std::fs::create_dir_all(config.build_dir()).with_context(|| {
        format!(
            "Failed to create directory `{}`",
            config.build_dir().display()
        )
    })?;

    prepare_expected_instructions(&mut config, cross_arch)?;
    run_with_config(program_inputs, &config, cross_arch)?;

    Ok(libtest_mimic::Completion::Completed)
}

/// Determine the name of the primary source file for a test source directory.
fn identify_primary_source(test_src_dir: &Path, test_name: &str) -> Result<PathBuf> {
    let extensions = &["rs", "c", "cc", "s", "wat"];

    for ext in extensions {
        let path = test_src_dir.join(format!("{test_name}.{ext}"));
        if path.exists() {
            return Ok(path);
        }
    }

    bail!(
        "{} must contain {test_name}.{{{}}}",
        test_src_dir.display(),
        extensions.join(",")
    );
}

/// Verifies that the platform that we're running on meets the requirements for the supplied test
/// config.
fn verify_platform_requirements(
    config: &Config,
    cross_arch: Option<Architecture>,
    src_path: &Path,
) -> Result {
    if config.test_running_output {
        ensure!(
            cfg!(target_os = "linux")
                && config.platform == PlatformKind::Elf
                && cross_arch.is_none(),
            "TestRunningOutput requires native ELF execution on Linux"
        );
    }

    if config.requires_transparent_huge_pages {
        ensure!(
            cfg!(target_os = "linux")
                && Path::new("/sys/kernel/mm/transparent_hugepage/enabled").exists(),
            "Host kernel does not expose transparent huge page support"
        );
    }

    if config.requires_llvm_lto == Some(true) {
        let (mut command, _) = compiler_for_file(src_path, cross_arch, config)?
            .context("LLVM LTO tests require a compiler")?;

        verify_command_success(command.args(["-flto", "-c", "-x", "c", "-", "-o", "/dev/null"]))
            .context("Compiler cannot produce LLVM bitcode")?;
    }

    if config.requires_linker_plugin {
        verify_linker_plugin_requirements(config, cross_arch, src_path)?;
    }

    if !config.requires_compiler_flags.is_empty() {
        let Some((mut command, _)) = compiler_for_file(src_path, cross_arch, config)? else {
            return Ok(());
        };

        add_cross_args(
            &mut command,
            &config.compiler_args.args,
            cross_arch,
            config.platform,
        );

        command
            .args(["-c", "-x", "c", "-", "-o", "/dev/null"])
            .args(&config.requires_compiler_flags);

        verify_command_success(&mut command)?;
    }

    if !config.requires_linker_flags.is_empty() {
        for linker in config
            .available_linkers
            .iter()
            .filter(|linker| !linker.is_wild() && config.is_linker_enabled(linker))
        {
            let mut command = Command::new(linker.path(cross_arch));
            let input;

            if linker.is_bfd() {
                // With just -v, BFD can exit before checking -z options. Link an empty script
                // and specify an entry point to avoid a warning about a missing _start.
                input = tempfile::NamedTempFile::new()?;
                command
                    .args(["-e", "0", "-o", "/dev/null"])
                    .arg(input.path());
            } else {
                command.arg("-v");
            }

            let output = verify_command_success(command.args(&config.requires_linker_flags))?;

            ensure!(
                output.stderr.is_empty(),
                "Unexpected diagnostics from {command:?}: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            );
        }
    }

    Ok(())
}

fn verify_linker_plugin_requirements(
    config: &Config,
    cross_arch: Option<Architecture>,
    src: &Path,
) -> Result {
    if !cfg!(all(feature = "plugins", unix)) {
        bail!("The `plugins` feature is disabled");
    }

    let (mut command, compiler_kind) = compiler_for_file(src, cross_arch, config)?
        .with_context(|| format!("Config in {} does not use a linker driver", src.display()))?;

    match (compiler_kind, config.linker_driver) {
        (CompilerKind::Rust, _) => {
            let verifier_path = src_path("framework/lto-verifier.rs");
            assert!(
                verifier_path.exists(),
                "{} doesn't exist",
                verifier_path.display()
            );

            let tmp_dir = tempfile::tempdir()?;
            // Check that rustc can use linker-plugin-lto with the installed clang. This eliminates
            // platforms where the LLVM version used by clang doesn't match the version used by
            // rustc.
            command.args(config.rustc_channel.as_arg());
            command.arg(verifier_path);
            command.args([
                "-Clinker=clang",
                "-Clinker-plugin-lto",
                "-Clink-arg=-flto",
                "-o",
                &format!("{}/rust.out", tmp_dir.path().display()),
            ]);
            verify_command_success(&mut command).context(
                "Can't use rust+clang with linker plugin. LLVM version mismatch? \
                Check that clang --version matches LLVM version reported by `rustc -vV`.",
            )?;
        }
        (CompilerKind::C, LinkerDriver::Compiler(linker_driver)) => {
            // Verify that the linker-driver can use a linker plugin with the default linker. This
            // helps us to skip for example clang on openSUSE which doesn't bundle the linker
            // plugin.
            let mut command =
                get_c_compiler(linker_driver.name(), linker_driver.c_language(), cross_arch)?;

            command.args([
                "-shared",
                "-nostdlib",
                "-flto",
                "-x",
                "c",
                "-fuse-ld=bfd",
                "-",
                "-o",
                "/dev/null",
            ]);

            verify_command_success(&mut command)
                .context("Can't use compiler with linker-plugin")?;

            // Our linker plugin implementation requires at least GCC 14 (where the LAPI_V1 version
            // got added).
            let output = command
                .arg("--version")
                .output()
                .context("Can't execute compiler with --version")?;
            let compiler_version = String::from_utf8_lossy(&output.stdout);
            if compiler_version.contains("gcc") || compiler_version.contains("g++") {
                let output = command
                    .arg("-dumpfullversion")
                    .output()
                    .context("Can't execute compiler with -dumpversion")?;
                let compiler_version = String::from_utf8_lossy(&output.stdout)
                    .split_once('.')
                    .and_then(|version| version.0.parse::<u64>().ok())
                    .context("Can't parse compiler version")?;

                const MINIMAL_GCC_VERSION: u64 = 14;
                ensure!(
                    compiler_version >= MINIMAL_GCC_VERSION,
                    "Expected GCC LTO plug-in version {MINIMAL_GCC_VERSION}, got: {compiler_version}"
                );
            }
        }
        (CompilerKind::C, LinkerDriver::Direct(_)) => {}
    }

    // Check that we're not statically linked. Plugins can't be loaded if we're statically linked.
    ensure!(
        !cfg!(target_feature = "crt-static"),
        "Cannot run linker-plugin tests when static linking is enabled"
    );

    Ok(())
}

fn verify_command_success(command: &mut Command) -> Result<std::process::Output> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("Failed to run {command:?}"))?;

    if !output.status.success() {
        bail!(
            "Failed platform test requirements. {command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    Ok(output)
}

fn full_test_platform_required() -> bool {
    std::env::var(FULL_PLATFORM_REQUIRED_VAR).is_ok_and(|v| !v.is_empty())
}

fn get_wild_test_cross() -> Result<Option<Vec<Architecture>>> {
    std::env::var("WILD_TEST_CROSS")
        .ok()
        .map(|cross_arch| {
            if cross_arch == "all" {
                let host_arch = get_host_architecture();
                Ok(ALL_ARCHITECTURES
                    .iter()
                    .copied()
                    .filter(|&arch| arch != host_arch)
                    .collect())
            } else {
                cross_arch
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        Architecture::from_str(s)
                            .with_context(|| format!("Unknown cross arch `{s}`"))
                    })
                    .collect()
            }
        })
        .transpose()
}

fn read_test_config() -> Result<TestConfig> {
    let config_default_path = base_dir().parent().unwrap().join("test-config.toml");

    let config_path = std::env::var("WILD_TEST_CONFIG").map_or_else(
        |_| config_default_path.clone(),
        |config_path| base_dir().parent().unwrap().join(config_path),
    );

    let mut config = if config_path.exists() {
        let config_content = std::fs::read_to_string(&config_path).with_context(|| {
            format!(
                "Failed to read WILD_TEST_CONFIG file at `{}`",
                config_path.display()
            )
        })?;

        toml::from_str(&config_content)
            .with_context(|| format!("Unable to load config from `{}`", config_path.display()))?
    } else if config_path == config_default_path {
        toml::from_str::<TestConfig>("")?
    } else {
        bail!(
            "WILD_TEST_CONFIG file not found at `{}`",
            config_path.display()
        );
    };

    // The environment variable `WILD_TEST_CROSS` can override the config file setting.
    if let Some(qemu_arch_from_env) = get_wild_test_cross()? {
        config.qemu_arch = qemu_arch_from_env;
    }

    if let Ok(value) = std::env::var(TEST_TIMEOUT_VAR) {
        config.test_binary_timeout = if value == "none" {
            None
        } else {
            Some(Duration::from_secs(value.parse().with_context(|| {
                format!("{TEST_TIMEOUT_VAR}='{value}': expected seconds or `none`")
            })?))
        };
    }

    Ok(config)
}

impl PlatformKind {
    fn host() -> Option<Self> {
        if cfg!(target_os = "linux") {
            Some(PlatformKind::Elf)
        } else if cfg!(target_os = "macos") {
            Some(PlatformKind::MachO)
        } else {
            None
        }
    }

    fn to_str(self) -> &'static str {
        match self {
            PlatformKind::Elf => "elf",
            PlatformKind::MachO => "macho",
            PlatformKind::MinGW => "mingw",
            PlatformKind::Wasm => "wasm",
        }
    }

    fn flavor(self) -> &'static str {
        match self {
            PlatformKind::Elf | PlatformKind::MinGW => "gnu",
            PlatformKind::MachO => "darwin",
            PlatformKind::Wasm => "wasm",
        }
    }

    fn is_host(self) -> bool {
        Some(self) == PlatformKind::host()
    }

    fn can_execute_on_host(self) -> bool {
        self.is_host() || self == PlatformKind::MinGW || self == PlatformKind::Wasm
    }

    fn diff_supported(self) -> bool {
        [PlatformKind::Elf, PlatformKind::MachO, PlatformKind::Wasm].contains(&self)
    }

    fn linker_catalog(self) -> Result<LinkerCatalog> {
        match self {
            PlatformKind::Elf => Ok(LinkerCatalog {
                available: available_linkers_for_linux()?,
                unavailable: Vec::new(),
            }),
            PlatformKind::MachO => available_linkers_for_mac(),
            PlatformKind::MinGW => Ok(LinkerCatalog {
                available: available_linkers_for_mingw()?,
                unavailable: Vec::new(),
            }),
            PlatformKind::Wasm => Ok(LinkerCatalog {
                available: available_linkers_for_wasm(),
                unavailable: Vec::new(),
            }),
        }
    }

    fn supported_architectures(self) -> &'static [Architecture] {
        match self {
            PlatformKind::Elf => ALL_ARCHITECTURES,
            PlatformKind::MachO => &[Architecture::AArch64],
            PlatformKind::MinGW => &[Architecture::X86_64],
            PlatformKind::Wasm => &[Architecture::Wasm32],
        }
    }

    fn default_architectures(self) -> Vec<Architecture> {
        if self == PlatformKind::Elf {
            // TODO: disable running tests on i386 by default for now, until sufficient support
            // for it exists.
            return ALL_ARCHITECTURES
                .iter()
                .copied()
                .filter(|&arch| arch != Architecture::I386)
                .collect();
        }
        self.supported_architectures().to_owned()
    }

    fn default_args_for_linking(self) -> ArgumentSet {
        match self {
            PlatformKind::Elf => ArgumentSet {
                // Wild linker uses -znow by default!
                args: vec!["-z".to_owned(), "now".to_owned()],
            },
            PlatformKind::MachO | PlatformKind::MinGW | PlatformKind::Wasm => ArgumentSet::empty(),
        }
    }

    fn default_c_compiler(self) -> &'static str {
        match self {
            PlatformKind::Elf => "gcc",
            // TODO: This is ad-hoc
            PlatformKind::MinGW => "x86_64-w64-mingw32-gcc",
            PlatformKind::MachO | PlatformKind::Wasm => "clang",
        }
    }

    fn arg_for_intermediate(self, kind: IntermediateKind) -> Result<&'static str> {
        Ok(match (self, kind) {
            (PlatformKind::Elf, IntermediateKind::Shared) => "-shared",
            (PlatformKind::Elf, IntermediateKind::Partial) => "-r",
            (PlatformKind::MachO, IntermediateKind::Shared) => "-dynamiclib",
            _ => bail!("Unsupported {self:?}, {kind:?}"),
        })
    }

    fn intermediate_extension(self, kind: IntermediateKind) -> Result<&'static str> {
        Ok(match (self, kind) {
            (PlatformKind::Elf, IntermediateKind::Shared) => "so",
            (PlatformKind::Elf, IntermediateKind::Partial) => "o",
            (PlatformKind::MachO, IntermediateKind::Shared) => "dylib",
            _ => bail!("Unsupported {self:?}, {kind:?}"),
        })
    }
}

struct Filter {
    filter: Option<String>,
    exact: bool,
}

impl Filter {
    fn new(args: &libtest_mimic::Arguments) -> Self {
        Self {
            filter: args.filter.clone(),
            exact: args.exact,
        }
    }

    /// Returns whether we should exclude test patterns that start with `prefix`. This is mostly of
    /// benefit to nextest, since it runs a separate process for each test, so we need to make sure
    /// that we can minimise the work required to find the available tests. If we don't do
    /// filtering, then `cargo nextest run` can take around 8 seconds instead of 0.8 seconds because
    /// we end up spending more time repeatedly finding all the tests than we do actually running
    /// the tests.
    fn excludes(&self, prefix: &str) -> bool {
        let Some(filter) = self.filter.as_ref() else {
            return false;
        };

        self.exact && !filter.starts_with(prefix) && !prefix.starts_with(filter)
    }
}

impl OutputFileMatch {
    fn parse(arg: &str) -> Result<Self> {
        let (filename, pattern) = arg.split_once(':').with_context(|| {
            format!("AssertOutputFileMatches requires filename:regex, got `{arg}`")
        })?;
        Ok(Self {
            filename: filename.to_owned(),
            pattern: regex::Regex::new(pattern).with_context(|| {
                format!("Invalid regex in AssertOutputFileMatches: `{pattern}`")
            })?,
        })
    }
}

impl PartialEq for OutputFileMatch {
    fn eq(&self, other: &Self) -> bool {
        self.filename == other.filename && self.pattern.as_str() == other.pattern.as_str()
    }
}

impl Eq for OutputFileMatch {}

impl InputType {
    fn is_linker_script(self) -> bool {
        matches!(
            self,
            InputType::LinkerScript | InputType::AugmentLinkerScript
        )
    }

    fn fat_kind(self) -> Option<FatKind> {
        match self {
            InputType::FatArchive | InputType::FatObject | InputType::FatDylib => {
                Some(FatKind::Bit32)
            }
            InputType::FatArchive64 | InputType::FatObject64 | InputType::FatDylib64 => {
                Some(FatKind::Bit64)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FatKind {
    Bit32,
    Bit64,
}

trait FatArch: object::read::macho::FatArch {
    fn write_entry(
        output: &mut Vec<u8>,
        cpu_type: object::macho::CpuType,
        cpu_subtype: object::macho::CpuSubtype,
        offset: usize,
        len: usize,
        alignment: usize,
    ) -> Result;
}

impl FatArch for object::read::macho::FatArch32 {
    fn write_entry(
        output: &mut Vec<u8>,
        cpu_type: object::macho::CpuType,
        cpu_subtype: object::macho::CpuSubtype,
        offset: usize,
        len: usize,
        alignment: usize,
    ) -> Result {
        output.extend_from_slice(object::bytes_of(&object::macho::FatArch32 {
            cputype: cpu_type.into(),
            cpusubtype: cpu_subtype.into(),
            offset: u32::try_from(offset)?.into(),
            size: u32::try_from(len)?.into(),
            align: alignment.ilog2().into(),
        }));

        Ok(())
    }
}

impl FatArch for object::read::macho::FatArch64 {
    fn write_entry(
        output: &mut Vec<u8>,
        cpu_type: object::macho::CpuType,
        cpu_subtype: object::macho::CpuSubtype,
        offset: usize,
        len: usize,
        alignment: usize,
    ) -> Result {
        output.extend_from_slice(object::bytes_of(&object::macho::FatArch64 {
            cputype: cpu_type.into(),
            cpusubtype: cpu_subtype.into(),
            offset: u64::try_from(offset)?.into(),
            size: u64::try_from(len)?.into(),
            align: alignment.ilog2().into(),
            reserved: 0.into(),
        }));

        Ok(())
    }
}

fn default_llvm_tools_dir() -> PathBuf {
    PathBuf::from("/usr/bin")
}

fn path_to_str(path: &Path) -> Result<&str> {
    path.to_str()
        .with_context(|| format!("Path must be UTF-8: `{}`", path.display()))
}

struct WineEnvironment {
    prefix: PathBuf,
    server: PathBuf,
}

// We kill two birds with one stone here: keep wine warm between individual tests and most
// importantly, avoid ~4s waits on each individual test exit due to Wine's forked process delayed
// shutdown
fn prepare_wine(config: &TestConfig) -> Result<&'static WineEnvironment> {
    static PREPARED: OnceLock<core::result::Result<WineEnvironment, String>> = OnceLock::new();
    PREPARED
        .get_or_init(|| initialise_wine(config).map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| error!("Failed to initialize Wine: {e}"))
}

fn initialise_wine(config: &TestConfig) -> Result<WineEnvironment> {
    let server = std::env::var_os("WINESERVER")
        .map(PathBuf::from)
        .or_else(|| config.wineserver_path.clone())
        .unwrap_or_else(|| PathBuf::from("wineserver"));

    let server = which::which(&server).with_context(|| {
        format!(
            "Cannot find `{}`. Set wineserver_path in test-config.toml or the WINESERVER env var.",
            server.display()
        )
    })?;

    let prefix = build_dir().join("wine");
    std::fs::create_dir_all(&prefix)?;
    let prefix = prefix.canonicalize()?;
    let wine = WineEnvironment { prefix, server };

    let lock_path = build_dir().join("wine.lock");

    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)?;

    // Nextest runs each test in a separate process, so OnceLock alone isn't sufficient.
    lock.lock()
        .with_context(|| format!("Failed to lock {}", lock_path.display()))?;

    // Status 2 means another process already started the wineserver.
    let server_status = run_wine_setup_command(
        wine.command(&wine.server).arg("--persistent=20"),
        &[0, 2],
        config.test_binary_timeout,
    )?;

    // If the wineserver wasn't already running, then boot it.
    if server_status.success() {
        run_wine_setup_command(
            wine.wine_command().args(["wineboot.exe", "--init"]),
            &[0],
            config.test_binary_timeout,
        )?;
    }

    Ok(wine)
}

impl WineEnvironment {
    fn wine_command(&self) -> Command {
        self.command(self.server.with_file_name("wine"))
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env("WINEPREFIX", &self.prefix)
            .env("WINESERVER", &self.server)
            .env("WINEARCH", "win64")
            .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
            .env("WINEDEBUG", "-all")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null());
        command
    }
}

fn run_wine_setup_command(
    command: &mut Command,
    success_codes: &[i32],
    timeout: Option<Duration>,
) -> Result<ExitStatus> {
    // Wine services can outlive this test process, so we need its output to go some place that
    // won't close when we exit, but where we can also capture it on failure.
    let log = tempfile::NamedTempFile::new()?;

    let mut child = command
        .stdout(log.as_file().try_clone()?)
        .stderr(log.as_file().try_clone()?)
        .spawn()
        .with_context(|| format!("Failed to run {command:?}"))?;
    let status = wait_for_child(&mut child, timeout)?;

    if let Some(status) = status
        && status
            .code()
            .is_some_and(|code| success_codes.contains(&code))
    {
        return Ok(status);
    }

    let output = std::fs::read(log.path())?;
    let output = String::from_utf8_lossy(&output);
    let status = status.with_context(|| format!("Wine setup timed out: {command:?}\n{output}"))?;

    bail!("Wine setup failed with {status}: {command:?}\n{output}")
}
