use crate::alignment::Alignment;
use crate::args::ArgumentParser;
use crate::args::CommonArgs;
use crate::args::Input;
use crate::args::InputSpec;
use crate::args::Modifiers;
use crate::args::VersionMode;
use crate::args::parse_number;
use crate::bail;
use crate::error::Context as _;
use crate::error::Result;
use crate::fs::FileSystem;
use crate::platform;
use crate::platform::Args as _;
use std::path::Path;
use std::sync::Arc;

/// Loadable segment alignment for wasm. Wasm doesn't really have program
/// segments in the ELF sense, but we still need to provide a value for the
/// `Args` trait.
pub(crate) const WASM_PAGE_ALIGNMENT: Alignment = Alignment { exponent: 16 };

/// Default page size (in bytes) for a wasm linear memory page.
pub(crate) const WASM_PAGE_SIZE: u64 = WASM_PAGE_ALIGNMENT.value();

/// Default main stack size.
pub(crate) const DEFAULT_STACK_SIZE: u32 = 64 * 1024;

/// Default entry symbol for Wasm command modules.
pub(crate) const DEFAULT_ENTRY: &str = "_start";

/// Default `--table-base`.
pub(crate) const DEFAULT_TABLE_BASE: u32 = 1;

/// Default export name for the module's linear memory.
pub(crate) const DEFAULT_MEMORY_EXPORT_NAME: &str = "memory";

/// Default module name used when importing the linear memory (`--import-memory`).
pub(crate) const DEFAULT_MEMORY_IMPORT_MODULE: &str = "env";

/// Default field name used when importing the linear memory (`--import-memory`).
pub(crate) const DEFAULT_MEMORY_IMPORT_NAME: &str = "memory";

#[derive(Debug)]
pub struct WasmArgs {
    pub(crate) common: super::CommonArgs,
    pub(crate) lib_search_path: Vec<Box<Path>>,
    pub(crate) export_symbols: Vec<String>,
    pub(crate) required_export_symbols: Vec<String>,
    archive_roots: Vec<String>,
    pub(crate) extra_features: Vec<String>,
    pub(crate) features: Option<Vec<String>>,
    pub(crate) check_features: bool,
    pub(crate) export_memory: Option<String>,
    pub(crate) export_table: bool,
    pub(crate) import_table: bool,
    pub(crate) z_stack_size: u32,
    // Since LLVM 22, the default option is true.
    pub(crate) stack_first: bool,
    // Entry symbol name. Defaults to `DEFAULT_ENTRY`.
    pub(crate) entry: Option<String>,
    // Bytes reserved after the aligned heap base, in addition to static data and the stack.
    pub(crate) initial_heap: u64,
    // When set, the output `memory.initial` is raised to at least this many bytes (must be
    // page-aligned). `None` means size is derived from data / stack layout and the initial heap.
    pub(crate) initial_memory: Option<u64>,
    pub(crate) max_memory: Option<u64>,
    pub(crate) no_growable_memory: bool,
    pub(crate) growable_table: bool,
    pub(crate) global_base: Option<u32>,
    pub(crate) table_base: u32,
    // Emit a shared linear memory (`memory.shared`). Requires the `atomics` and `bulk-memory`
    // target features.
    pub(crate) shared_memory: bool,
    // `(module, name)` to import the linear memory from, if `--import-memory` was given.
    pub(crate) import_memory: Option<(String, String)>,
    // Export all defined, non-hidden symbols (`--export-dynamic`).
    pub(crate) export_dynamic: bool,
    pub(crate) gc_sections: bool,
    pub(crate) merge_data_segments: bool,
    pub(crate) import_undefined: bool,
    pub(crate) unresolved_symbols: UnresolvedSymbols,
    /// Last explicit `--unresolved-symbols` policy, before `--allow-undefined` is applied.
    unresolved_symbols_option: UnresolvedSymbolsOption,
    /// Severity for `--unresolved-symbols=report-all`. True means errors (the default).
    error_unresolved_symbols: bool,
    /// `--allow-undefined` is applied after all arguments are parsed, matching wasm-ld.
    allow_undefined: bool,
    pub(crate) allow_multiple_definition: bool,
    pub(crate) strip_debug: bool,
    pub(crate) strip_all: bool,
    /// Section names passed to `--keep-section`.
    pub(crate) keep_sections: Vec<String>,
    pub(crate) soname: Option<String>,
    /// LTO settings in the `--plugin-opt` spelling that the LLVM backend parses, e.g. `O2`.
    pub(crate) lto_options: Vec<String>,
}

