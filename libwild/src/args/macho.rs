use crate::FileSystem;
use crate::alignment::MACHO_PAGE_ALIGNMENT;
use crate::args::ArgumentParser;
use crate::args::CommonArgs;
use crate::args::Input;
use crate::args::InputSpec;
use crate::args::Modifiers;
use crate::args::VersionMode;
use crate::bail;
use crate::ensure;
use crate::error::Context;
use crate::error::Result;
use crate::platform;
use crate::platform::Args;
use itertools::Itertools;
use itertools::repeat_n;
use object::macho::Version;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug)]
pub struct MachOArgs {
    pub(crate) common: super::CommonArgs,

    pub(crate) platform_version: Option<PlatformVersion>,
    pub(crate) sysroot: Option<Box<Path>>,
    pub(crate) lib_search_path: Vec<Box<Path>>,
    /// Explicit -F paths, before sysroot resolution and platform defaults.
    pub(crate) framework_search_path: Vec<Box<Path>>,
    pub(crate) plugin_path: Option<String>,
    pub(crate) dead_strip_dylibs: bool,
    pub(crate) function_starts: bool,
    pub(crate) data_in_code_info: bool,
    pub(crate) headerpad_max_install_names: bool,
    pub(crate) entry: String,
    pub(crate) dylib: bool,
    pub(crate) install_name: Option<String>,
    pub(crate) current_version: SemanticVersion,
    pub(crate) compatibility_version: SemanticVersion,
    pub(crate) rpaths: Vec<String>,
    pub(crate) export_list_paths: Vec<PathBuf>,
    pub(crate) merge_cstring_literals: bool,
    pub(crate) sectcreate: Vec<SectCreate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SectCreate {
    segname: String,
    sectname: String,
    path: PathBuf,
    object: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SemanticVersion(Version);
impl SemanticVersion {
    pub(crate) fn try_from(value: &str) -> Result<Self> {
        let mut parts = value.split('.').collect_vec();
        ensure!(
            !parts.is_empty() && parts.len() <= 3,
            "Wrong number of components: {}",
            value
        );
        parts.extend(repeat_n("0", 3 - parts.len()));

        Ok(Self(Version::new(
            parts[0].parse()?,
            parts[1].parse()?,
            parts[2].parse()?,
        )))
    }

    pub(crate) fn get(&self) -> Version {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlatformVersion {
    pub(crate) platform: String,
    pub(crate) minimum_version: SemanticVersion,
    pub(crate) sdk_version: SemanticVersion,
}

const SILENTLY_IGNORED_FLAGS: &[&str] = &[
    "no_deduplicate",
    "search_paths_first",
    "no_warn_duplicate_libraries",
    // Mach-O appears to always demangle symbols.
    "demangle",
    "dynamic",
    // __init_offsets is emitted by default
    "init_offsets",
    // TODO: Implement -dead_strip: https://github.com/wild-linker/wild/issues/2069
    "dead_strip",
];

const IGNORED_FLAGS: &[&str] = &["export_dynamic"];

impl MachOArgs {
    pub(crate) fn dylib_install_name(&self) -> &[u8] {
        self.install_name.as_ref().map_or_else(
            || self.common.output.as_os_str().as_encoded_bytes(),
            |name| name.as_bytes(),
        )
    }

    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            common: CommonArgs::from_env()?,
            ..Default::default()
        })
    }
}

impl Default for MachOArgs {
    fn default() -> Self {
        Self {
            common: CommonArgs::default(),
            platform_version: None,
            sysroot: None,
            lib_search_path: Vec::new(),
            framework_search_path: Vec::new(),
            plugin_path: None,
            dead_strip_dylibs: false,
            function_starts: true,
            data_in_code_info: true,
            headerpad_max_install_names: false,
            entry: "_main".to_owned(),
            dylib: false,
            install_name: None,
            current_version: SemanticVersion(Version(0)),
            compatibility_version: SemanticVersion(Version(0)),
            sectcreate: Vec::new(),
            rpaths: Vec::new(),
            export_list_paths: Vec::new(),
            merge_cstring_literals: true,
        }
    }
}

impl MachOArgs {
    fn load_sectcreate_files(&mut self, file_system: &impl FileSystem) -> Result {
        use crate::fs::InputFileData;

        for sc in &mut self.sectcreate {
            let path = self.common.resolve_input_path(&sc.path);
            let (input, _) = file_system.open_input(&path, false).with_context(|| {
                format!("Failed to read -sectcreate file `{}`", sc.path.display())
            })?;
            sc.object =
                crate::macho::build_sectcreate_object(&sc.segname, &sc.sectname, input.bytes())
                    .with_context(|| {
                        format!("Failed to create section from `{}`", sc.path.display())
                    })?;
        }
        Ok(())
    }
}

impl platform::Args for MachOArgs {
    fn synthetic_objects(&self) -> impl Iterator<Item = (&Path, &[u8])> {
        self.sectcreate
            .iter()
            .map(|sc| (sc.path.as_path(), sc.object.as_slice()))
    }