impl WasmArgs {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            common: CommonArgs::from_env()?,
            ..Default::default()
        })
    }

    pub(crate) fn memory_export_name(&self) -> &str {
        self.export_memory
            .as_deref()
            .unwrap_or(DEFAULT_MEMORY_EXPORT_NAME)
    }

    fn apply_unresolved_symbols_policy(&mut self) {
        if self.allow_undefined {
            self.import_undefined = true;
            self.unresolved_symbols = UnresolvedSymbols::Ignore;
            return;
        }

        self.unresolved_symbols = match self.unresolved_symbols_option {
            UnresolvedSymbolsOption::ReportAll => {
                if self.error_unresolved_symbols {
                    UnresolvedSymbols::Error
                } else {
                    UnresolvedSymbols::Warn
                }
            }
            UnresolvedSymbolsOption::IgnoreAll => UnresolvedSymbols::Ignore,
            UnresolvedSymbolsOption::ImportDynamic => {
                // Wasm-ld imports unresolved functions under this policy. Wild doesn't support
                // Wasm dynamic linking, so unresolved data/globals still fail like other
                // non-imported symbols.
                self.import_undefined = true;
                UnresolvedSymbols::Error
            }
        };
    }

    pub(crate) fn memory_import(&self) -> Option<(&str, &str)> {
        self.import_memory
            .as_ref()
            .map(|(module, name)| (module.as_str(), name.as_str()))
    }

    /// `name`, `producers` and `target_features` are omitted by `--strip-all` unless named here.
    /// `.debug_*` and other custom sections are not preserved by this list.
    pub(crate) fn emit_stripped_section(&self, name: &str) -> bool {
        !self.strip_all || self.keep_sections.iter().any(|kept| kept == name)
    }

    pub(crate) fn module_name(&self) -> String {
        if let Some(name) = &self.soname {
            return name.clone();
        }
        self.common
            .output
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnresolvedSymbols {
    Error,
    Warn,
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum UnresolvedSymbolsOption {
    #[default]
    ReportAll,
    IgnoreAll,
    ImportDynamic,
}

impl Default for WasmArgs {
    fn default() -> Self {
        Self {
            common: CommonArgs::default(),
            lib_search_path: Vec::new(),
            extra_features: Vec::new(),
            features: None,
            check_features: true,
            export_symbols: Vec::new(),
            required_export_symbols: Vec::new(),
            archive_roots: Vec::new(),
            z_stack_size: DEFAULT_STACK_SIZE,
            stack_first: true,
            entry: Some(DEFAULT_ENTRY.to_owned()),
            initial_heap: 0,
            initial_memory: None,
            max_memory: None,
            no_growable_memory: false,
            growable_table: false,
            global_base: None,
            table_base: DEFAULT_TABLE_BASE,
            shared_memory: false,
            import_memory: None,
            export_memory: None,
            export_table: false,
            import_table: false,
            export_dynamic: false,
            gc_sections: true,
            merge_data_segments: true,
            import_undefined: false,
            unresolved_symbols: UnresolvedSymbols::Error,
            unresolved_symbols_option: UnresolvedSymbolsOption::default(),
            error_unresolved_symbols: true,
            allow_undefined: false,
            allow_multiple_definition: false,
            strip_debug: false,
            strip_all: false,
            keep_sections: Vec::new(),
            soname: None,
            lto_options: Vec::new(),
        }
    }
}

impl platform::Args for WasmArgs {
    fn parse<S, I>(&mut self, input: I, file_system: &impl FileSystem) -> Result
    where
        S: AsRef<str>,
        I: Iterator<Item = S>,
    {
        parse(self, input, file_system)
    }

    fn should_strip_debug(&self) -> bool {
        self.strip_debug || self.strip_all
    }

    fn should_strip_all(&self) -> bool {
        self.strip_all
    }

    fn entry_point<'a>(
        &'a self,
        _linker_script_entry: Option<&'a [u8]>,
    ) -> platform::EntryPoint<'a> {
        self.entry
            .as_deref()
            .map_or(platform::EntryPoint::None, |entry| {
                platform::EntryPoint::Symbol(entry.as_bytes())
            })
    }

    fn force_export_symbol_names(&self) -> &[String] {
        &self.export_symbols
    }

    fn export_archive_root_names(&self) -> &[String] {
        &self.archive_roots
    }

    fn lib_search_path(&self) -> &[Box<std::path::Path>] {
        &self.lib_search_path
    }

    fn common(&self) -> &crate::args::CommonArgs {
        &self.common
    }

    fn common_mut(&mut self) -> &mut crate::args::CommonArgs {
        &mut self.common
    }

    fn should_export_all_dynamic_symbols(&self) -> bool {
        self.export_dynamic
    }

    fn should_export_dynamic(&self, _lib_name: &[u8]) -> bool {
        todo!()
    }

    fn loadable_segment_alignment(&self) -> crate::alignment::Alignment {
        WASM_PAGE_ALIGNMENT
    }

    fn should_gc_sections(&self) -> bool {
        self.gc_sections
    }

    fn should_merge_sections(&self) -> bool {
        self.merge_data_segments
    }

    fn should_output_executable(&self) -> bool {
        // TODO
        true
    }

    fn is_ignored_flag(&self, _flag: &str) -> bool {
        false
    }

    fn allow_multiple_definitions(&self) -> bool {
        self.allow_multiple_definition
    }
}

pub(crate) fn parse<S: AsRef<str>, I: Iterator<Item = S>>(
    args: &mut WasmArgs,
    mut input: I,
    file_system: &impl FileSystem,
) -> Result {
    let mut modifier_stack = vec![Modifiers::default()];

    let arg_parser = setup_argument_parser();
    while let Some(arg) = input.next() {
        let arg = arg.as_ref();

        arg_parser.handle_argument(args, &mut modifier_stack, arg, &mut input, file_system)?;
    }

    args.common.report_unrecognized()?;
    args.apply_unresolved_symbols_policy();

    Ok(())
}

fn setup_argument_parser() -> ArgumentParser<WasmArgs> {
    let mut parser = ArgumentParser::<WasmArgs>::new();

    parser
        .declare_with_param()
        .long("output")
        .short("o")
        .help("Set the output filename")
        .execute(|args, _modifier_stack, value| {
            args.common_mut().save_dir.handle_output(value);
            args.common.output = Arc::from(Path::new(value));
            Ok(())
        });

    parser
        .declare_with_param()
        .long("soname")
        .help("Set the module name in the generated name section")
        .execute(|args, _modifier_stack, value| {
            // An empty value is unset. The name section then uses the output filename.
            args.soname = (!value.is_empty()).then(|| value.to_owned());
            Ok(())
        });

    parser
        .declare_with_param()
        .prefix("L")
        .help("Add directory to library search path")
        .execute(|args, _modifier_stack, value| {
            args.common.save_dir.handle_input(value);
            args.lib_search_path.push(Box::from(Path::new(value)));
            Ok(())
        });

    parser
        .declare_with_param()
        .prefix("l")
        .help("Link with library")
        .execute(|args, modifier_stack, value| {
            // Prefer static archives. Wasm has no shared-object loading.
            let mut modifiers = *modifier_stack.last().unwrap();
            modifiers.allow_shared = false;
            args.common.inputs.push(Input {
                spec: InputSpec::from_library_arg(value),
                modifiers,
            });
            Ok(())
        });

    parser
        .declare()
        .long("whole-archive")
        .help("Force load of all members in a static library")
        .execute(|_args, modifier_stack| {
            modifier_stack.last_mut().unwrap().whole_archive = true;
            Ok(())
        });

    parser
        .declare()
        .long("no-whole-archive")
        .help("Do not force load of all members in a static library (default)")
        .execute(|_args, modifier_stack| {
            modifier_stack.last_mut().unwrap().whole_archive = false;
            Ok(())
        });

    parser
        .declare()
        .long("gc-sections")
        .help("Enable removal of unused sections (default)")
        .execute(|args, _modifier_stack| {
            args.gc_sections = true;
            Ok(())
        });

    parser
        .declare()
        .long("no-gc-sections")
        .help("Disable removal of unused sections")
        .execute(|args, _modifier_stack| {
            args.gc_sections = false;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("export")
        .help("Force a symbol to be exported")
        .execute(|args, _modifier_stack, value| {
            let value = value.to_owned();
            args.archive_roots.push(value.clone());
            args.export_symbols.push(value.clone());
            args.required_export_symbols.push(value);
            Ok(())
        });

    parser
        .declare_with_param()
        .long("export-if-defined")
        .help("Export a symbol if it is defined")
        .execute(|args, _modifier_stack, value| {
            let value = value.to_owned();
            args.archive_roots.push(value.clone());
            args.export_symbols.push(value);
            Ok(())
        });

    parser
        .declare_with_optional_param()
        .long("export-memory")
        .help("Export the module's memory (default name \"memory\")")
        .execute(|args, _modifier_stack, value| {
            args.export_memory = Some(value.unwrap_or(DEFAULT_MEMORY_EXPORT_NAME).to_owned());
            Ok(())
        });

    parser
        .declare()
        .long("export-table")
        .help("Export the indirect function table as \"__indirect_function_table\"")
        .execute(|args, _modifier_stack| {
            args.export_table = true;
            Ok(())
        });

    parser
        .declare()
        .long("import-table")
        .help("Import function table from the environment")
        .execute(|args, _modifier_stack| {
            args.import_table = true;
            Ok(())
        });

    parser
        .declare()
        .long("export-dynamic")
        .short("E")
        .help("Put symbols in the dynamic symbol table")
        .execute(|args, _modifier_stack| {
            args.export_dynamic = true;
            Ok(())
        });

    parser
        .declare()
        .long("no-export-dynamic")
        .help("Do not put symbols in the dynamic symbol table (default)")
        .execute(|args, _modifier_stack| {
            args.export_dynamic = false;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("extra-features")
        .help("Comma-separated list of features to add to the default set of features inferred from input objects")
        .execute(|args, _modifier_stack, value| {
            args.extra_features = value
                .split(',')
                .filter(|feature| !feature.is_empty())
                .map(str::to_owned)
                .collect();
            Ok(())
        });

    parser
        .declare_with_param()
        .long("features")
        .help("Comma-separated used features, inferred from input objects by default")
        .execute(|args, _modifier_stack, value| {
            args.features = Some(
                value
                    .split(',')
                    .filter(|feature| !feature.is_empty())
                    .map(str::to_owned)
                    .collect(),
            );
            Ok(())
        });

    parser
        .declare()
        .long("check-features")
        .help("Check feature compatibility of linked objects (default)")
        .execute(|args, _modifier_stack| {
            args.check_features = true;
            Ok(())
        });

    parser
        .declare()
        .long("no-check-features")
        .help("Ignore feature compatibility of linked objects")
        .execute(|args, _modifier_stack| {
            args.check_features = false;
            Ok(())
        });

    parser
        .declare()
        .long("no-entry")
        .help("Do not output any entry point (reactor module)")
        .execute(|args, _modifier_stack| {
            args.entry = None;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("entry")
        .short("e")
        .help("Name of entry point symbol")
        .execute(|args, _modifier_stack, value| {
            args.entry = Some(value.to_owned());
            Ok(())
        });

    parser
        .declare_with_param()
        .long("mllvm")
        .help("Pass an LLVM option")
        .execute(|args, _modifier_stack, value| args.warn_unsupported(&format!("-mllvm {value}")));

    parser
        .declare_with_param()
        .long("lto-O")
        .prefix("-lto-O")
        .help("Set the LLVM LTO optimization level (0-3)")
        .execute(|args, _modifier_stack, value| {
            args.lto_options.push(format!("O{value}"));
            Ok(())
        });

    parser
        .declare_with_param()
        .long("thinlto-jobs")
        .help("Set the number of ThinLTO code generation jobs")
        .execute(|args, _modifier_stack, value| {
            args.lto_options.push(format!("jobs={value}"));
            Ok(())
        });

    parser
        .declare_with_param()
        .long("thinlto-cache-dir")
        .help("Set the ThinLTO cache directory")
        .execute(|args, _modifier_stack, value| {
            args.lto_options.push(format!("cache-dir={value}"));
            Ok(())
        });

    parser
        .declare_with_param()
        .long("thinlto-cache-policy")
        .help("Set the ThinLTO cache pruning policy")
        .execute(|args, _modifier_stack, value| {
            args.lto_options.push(format!("cache-policy={value}"));
            Ok(())
        });

    parser
        .declare_with_param()
        .prefix("m")
        .help("Set target architecture")
        .sub_option("wasm32", "Wasm32 target", |_args, _| Ok(()))
        .execute(|_args, _modifier_stack, value| {
            bail!("-m {value} is not supported for Wasm");
        });

    parser
        .declare_with_param()
        .prefix("z")
        .help("Linker options")
        .sub_option("muldefs", "Allow multiple definitions", |args, _| {
            args.allow_multiple_definition = true;
            Ok(())
        })
        .sub_option_with_value(
            "stack-size=",
            "Set the main stack size in linear memory",
            |args, _, value| {
                let size = parse_number(value)?;
                args.z_stack_size = u32::try_from(size)
                    .with_context(|| format!("-z stack-size is too large for Wasm32: {size}"))?;
                Ok(())
            },
        )
        .execute(|args, _modifier_stack, value| {
            args.warn_unsupported(&(format!("-z {value}")))?;
            Ok(())
        });

    parser
        .declare()
        .long("stack-first")
        .help("Place stack at start of linear memory rather than after data")
        .execute(|args, _modifier_stack| {
            args.stack_first = true;
            Ok(())
        });

    parser
        .declare()
        .long("no-stack-first")
        .help("Place stack at the end of linear memory after data")
        .execute(|args, _modifier_stack| {
            args.stack_first = false;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("global-base")
        .help("Memory offset at which to place static data")
        .execute(|args, _modifier_stack, value| {
            // wasm-ld stores this as an integer defaulting to 0, then treats 0 as unset.
            let base = parse_number(value)?;
            args.global_base =
                if base == 0 {
                    None
                } else {
                    Some(u32::try_from(base).with_context(|| {
                        format!("--global-base is too large for Wasm32: {base}")
                    })?)
                };
            Ok(())
        });

    parser
        .declare_with_param()
        .long("table-base")
        .help("Table offset at which to place address-taken functions")
        .execute(|args, _modifier_stack, value| {
            // wasm-ld treats 0 as unset, then uses 1 so slot 0 stays the null function.
            let base = parse_number(value)?;
            args.table_base = if base == 0 {
                DEFAULT_TABLE_BASE
            } else {
                u32::try_from(base)
                    .with_context(|| format!("--table-base is too large for Wasm32: {base}"))?
            };
            Ok(())
        });

    parser
        .declare_with_param()
        .long("initial-heap")
        .help("Initial heap size in bytes, in addition to static data and the stack")
        .execute(|args, _modifier_stack, value| {
            args.initial_heap = parse_number(value)?;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("initial-memory")
        .help("Initial size of the linear memory in bytes")
        .execute(|args, _modifier_stack, value| {
            args.initial_memory = Some(parse_number(value)?);
            Ok(())
        });

    parser
        .declare()
        .long("allow-undefined")
        .help("Allow undefined symbols in the output")
        .execute(|args, _modifier_stack| {
            args.allow_undefined = true;
            Ok(())
        });

    parser
        .declare()
        .long("import-undefined")
        .help("Turn undefined symbols into imports where possible")
        .execute(|args, _modifier_stack| {
            args.import_undefined = true;
            Ok(())
        });

    parser
        .declare()
        .long("error-unresolved-symbols")
        .help("Report unresolved symbols as errors")
        .execute(|args, _modifier_stack| {
            args.error_unresolved_symbols = true;
            Ok(())
        });

    parser
        .declare()
        .long("warn-unresolved-symbols")
        .help("Report unresolved symbols as warnings")
        .execute(|args, _modifier_stack| {
            args.error_unresolved_symbols = false;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("unresolved-symbols")
        .help("Determine how to handle unresolved symbols")
        .execute(|args, _modifier_stack, value| {
            args.unresolved_symbols_option = match value {
                "ignore-all" => UnresolvedSymbolsOption::IgnoreAll,
                "report-all" => UnresolvedSymbolsOption::ReportAll,
                "import-dynamic" => UnresolvedSymbolsOption::ImportDynamic,
                _ => bail!("unknown --unresolved-symbols value: {value}"),
            };
            Ok(())
        });

    parser
        .declare_with_param()
        .long("undefined")
        .prefix("u")
        .help("Force undefined symbol during linking")
        .execute(|args, _modifier_stack, value| {
            args.archive_roots.push(value.to_owned());
            Ok(())
        });

    parser
        .declare()
        .long("allow-multiple-definition")
        .help("Allow multiple definitions of symbols in the output")
        .execute(|args, _modifier_stack| {
            args.allow_multiple_definition = true;
            Ok(())
        });

    parser
        .declare()
        .long("no-allow-multiple-definition")
        .help("Disallow multiple definitions of symbols in the output (default)")
        .execute(|args, _modifier_stack| {
            args.allow_multiple_definition = false;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("max-memory")
        .help("Maximum size of the linear memory in bytes")
        .execute(|args, _modifier_stack, value| {
            args.max_memory = Some(parse_number(value)?);
            Ok(())
        });

    parser
        .declare()
        .long("no-growable-memory")
        .help("Set maximum size of the linear memory to its initial size")
        .execute(|args, _modifier_stack| {
            args.no_growable_memory = true;
            Ok(())
        });

    parser
        .declare()
        .long("growable-table")
        .help("Remove maximum size from function table, allowing table to grow")
        .execute(|args, _modifier_stack| {
            args.growable_table = true;
            Ok(())
        });

    parser
        .declare()
        .long("shared-memory")
        .help("Use shared linear memory")
        .execute(|args, _modifier_stack| {
            args.shared_memory = true;
            Ok(())
        });

    parser
        .declare_with_optional_param()
        .long("import-memory")
        .help("Import the module's memory from <module>,<name> (default \"env\",\"memory\")")
        .execute(|args, _modifier_stack, value| {
            let (module, name) = match value {
                None => (DEFAULT_MEMORY_IMPORT_MODULE, DEFAULT_MEMORY_IMPORT_NAME),
                Some(value) => value
                    .split_once(',')
                    // wasm-ld treats a comma-less value as the name, module defaults to `env`.
                    .unwrap_or((DEFAULT_MEMORY_IMPORT_MODULE, value)),
            };
            args.import_memory = Some((module.to_owned(), name.to_owned()));
            Ok(())
        });

    parser
        .declare_with_param()
        .prefix("O")
        .execute(|_args, _modifier_stack, _value|
        // We don't use opt-level for now.
        Ok(()));

    parser
        .declare()
        .long("strip-all")
        .short("s")
        .help("Strip all symbols")
        .execute(|args, _modifier_stack| {
            args.strip_all = true;
            Ok(())
        });

    parser
        .declare()
        .long("strip-debug")
        .short("S")
        .help("Strip debug info")
        .execute(|args, _modifier_stack| {
            args.strip_debug = true;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("keep-section")
        .help("Preserve a section when --strip-all is given")
        .execute(|args, _modifier_stack, value| {
            args.keep_sections.push(value.to_owned());
            Ok(())
        });

    parser
        .declare()
        .long("demangle")
        .help("Demangle symbol names (default)")
        .execute(|args, _modifier_stack| {
            args.common_mut().demangle = true;
            Ok(())
        });

    parser
        .declare()
        .long("no-demangle")
        .help("Disable symbol demangling")
        .execute(|args, _modifier_stack| {
            args.common_mut().demangle = false;
            Ok(())
        });

    parser
        .declare()
        .long("help")
        .help("Show this help message")
        .execute(|_args, _modifier_stack| setup_argument_parser().print_help_and_exit(""));

    parser
        .declare()
        .long("version")
        .help("Show version information and exit")
        .execute(|args, _modifier_stack| {
            args.common.version_mode = VersionMode::ExitAfterPrint;
            Ok(())
        });

    parser
        .declare()
        .short("v")
        .short("V")
        .help("Print version and continue linking if object files are specified")
        .execute(|args, _modifier_stack| {
            args.common.version_mode = VersionMode::Verbose;
            Ok(())
        });

    parser
        .declare()
        .long("merge-data-segments")
        .help("Merge data segments (default)")
        .execute(|args, _modifier_stack| {
            args.merge_data_segments = true;
            Ok(())
        });

    parser
        .declare()
        .long("no-merge-data-segments")
        .help("Disable data segment merging")
        .execute(|args, _modifier_stack| {
            args.merge_data_segments = false;
            Ok(())
        });

    super::declare_common_args(&mut parser);

    parser
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Args;

    fn parse_args<'a>(args: impl IntoIterator<Item = &'a str>) -> WasmArgs {
        let mut wasm_args = WasmArgs::new().unwrap();
        Args::parse(&mut wasm_args, args.into_iter(), &crate::fs::OsFileSystem).unwrap();
        wasm_args
    }

    #[test]
    fn parse_export_space_and_equals() {
        let args = parse_args(["--export", "foo", "--export=bar", "-o", "out.wasm"]);
        assert_eq!(args.export_symbols, ["foo", "bar"]);
        assert_eq!(Args::force_export_symbol_names(&args), ["foo", "bar"]);
    }

    #[test]
    fn export_is_not_treated_as_input_path() {
        let args = parse_args(["--export", "__main_void", "-o", "out.wasm"]);
        assert_eq!(args.export_symbols, ["__main_void"]);
        assert_eq!(args.common.inputs, []);
    }

    #[test]
    fn export_if_defined() {
        let args = parse_args([
            "--export-if-defined",
            "foo",
            "--export=bar",
            "--export-if-defined=baz",
            "-o",
            "out.wasm",
        ]);

        assert_eq!(args.export_symbols, ["foo", "bar", "baz"]);
        assert_eq!(args.required_export_symbols, ["bar"]);
        assert_eq!(
            Args::export_archive_root_names(&args),
            ["foo", "bar", "baz"]
        );
        assert_eq!(
            Args::force_export_symbol_names(&args),
            ["foo", "bar", "baz"]
        );
    }

    #[test]
    fn keep_section_repeats() {
        let mut args = parse_args([
            "--keep-section=target_features",
            "--keep-section",
            "name",
            "-keep-section=producers",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.keep_sections, ["target_features", "name", "producers"]);
        assert!(args.emit_stripped_section("name"));
        args.strip_all = true;
        assert!(args.emit_stripped_section("name"));
        assert!(args.emit_stripped_section("target_features"));
        assert!(!args.emit_stripped_section(".debug_info"));
    }

    #[test]
    fn extra_features() {
        assert_eq!(
            parse_args(["--extra-features=foo,bar", "-o", "out.wasm"]).extra_features,
            ["foo", "bar"]
        );
        assert_eq!(
            parse_args(["--extra-features=a", "--extra-features=b", "-o", "out.wasm"])
                .extra_features,
            ["b"]
        );
        assert_eq!(
            parse_args(["--extra-features=", "-o", "out.wasm"]).extra_features,
            Vec::<String>::new()
        );
    }

    #[test]
    fn import_memory() {
        assert_eq!(
            parse_args(["--import-memory", "-o", "out.wasm"]).import_memory,
            Some((
                DEFAULT_MEMORY_IMPORT_MODULE.to_owned(),
                DEFAULT_MEMORY_IMPORT_NAME.to_owned()
            ))
        );
        assert_eq!(
            parse_args(["--import-memory=foo,bar", "-o", "out.wasm"]).import_memory,
            Some(("foo".to_owned(), "bar".to_owned()))
        );
        assert_eq!(
            parse_args(["--import-memory=foo", "-o", "out.wasm"]).import_memory,
            Some((DEFAULT_MEMORY_IMPORT_MODULE.to_owned(), "foo".to_owned()))
        );
    }

    #[test]
    fn unresolved_symbols_policy() {
        let args = parse_args(["-o", "out.wasm"]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Error);
        assert!(!args.import_undefined);

        let args = parse_args(["--unresolved-symbols=ignore-all", "-o", "out.wasm"]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Ignore);
        assert!(!args.import_undefined);

        let args = parse_args(["--unresolved-symbols=report-all", "-o", "out.wasm"]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Error);

        let args = parse_args([
            "--unresolved-symbols=report-all",
            "--warn-unresolved-symbols",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Warn);

        let args = parse_args([
            "--warn-unresolved-symbols",
            "--unresolved-symbols=report-all",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Warn);

        let args = parse_args([
            "--warn-unresolved-symbols",
            "--unresolved-symbols=ignore-all",
            "--error-unresolved-symbols",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Ignore);

        let args = parse_args([
            "--unresolved-symbols=ignore-all",
            "--unresolved-symbols=report-all",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Error);

        let args = parse_args([
            "--unresolved-symbols=report-all",
            "--unresolved-symbols=ignore-all",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Ignore);

        let args = parse_args([
            "--allow-undefined",
            "--unresolved-symbols=report-all",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Ignore);
        assert!(args.import_undefined);

        let args = parse_args([
            "--unresolved-symbols=report-all",
            "--allow-undefined",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Ignore);
        assert!(args.import_undefined);

        let args = parse_args(["--unresolved-symbols=import-dynamic", "-o", "out.wasm"]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Error);
        assert!(args.import_undefined);

        let args = parse_args([
            "--unresolved-symbols=import-dynamic",
            "--warn-unresolved-symbols",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Error);

        let args = parse_args([
            "--unresolved-symbols=import-dynamic",
            "--warn-unresolved-symbols",
            "--unresolved-symbols=report-all",
            "-o",
            "out.wasm",
        ]);
        assert_eq!(args.unresolved_symbols, UnresolvedSymbols::Warn);
    }

    #[test]
    fn invalid_unresolved_symbols_value() {
        let mut args = WasmArgs::new().unwrap();
        let error = Args::parse(
            &mut args,
            ["--unresolved-symbols=bogus", "-o", "out.wasm"].into_iter(),
            &crate::fs::OsFileSystem,
        )
        .unwrap_err();
        let error = error.to_string();
        assert!(
            error.contains("unknown --unresolved-symbols value: bogus"),
            "{error}"
        );
    }
}