    fn parse<S, I>(&mut self, input: I, file_system: &impl FileSystem) -> Result
    where
        S: AsRef<str>,
        I: Iterator<Item = S>,
    {
        parse(self, input, file_system)?;
        self.load_sectcreate_files(file_system)
    }

    fn should_strip_debug(&self) -> bool {
        todo!()
    }

    fn should_strip_all(&self) -> bool {
        false
    }

    fn entry_point<'a>(
        &'a self,
        _linker_script_entry: Option<&'a [u8]>,
    ) -> platform::EntryPoint<'a> {
        if self.dylib {
            platform::EntryPoint::None
        } else {
            platform::EntryPoint::Symbol(self.entry.as_bytes())
        }
    }

    fn lib_search_path(&self) -> &[Box<std::path::Path>] {
        &self.lib_search_path
    }

    fn resolve_framework_search_path(&self, file_system: &impl FileSystem) -> Vec<Box<Path>> {
        let mut paths = self.framework_search_path.clone();
        if let Some(sysroot) = self.sysroot.as_deref() {
            for path in &mut paths {
                if let Ok(relative) = path.strip_prefix("/") {
                    let rooted = sysroot.join(relative);
                    // Match other linkers - an existing SDK directory replaces the host directory,
                    // even when it doesn't contain the requested framework.
                    if file_system.is_dir(&self.common.resolve_input_path(&rooted)) {
                        *path = rooted.into_boxed_path();
                    }
                }
            }
        }

        // Standard paths always use the sysroot, without falling back to host directories.
        let root = self.sysroot.as_deref().unwrap_or(Path::new("/"));
        paths.extend(
            ["Library/Frameworks", "System/Library/Frameworks"]
                .map(|path| root.join(path).into_boxed_path()),
        );
        paths
    }

    fn common(&self) -> &crate::args::CommonArgs {
        &self.common
    }

    fn common_mut(&mut self) -> &mut crate::args::CommonArgs {
        &mut self.common
    }

    fn sysroot(&self) -> Option<&Path> {
        self.sysroot.as_deref()
    }

    fn export_list_paths(&self) -> impl Iterator<Item = &Path> {
        self.export_list_paths.iter().map(PathBuf::as_path)
    }

    fn should_gc_sections(&self) -> bool {
        // TODO: Implement Mach-O GC: https://github.com/wild-linker/wild/issues/2069
        false
    }

    fn should_export_all_dynamic_symbols(&self) -> bool {
        true
    }

    fn should_export_dynamic(&self, _lib_name: &[u8]) -> bool {
        true
    }

    fn loadable_segment_alignment(&self) -> crate::alignment::Alignment {
        MACHO_PAGE_ALIGNMENT
    }

    fn should_merge_sections(&self) -> bool {
        self.merge_cstring_literals
    }

    fn should_output_executable(&self) -> bool {
        !self.dylib
    }

    fn is_ignored_flag(&self, flag: &str) -> bool {
        IGNORED_FLAGS.contains(&flag)
    }
}

// Parse the supplied input arguments, which should not include the program name.
pub(crate) fn parse<S: AsRef<str>, I: Iterator<Item = S>>(
    args: &mut MachOArgs,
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

    Ok(())
}

// TODO: apparently the Mach-O system linker support neither long variants nor the prefixed
// variants.
fn setup_argument_parser() -> ArgumentParser<MachOArgs> {
    let mut parser = ArgumentParser::<MachOArgs>::new();

    parser
        .declare()
        .long("dylib")
        .help("Emit a dynamic library")
        .execute(|args, _| {
            args.dylib = true;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("install_name")
        .help("Set the dynamic library install name")
        .execute(|args, _, value| {
            args.install_name = Some(value.to_owned());
            Ok(())
        });

    parser
        .declare_with_param()
        .long("current_version")
        .help("Set the dynamic library current version (default: 0.0.0)")
        .execute(|args, _, value| {
            args.current_version = SemanticVersion::try_from(value)
                .with_context(|| format!("Invalid -current_version: {value}"))?;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("compatibility_version")
        .help("Set the dynamic library compatibility version (default: 0.0.0)")
        .execute(|args, _, value| {
            args.compatibility_version = SemanticVersion::try_from(value)
                .with_context(|| format!("Invalid -compatibility_version: {value}"))?;
            Ok(())
        });

    parser
        .declare_with_param()
        .long("exported_symbols_list")
        .help("Restrict exported symbols to patterns listed in a file")
        .execute(|args, _, value| {
            args.common_mut().save_dir.handle_file(value);
            args.export_list_paths.push(PathBuf::from(value));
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
        .declare_with_param()
        .short("e")
        .help("Set the entry point symbol")
        .execute(|args, _modifier_stack, value| {
            args.entry = value.to_owned();
            Ok(())
        });

    parser
        .declare_with_param()
        .prefix("arch")
        .help("Set target architecture")
        .sub_option("arm64", "AArch64 Mach-O target", |_, _| Ok(()))
        .execute(|_, _modifier_stack, value| {
            bail!("-arch {value} is not yet supported");
        });
    parser
        .declare_with_three_params()
        .long("platform_version")
        .help("Set deployment target and the SDK version")
        .execute(
            |args, _modifier_stack, platform, minimum_version, sdk_version| {
                ensure!(
                    platform == "macos",
                    "'macos' expected for '-platform_version' argument"
                );
                args.platform_version = Some(PlatformVersion {
                    platform: platform.to_owned(),
                    minimum_version: SemanticVersion::try_from(minimum_version)
                        .context("cannot parse minimum_version")?,
                    sdk_version: SemanticVersion::try_from(sdk_version)
                        .context("cannot parse sdk_version")?,
                });
                Ok(())
            },
        );
    parser
        .declare_with_three_params()
        .short("sectcreate")
        .help("Create a section from the contents of a file")
        .execute(|args, _modifier_stack, segname, sectname, file| {
            args.common_mut().save_dir.handle_file(file);
            args.sectcreate.push(SectCreate {
                segname: segname.to_owned(),
                sectname: sectname.to_owned(),
                path: PathBuf::from(file),
                object: Vec::new(),
            });
            Ok(())
        });
    parser
        .declare_with_param()
        .short("rpath")
        .help("Add a path to the runpath search paths")
        .execute(|args, _modifier_stack, value| {
            // Like ld64, ignore repeated paths.
            if !args.rpaths.iter().any(|rpath| rpath == value) {
                args.rpaths.push(value.to_owned());
            }
            Ok(())
        });
    parser
        .declare_with_param()
        .long("syslibroot")
        .help("Set system root")
        .execute(|args, _modifier_stack, value| {
            args.common_mut().save_dir.handle_file(value);
            let sysroot = Path::new(value);
            // TODO: handle properly
            args.lib_search_path = vec![sysroot.join("usr/lib").into_boxed_path()];
            args.sysroot = Some(sysroot.into());
            Ok(())
        });
    parser
        .declare_with_param()
        .long("lto_library")
        .help("Load plugin")
        .execute(|args, _modifier_stack, value| {
            args.plugin_path = Some(value.to_owned());
            Ok(())
        });
    parser
        .declare_with_param()
        .short("mllvm")
        .help("Pass an LLVM option")
        .execute(|args, _modifier_stack, value| match value {
            "-enable-linkonceodr-outlining" => Ok(()),
            _ => args.warn_unsupported(&format!("-mllvm {value}")),
        });
    parser
        .declare_with_param()
        .prefix("F")
        .help("Add directory to framework search path")
        .execute(|args, _modifier_stack, value| {
            // Resolved framework paths are emitted separately.
            args.common_mut().save_dir.omit_argument();

            args.framework_search_path.push(Box::from(Path::new(value)));
            Ok(())
        });
    parser
        .declare_with_param()
        .long("framework")
        .help("Link with framework")
        .execute(|args, modifier_stack, value| {
            args.common_mut().inputs.push(Input {
                spec: InputSpec::Framework(Box::from(value)),
                modifiers: *modifier_stack.last().unwrap(),
            });
            Ok(())
        });
    parser
        .declare_with_param()
        .prefix("L")
        .help("Add directory to library search path")
        .execute(|args, _modifier_stack, value| {
            args.common_mut().save_dir.handle_input(value);
            args.lib_search_path.push(Box::from(Path::new(value)));
            Ok(())
        });

    parser
        .declare_with_param()
        .prefix("O")
        .help("Set the optimization level")
        .execute(|args, _modifier_stack, value| {
            ensure!(
                matches!(value, "0" | "1" | "2" | "3"),
                "Unsupported optimization level: -O{value}"
            );
            args.merge_cstring_literals = value != "0";
            Ok(())
        });
    parser
        .declare_with_param()
        .prefix("l")
        .help("Link with library")
        .sub_option_with_value(
            ":filename",
            "Link with specific file",
            |args, modifier_stack, value| {
                let stripped = value.strip_prefix(':').unwrap_or(value);
                let spec = InputSpec::File(Box::from(Path::new(stripped)));
                args.common_mut().inputs.push(Input {
                    spec,
                    modifiers: *modifier_stack.last().unwrap(),
                });
                Ok(())
            },
        )
        .sub_option_with_value(
            "libname",
            "Link with library libname.dylib or libname.a",
            |args, modifier_stack, value| {
                let spec = InputSpec::Lib(Box::from(value));
                args.common_mut().inputs.push(Input {
                    spec,
                    modifiers: *modifier_stack.last().unwrap(),
                });
                Ok(())
            },
        )
        .execute(|args, modifier_stack, value| {
            args.common_mut().inputs.push(Input {
                spec: InputSpec::from_library_arg(value),
                modifiers: *modifier_stack.last().unwrap(),
            });
            Ok(())
        });

    parser
        .declare()
        .long("dead_strip_dylibs")
        .execute(|args, _modifier_stack| {
            args.dead_strip_dylibs = true;
            Ok(())
        });

    parser
        .declare()
        .long("function_starts")
        .help("Emit a table of function start addresses (default)")
        .execute(|args, _modifier_stack| {
            args.function_starts = true;
            Ok(())
        });

    parser
        .declare()
        .long("no_function_starts")
        .help("Do not emit a table of function start addresses")
        .execute(|args, _modifier_stack| {
            args.function_starts = false;
            Ok(())
        });

    parser
        .declare()
        .long("data_in_code_info")
        .help("Emit a table of data regions in code, such as jump tables (default)")
        .execute(|args, _modifier_stack| {
            args.data_in_code_info = true;
            Ok(())
        });

    parser
        .declare()
        .long("no_data_in_code_info")
        .help("Do not emit a table of data regions in code")
        .execute(|args, _modifier_stack| {
            args.data_in_code_info = false;
            Ok(())
        });

    parser
        .declare()
        .long("headerpad_max_install_names")
        .help("Reserve extra space so all load command paths can be expanded to MAXPATHLEN via install_name_tool")
        .execute(|args, _modifier_stack| {
            args.headerpad_max_install_names = true;
            Ok(())
        });

    // The option declaration cannot be moved to declare_common_args as other platforms
    // use `prefix("o")`.
    parser
        .declare_with_param()
        .long("output")
        .short("o")
        .help("Set the output filename")
        .execute(|args, _modifier_stack, value| {
            args.common_mut().save_dir.handle_output(value);
            args.common_mut().output = Arc::from(Path::new(value));
            Ok(())
        });

    super::declare_common_args(&mut parser);

    add_silently_ignored_flags(&mut parser);

    parser
}

fn add_silently_ignored_flags(parser: &mut ArgumentParser<MachOArgs>) {
    for flag in SILENTLY_IGNORED_FLAGS {
        let mut declaration = parser.declare();
        declaration = declaration.long(flag);
        declaration.execute(|_args, _modifier_stack| Ok(()));
    }
}

#[cfg(test)]
mod tests {
    use super::MachOArgs;
    use super::PlatformVersion;
    use crate::args::InputSpec;
    use crate::args::macho::SemanticVersion;
    use crate::platform::Args as _;
    use object::macho::Version;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::Mutex;

    const INPUT1: &[&str] = &[
        "-arch",
        "arm64",
        "-lto_library",
        "/foo/bar/libLTO.dylib",
        "-no_deduplicate",
        "-platform_version",
        "macos",
        "14.0",
        "15.16.17",
        "-demangle",
        "-syslibroot",
        "/foo/bar",
        "-mllvm",
        "-enable-linkonceodr-outlining",
        "-o",
        "a.out",
        "-L/foo/lib",
        "-L",
        "/bar/lib",
        "-F/foo/frameworks",
        "-F",
        "/bar/frameworks",
        "-framework",
        "CoreFoundation",
        "main.o",
        "-lc++",
        "-dead_strip",
        "-search_paths_first",
        "-no_warn_duplicate_libraries",
        "-headerpad_max_install_names",
    ];

    fn input1_assertions(args: &MachOArgs) {
        assert_eq!(
            args.platform_version,
            Some(PlatformVersion {
                platform: "macos".to_owned(),
                minimum_version: SemanticVersion(Version::new(14, 0, 0)),
                sdk_version: SemanticVersion(Version::new(15, 16, 17)),
            })
        );
        assert!(args.common.demangle);
        assert_eq!(args.sysroot, Some(Box::from(Path::new("/foo/bar"))));
        assert!(args.common.inputs.iter().any(|i| match &i.spec {
            InputSpec::File(f) => f.as_ref() == Path::new("main.o"),
            InputSpec::Memory { .. }
            | InputSpec::Lib(_)
            | InputSpec::Search(_)
            | InputSpec::Framework(_) => false,
        }));
        assert!(args.common.inputs.iter().any(|i| match &i.spec {
            InputSpec::Lib(f) => f.as_ref() == "c++",
            InputSpec::Memory { .. }
            | InputSpec::File(_)
            | InputSpec::Search(_)
            | InputSpec::Framework(_) => false,
        }));
        assert!(args.common.inputs.iter().any(|i| match &i.spec {
            InputSpec::Framework(f) => f.as_ref() == "CoreFoundation",
            InputSpec::Memory { .. }
            | InputSpec::File(_)
            | InputSpec::Lib(_)
            | InputSpec::Search(_) => false,
        }));
        assert!(
            args.lib_search_path
                .iter()
                .any(|p| p.as_ref() == Path::new("/foo/lib"))
        );
        assert_eq!(
            args.framework_search_path
                .iter()
                .map(|path| path.as_ref())
                .collect::<Vec<_>>(),
            [Path::new("/foo/frameworks"), Path::new("/bar/frameworks")]
        );
        assert!(
            args.lib_search_path
                .iter()
                .any(|p| p.as_ref() == Path::new("/bar/lib"))
        );
        assert_eq!(args.plugin_path, Some("/foo/bar/libLTO.dylib".to_owned()));
        assert!(args.headerpad_max_install_names);
    }

    #[test]
    fn dylib_version_arguments() {
        let args = MachOArgs::default();
        assert_eq!(args.current_version.get(), Version(0));
        assert_eq!(args.compatibility_version.get(), Version(0));

        for (value, expected) in [
            ("0", Version(0)),
            ("3", Version::new(3, 0, 0)),
            ("3.2", Version::new(3, 2, 0)),
            ("3.2.1", Version::new(3, 2, 1)),
            ("65535.255.255", Version::new(65535, 255, 255)),
        ] {
            for option in ["-current_version", "-compatibility_version"] {
                let mut args = MachOArgs::default();
                args.parse(["-dylib", option, value].iter(), &crate::fs::OsFileSystem)
                    .unwrap();
                if option == "-current_version" {
                    assert_eq!(args.current_version.get(), expected);
                    assert_eq!(args.compatibility_version.get(), Version(0));
                } else {
                    assert_eq!(args.current_version.get(), Version(0));
                    assert_eq!(args.compatibility_version.get(), expected);
                }
            }
        }
    }

    #[test]
    fn invalid_dylib_versions() {
        for option in ["-current_version", "-compatibility_version"] {
            for value in [
                "", "abc", "-1", "1.", "1..2", "1.2.3.4", "65536", "1.256", "1.2.256",
            ] {
                let mut args = MachOArgs::default();
                let error = args
                    .parse(["-dylib", option, value].iter(), &crate::fs::OsFileSystem)
                    .unwrap_err();
                assert!(
                    error
                        .to_string()
                        .contains(&format!("Invalid {option}: {value}")),
                    "{error:?}"
                );
            }
            let mut args = MachOArgs::default();
            assert!(
                args.parse(["-dylib", option].iter(), &crate::fs::OsFileSystem)
                    .is_err()
            );
        }
    }

    #[test]
    fn multiple_export_lists() {
        let mut args = MachOArgs::new().unwrap();
        args.parse(
            [
                "-exported_symbols_list",
                "first.txt",
                "--exported_symbols_list",
                "second.txt",
                "-exported_symbols_list",
                "first.txt",
            ]
            .iter(),
            &crate::fs::OsFileSystem,
        )
        .unwrap();
        assert_eq!(
            args.export_list_paths().collect::<Vec<_>>(),
            [
                Path::new("first.txt"),
                Path::new("second.txt"),
                Path::new("first.txt"),
            ]
        );
    }

    #[test]
    fn test_parse_inline_only_options() {
        let mut args = MachOArgs::new().unwrap();
        let warnings = Arc::new(Mutex::new(Vec::new()));
        let warnings_clone = warnings.clone();
        args.common.warning_callback = Box::new(move |warning| {
            warnings_clone
                .lock()
                .unwrap()
                .push(warning.warning().to_owned());
        });
        args.parse(INPUT1.iter(), &crate::fs::OsFileSystem).unwrap();
        input1_assertions(&args);
        assert!(warnings.lock().unwrap().is_empty());
    }

    #[test]
    fn optimization_level_controls_string_merging() {
        for (flag, expected) in [("-O0", false), ("-O1", true), ("-O2", true), ("-O3", true)] {
            let mut args = MachOArgs::default();
            args.parse([flag].into_iter(), &crate::fs::OsFileSystem)
                .unwrap();
            assert_eq!(args.should_merge_sections(), expected, "flag {flag}");
        }
    }

    #[test]
    fn string_merging_is_enabled_by_default_and_last_optimization_level_wins() {
        let mut args = MachOArgs::default();
        assert!(args.should_merge_sections());

        args.parse(["-O1", "-O0"].into_iter(), &crate::fs::OsFileSystem)
            .unwrap();
        assert!(!args.should_merge_sections());

        args.parse(["-O0", "-O3"].into_iter(), &crate::fs::OsFileSystem)
            .unwrap();
        assert!(args.should_merge_sections());
    }
}
