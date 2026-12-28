//! Code for figuring out what input files we need to read then mapping them into memory.

use crate::FileSystem;
use crate::InputFileData;
use crate::archive;
use crate::archive::ArchiveEntry;
use crate::archive::ArchiveIterator;
use crate::archive::EntryMeta;
use crate::args::CommonArgs;
use crate::args::Input;
use crate::args::InputSpec;
use crate::args::Modifiers;
use crate::bail;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Error;
use crate::error::Result;
use crate::file_kind::FileKind;
use crate::linker_script::LinkerScript;
use crate::lto::LtoBackend;
use crate::lto::LtoInputInfo;
use crate::macho_stub_library::DefinedStubLibrary;
use crate::macho_stub_library::parse_defined_library;
use crate::parsing::ParsedInputObject;
use crate::platform;
use crate::platform::Args;
use crate::platform::ObjectFile as _;
use crate::platform::Platform;
use crate::platform::Symbol as _;
use crate::timing_phase;
use crate::verbose_timing_phase;
use bumpalo_herd::Herd;
use bumpalo_herd::Member;
use colosseum::sync::Arena;
use crossbeam_queue::SegQueue;
use hashbrown::HashMap;
use hashbrown::HashSet;
use itertools::Itertools as _;
use rayon::Scope;
use rayon::iter::IndexedParallelIterator;
use rayon::iter::IntoParallelIterator;
use rayon::iter::IntoParallelRefIterator;
use rayon::iter::ParallelIterator;
use std::fmt::Display;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use thread_local::ThreadLocal;

pub(crate) struct FileLoader<'data, F: FileSystem> {
    /// The files that we've loaded so far.
    pub(crate) loaded_files: Vec<&'data InputFile<F::Input>>,

    /// Indices into `loaded_files` of inputs that are the same file as the output.
    inputs_replaced_by_output: Vec<usize>,

    /// Whether we have at least one input file that is a dynamic object.
    pub(crate) has_dynamic: bool,

    /// Effective framework directories, shared by input lookup and reproducer generation.
    pub(crate) resolved_framework_search_path: Vec<Box<Path>>,

    /// Prefix for input paths, before virtual-root mapping.
    pub(crate) logical_sysroot: Option<PathBuf>,

    physical_sysroot: Option<PathBuf>,

    pub(crate) resolved_lib_search_path: Vec<Box<Path>>,

    inputs_arena: &'data Arena<InputFile<F::Input>>,

    script_paths: &'data Arena<PathBuf>,

    // File system used for reading and writing of the data.
    file_system: Arc<F>,
}

#[derive(Default)]
pub(crate) struct LoadedInputs<'data, P: Platform> {
    /// The results of parsing all the input files and archive entries. We defer checking for
    /// success until later, since otherwise a parse error would mean that the save-dir mechanism
    /// wouldn't capture all the input files.
    pub(crate) objects: Vec<Result<&'data mut ParsedInputObject<'data, P>>>,

    pub(crate) linker_scripts: Vec<InputLinkerScript<'data>>,

    pub(crate) stub_libraries: Vec<LoadedStubLibrary<'data>>,

    pub(crate) lto_objects: Vec<Result<Box<LtoInputInfo<'data>>>>,
}

pub(crate) struct LoadedStubLibrary<'data> {
    pub(crate) input: InputRef<'data>,
    pub(crate) defined_symbols: DefinedStubLibrary<'data>,
}

pub(crate) struct InputBytes<'data> {
    pub(crate) input: InputRef<'data>,
    pub(crate) kind: FileKind,
    pub(crate) data: &'data [u8],
    pub(crate) modifiers: Modifiers,
}

#[derive(Clone, Copy)]
pub(crate) struct ScriptData<'data> {
    pub(crate) raw: &'data [u8],
}

/// Identifies an input file. IDs start from 0 which is reserved for our prelude file.
#[derive(derive_more::Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[debug("file-{_0}")]
pub(crate) struct FileId(u32);

pub(crate) const PRELUDE_FILE_ID: FileId = FileId::new(0, 0);

#[derive(Debug)]
pub(crate) struct InputFile<D: InputFileData> {
    pub(crate) filename: PathBuf,

    /// The filename prior to path search and virtual-root mapping.
    original_filename: PathBuf,

    /// The path found by library search, retained for linker-script matching.
    searched_filename: Option<PathBuf>,

    pub(crate) modifiers: Modifiers,

    data: InputStorage<D>,
}

#[derive(Debug)]
enum InputStorage<D: InputFileData> {
    Empty,
    File(D),
    #[cfg(feature = "llvm-lto")]
    Llvm(crate::llvm_lto::Output),
}

// A type used for Type-erasure reasons.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InputFileRef<'data> {
    pub(crate) filename: &'data Path,
    original_filename: &'data Path,
    pub(crate) script_filename: &'data Path,
    pub(crate) thin_archive_filename: Option<&'data Path>,
    pub(crate) modifiers: Modifiers,
}

impl InputFileRef<'_> {
    #[cfg(test)]
    pub(crate) fn for_testing() -> Self {
        Self {
            filename: Path::new(""),
            original_filename: Path::new(""),
            script_filename: Path::new(""),
            thin_archive_filename: None,
            modifiers: Modifiers::default(),
        }
    }
}

impl<I: InputFileData> InputFile<I> {
    pub(crate) fn replacement(filename: PathBuf, data: I, modifiers: Modifiers) -> Self {
        Self {
            original_filename: filename.clone(),
            searched_filename: None,
            filename,
            modifiers,
            data: InputStorage::File(data),
        }
    }

    pub(crate) fn input_ref(&self) -> InputRef<'_> {
        InputRef {
            file: self.as_ref(),
            data: self.data(),
            entry: None,
        }
    }

    fn data(&self) -> &[u8] {
        match &self.data {
            InputStorage::Empty => &[],
            InputStorage::File(data) => data.bytes(),
            #[cfg(feature = "llvm-lto")]
            InputStorage::Llvm(output) => output.bytes(),
        }
    }

    pub(crate) fn storage(&self) -> Option<&I> {
        match &self.data {
            InputStorage::Empty => None,
            InputStorage::File(data) => Some(data),
            #[cfg(feature = "llvm-lto")]
            InputStorage::Llvm(_) => None,
        }
    }

    fn script_filename(&self) -> &Path {
        self.searched_filename
            .as_deref()
            .unwrap_or(&self.original_filename)
    }

    fn as_ref(&self) -> InputFileRef<'_> {
        InputFileRef {
            filename: &self.filename,
            original_filename: &self.original_filename,
            script_filename: self.script_filename(),
            thin_archive_filename: None,
            modifiers: self.modifiers,
        }
    }
}

/// Identifies an input object that may not be a regular file on disk, or may be an entry in an
/// archive.
#[derive(Clone, Copy)]
pub(crate) struct InputRef<'data> {
    pub(crate) file: InputFileRef<'data>,
    pub(crate) data: &'data [u8],
    pub(crate) entry: Option<archive::EntryMeta<'data>>,
}

#[derive(Debug)]
struct InputPath {
    /// An absolute path to the file if that makes sense for the FileSystem.
    absolute: PathBuf,

    /// The file as specified on the command line. In the case of an argument like -lfoo, this will
    /// be "libfoo.so".
    original: PathBuf,

    /// The path we found by searching. For files next to a linker script, we leave this
    /// unset and work out the path later, once we know which path to use for the script.
    searched: Option<PathBuf>,
}

#[derive(Debug)]
pub(crate) struct InputLinkerScript<'data> {
    pub(crate) script: LinkerScript<'data>,
    pub(crate) input_file: InputFileRef<'data>,
    /// Raw bytes of the script file. Used to compute line numbers from `AssertCommand::remainder`.
    pub(crate) script_bytes: &'data [u8],
}

struct TemporaryState<'data, 'paths, P: Platform, F: FileSystem> {
    args: &'data P::Args,
    lib_search_path: &'paths [Box<Path>],
    framework_search_path: &'paths [Box<Path>],
    logical_sysroot: Option<&'paths Path>,
    physical_sysroot: Option<&'paths Path>,
    has_plugin: bool,
    herd: &'data Herd,
    allocators: ThreadLocal<Member<'data>>,

    inputs_by_path: Mutex<HashMap<PathBuf, InputLoadInfo>>,

    next_file_load_index: AtomicUsize,

    files: SegQueue<LoadedFile<'data, P, F::Input>>,

    inputs_arena: &'data Arena<InputFile<F::Input>>,

    file_system: Arc<F>,
}

struct InputLoadInfo {
    index: FileLoadIndex,
    /// True if every request for this path uses --as-needed. Only applied to shared libraries.
    as_needed: bool,
}

struct LoadedFile<'data, P: Platform, I: InputFileData> {
    index: FileLoadIndex,
    state: LoadedFileState<'data, P, I>,
}

enum LoadedFileState<'data, P: Platform, I: InputFileData> {
    Loaded(&'data InputFile<I>, InputRecord<'data, P>),
    Archive(&'data InputFile<I>, Vec<InputRecord<'data, P>>),
    ThinArchive(Vec<ThinMember<'data, P, I>>),
    LinkerScript(&'data InputFile<I>, LoadedLinkerScriptState<'data>),
    StubLibrary(&'data InputFile<I>, DefinedStubLibrary<'data>),
    Error(Error),
}

struct ThinMember<'data, P: Platform, I: InputFileData> {
    file: &'data InputFile<I>,
    name: archive::Identifier<'data>,
    record: InputRecord<'data, P>,
}

enum InputRecord<'data, P: Platform> {
    Object(Result<&'data mut ParsedInputObject<'data, P>>),
    LtoInput(Box<UnclaimedLtoInput<'data>>),
}

struct UnclaimedLtoInput<'data> {
    input_ref: InputRef<'data>,
    file: Option<Arc<std::fs::File>>,
    kind: FileKind,
}

struct LoadedLinkerScriptState<'data> {
    inputs: Vec<ScriptInput>,
    script: InputLinkerScript<'data>,
}

struct ScriptInput {
    index: FileLoadIndex,

    // A script and the command line can use different paths for the same file.
    // EXCLUDE_FILE uses whichever path comes first in input order. Since we load files
    // in parallel, we can't just use the path we opened the file with.
    path: ScriptPath,
}

enum ScriptPath {
    RelativeToScript(PathBuf),
    Resolved(PathBuf),
}

/// A temporary ID for files that we loaded. Files specified on the command-line will have
/// deterministic values. Other files, e.g. those referenced by thin archives or linker scripts will
/// have non-deterministic values.
#[derive(Clone, Copy)]
struct FileLoadIndex(usize);

/// A request for a worker to open the specified input, mmap its contents and identify what type of
/// file it is. If it turns out to be a thin archive, then the referenced files are also loaded.
struct OpenFileRequest {
    file_index: FileLoadIndex,
    paths: InputPath,
    modifiers: Modifiers,

    /// The file that requested this file be opened. e.g. a linker script. In theory, we could have
    /// a chain of files where linker scripts reference linker scripts, but for simplicity, we only
    /// report the last file in the chain.
    referenced_by: Option<PathBuf>,
}

struct LoadedLinkerScript<'data> {
    script: InputLinkerScript<'data>,
    /// Physical directory of the script, already resolved through `--chroot`.
    directory: PathBuf,
    extra_inputs: Vec<Input>,
}

pub(crate) struct AuxiliaryFiles<'data> {
    pub(crate) version_script_data: Option<ScriptData<'data>>,
    pub(crate) export_list_data: Vec<(PathBuf, ScriptData<'data>)>,
    pub(crate) retain_symbols_data: Option<&'data str>,
}

impl<'data> AuxiliaryFiles<'data> {
    pub(crate) fn new<F: FileSystem>(
        args: &'data impl platform::Args,
        lib_search_path: &[Box<Path>],
        inputs_arena: &'data Arena<InputFile<F::Input>>,
        file_system: &F,
    ) -> Result<Self> {
        let resolve_script_path = |path: &Path| -> PathBuf {
            let resolved = args.common().resolve_input_path(path);

            if file_system.file_type(&resolved).is_ok() {
                resolved.into_owned()
            } else if let Some(found) =
                search_for_file(file_system, args.common(), lib_search_path, path)
            {
                found.physical
            } else {
                resolved.into_owned()
            }
        };

        Ok(Self {
            version_script_data: args
                .version_script_path()
                .map(|path| {
                    read_auxiliary_data(&resolve_script_path(path), inputs_arena, file_system)
                })
                .transpose()?,
            export_list_data: args
                .export_list_paths()
                .map(|path| {
                    let path = resolve_script_path(path);
                    let data = read_auxiliary_data(&path, inputs_arena, file_system)?;
                    Ok((path, data))
                })
                .collect::<Result<_>>()?,
            retain_symbols_data: args
                .retain_symbols_path()
                .map(|path| {
                    let path = args.common().resolve_input_path(path);
                    let data = read_auxiliary_data(&path, inputs_arena, file_system)?;
                    std::str::from_utf8(data.raw)
                        .with_context(|| format!("Invalid UTF-8 in `{}`", path.display()))
                })
                .transpose()?,
        })
    }
}

impl<'data, F: FileSystem> FileLoader<'data, F> {
    pub(crate) fn new(
        inputs_arena: &'data Arena<InputFile<F::Input>>,
        script_paths: &'data Arena<PathBuf>,
        file_system: Arc<F>,
    ) -> Self {
        Self {
            loaded_files: Vec::new(),
            inputs_replaced_by_output: Vec::new(),
            inputs_arena,
            script_paths,
            file_system,
            has_dynamic: false,
            resolved_framework_search_path: Vec::new(),
            logical_sysroot: None,
            physical_sysroot: None,
            resolved_lib_search_path: Vec::new(),
        }
    }

    pub(crate) fn is_in_sysroot(&self, path: &Path) -> bool {
        self.physical_sysroot.as_ref().is_some_and(|sysroot| {
            self.file_system
                .canonicalize(path)
                .is_ok_and(|path| path.starts_with(sysroot))
        })
    }

    #[cfg(feature = "llvm-lto")]
    pub(crate) fn generated_input(
        &self,
        output: crate::llvm_lto::Output,
        index: usize,
        args: &impl Args,
    ) -> Result<InputRef<'data>> {
        let path = if args.common().write_layout {
            let mut path = args.common().output.as_os_str().to_os_string();
            path.push(format!(".lto.{index}.o"));
            let path = self.file_system.absolute_path(Path::new(&path))?;
            self.file_system.write_auxiliary(&path, output.bytes())?;

            path
        } else {
            PathBuf::from(format!("<llvm-lto-{index}.o>"))
        };

        let file = self.inputs_arena.alloc(InputFile {
            original_filename: path.clone(),
            searched_filename: None,
            filename: path,
            modifiers: Modifiers::default(),
            data: InputStorage::Llvm(output),
        });

        Ok(InputRef {
            file: file.as_ref(),
            data: file.data(),
            entry: None,
        })
    }

    pub(crate) fn load_inputs<P: Platform>(
        &mut self,
        inputs: &[Input],
        args: &'data P::Args,
        plugin: &mut Option<LtoBackend<'data>>,
        herd: &'data Herd,
    ) -> Result<LoadedInputs<'data, P>> {
        timing_phase!("Open input files");

        self.logical_sysroot = args.sysroot().map(|path| {
            if args.common().chroot.is_some() {
                path.to_owned()
            } else {
                self.file_system
                    .canonicalize(path)
                    .unwrap_or_else(|_| path.to_owned())
            }
        });
        self.physical_sysroot = args
            .common()
            .resolve_physical_sysroot(self.logical_sysroot.as_deref(), self.file_system.as_ref())?;

        self.resolved_lib_search_path = args
            .lib_search_path()
            .iter()
            .map(|path| {
                args.resolve_sysroot_path(path, self.logical_sysroot.as_deref())
                    .unwrap_or_else(|| path.clone())
            })
            .collect();

        self.resolved_framework_search_path =
            args.resolve_framework_search_path(self.file_system.as_ref());

        let mut inputs_by_path: HashMap<PathBuf, InputLoadInfo> = HashMap::new();

        let mut initial_work = Vec::with_capacity(inputs.len());
        for input in inputs {
            let resolved_input = match &input.spec {
                InputSpec::File(path) => args
                    .resolve_sysroot_path(path, self.logical_sysroot.as_deref())
                    .map(|path| Input {
                        spec: InputSpec::File(path),
                        modifiers: input.modifiers,
                    }),
                _ => None,
            };
            let input = resolved_input.as_ref().unwrap_or(input);
            let path = input.path(
                args.common(),
                &self.resolved_lib_search_path,
                &self.resolved_framework_search_path,
                None,
                self.file_system.as_ref(),
            )?;
            inputs_by_path
                .entry(load_key(&path.absolute, self.file_system.as_ref()))
                .and_modify(|info| info.as_needed &= input.modifiers.as_needed)
                .or_insert_with(|| {
                    let file_index = FileLoadIndex(initial_work.len());

                    initial_work.push(OpenFileRequest {
                        file_index,
                        paths: path,
                        modifiers: input.modifiers,
                        referenced_by: None,
                    });

                    InputLoadInfo {
                        index: file_index,
                        as_needed: input.modifiers.as_needed,
                    }
                });
        }

        let temporary_state = TemporaryState {
            args,
            lib_search_path: &self.resolved_lib_search_path,
            framework_search_path: &self.resolved_framework_search_path,
            logical_sysroot: self.logical_sysroot.as_deref(),
            physical_sysroot: self.physical_sysroot.as_deref(),
            has_plugin: plugin.as_ref().is_some_and(LtoBackend::uses_embedded_ir),
            herd,
            allocators: ThreadLocal::new(),
            inputs_by_path: Mutex::new(inputs_by_path),
            next_file_load_index: AtomicUsize::new(initial_work.len()),
            files: SegQueue::new(),
            inputs_arena: self.inputs_arena,
            file_system: Arc::clone(&self.file_system),
        };

        // Open files, mmap them and identify their type from separate threads.
        rayon::scope(|scope| {
            initial_work.into_par_iter().for_each(|request| {
                temporary_state.process_and_record_open_file_request(request, scope);
            });
        });

        verbose_timing_phase!("Finalise open input files");

        // Put files into a deterministic order. That order will the order we'd find them if we just
        // processed command-line arguments in order, recursively processing any files that those
        // files pulled in.
        let mut files_by_index = Vec::new();
        files_by_index.resize_with(temporary_state.files.len(), || None);
        let inputs_by_path = temporary_state.inputs_by_path.into_inner().unwrap();
        for mut file in temporary_state.files {
            if let LoadedFileState::Loaded(_, InputRecord::Object(Ok(object))) = &mut file.state
                && object.is_dynamic()
            {
                let key = load_key(object.input.file.filename, self.file_system.as_ref());
                let as_needed = inputs_by_path[&key].as_needed;
                object.modifiers.as_needed = as_needed;
                object.input.file.modifiers.as_needed = as_needed;
            }
            let entry = &mut files_by_index[file.index.0];
            assert!(
                entry.is_none(),
                "Internal error: Multiple files with the same index"
            );
            *entry = Some(file.state);
        }
        let mut loaded = self.extract_all(&mut files_by_index, plugin)?;
        self.include_synthetic_objects(args, &mut loaded, herd, args.synthetic_objects(), false)?;
        Ok(loaded)
    }

    /// Must be called before the output is created, since that replaces these inputs.
    pub(crate) fn find_inputs_that_are_output(&mut self, output: &Path) -> Option<&'data Path> {
        let is_output = self.file_system.same_file_checker(output);
        self.inputs_replaced_by_output = self
            .loaded_files
            .iter()
            .enumerate()
            .filter(|(_, file)| file.storage().is_some_and(&is_output))
            .map(|(index, _)| index)
            .collect();
        self.inputs_replaced_by_output
            .first()
            .map(|&index| self.loaded_files[index].filename.as_path())
    }

    /// Checks that the modification timestamp on all our input files hasn't changed since we opened
    /// them. If they were modified while we were running, then we may fail with a SIGBUS if we try
    /// to access part of the file that's no longer there, however if we don't, then we may have
    /// read inconsistent data from the changed object, so we want to fail the link.
    pub(crate) fn verify_inputs_unchanged(&self) -> Result {
        timing_phase!("Verify inputs unchanged");

        self.loaded_files
            .par_iter()
            .enumerate()
            .try_for_each(|(index, file)| {
                // The output replaced these, so they're expected to have changed.
                if self.inputs_replaced_by_output.contains(&index) {
                    return Ok(());
                }
                let Some(data) = file.storage() else {
                    return Ok(());
                };
                if !data.verify_unchanged().with_context(|| {
                    format!("Failed to verify input `{}`", file.filename.display())
                })? {
                    bail!(
                        "The file `{}` was changed while we were running",
                        file.filename.display()
                    );
                }

                Ok(())
            })
    }

    /// Extract all files and linker scripts from `files`. Extraction order is the same as the order
    /// on the original command-line. This is roughly FileLoadIndex order, except that (a) if a file
    /// is loaded multiple times, it will only appear the first time it's encountered and (b) when a
    /// linker script is loaded, its files appear at the point at which the linker script appeared
    /// on the command-line, even though the FileLoadIndex for files loaded by linker scripts is
    /// later.
    fn extract_all<P: Platform>(
        &mut self,
        files: &mut [Option<LoadedFileState<'data, P, F::Input>>],
        plugin: &mut Option<LtoBackend<'data>>,
    ) -> Result<LoadedInputs<'data, P>> {
        let mut loaded = LoadedInputs {
            objects: Vec::with_capacity(files.len()),
            linker_scripts: Vec::new(),
            stub_libraries: Vec::new(),
            lto_objects: Vec::new(),
        };

        for i in 0..files.len() {
            self.extract_file(FileLoadIndex(i), None, files, &mut loaded, plugin)?;
        }

        arrange_reexported_libraries(&mut loaded.stub_libraries);

        Ok(loaded)
    }

    pub(crate) fn include_synthetic_objects<P: Platform>(
        &mut self,
        args: &'data P::Args,
        loaded: &mut LoadedInputs<'data, P>,
        herd: &'data Herd,
        objects: impl Iterator<Item = (&'data Path, &'data [u8])>,
        archive_semantics: bool,
    ) -> Result<Vec<&'data [u8]>> {
        let mut hidden_names = Vec::new();
        let allocator = herd.get();
        for (path, bytes) in objects {
            let input_file = &*self.inputs_arena.alloc(InputFile {
                filename: path.to_owned(),
                original_filename: path.to_owned(),
                searched_filename: None,
                // Mark it as temporary so linker-diff doesn't try to parse the payload
                // as an object file.
                modifiers: Modifiers {
                    temporary: true,
                    archive_semantics,
                    ..Default::default()
                },
                data: InputStorage::Empty,
            });
            let input_ref = InputRef {
                file: input_file.as_ref(),
                data: bytes,
                entry: None,
            };
            let kind = FileKind::identify_bytes(bytes, false)
                .with_context(|| format!("Failed to identify {input_ref}"))?;
            let input_bytes = InputBytes {
                kind,
                input: input_ref,
                data: bytes,
                modifiers: input_ref.file.modifiers,
            };
            let parsed = ParsedInputObject::<P>::new(&input_bytes, args, &allocator);
            if !archive_semantics {
                self.loaded_files.push(input_file);
            } else if self.has_dynamic
                && let Ok(obj) = &parsed
            {
                for sym in obj.object.symbols_iter() {
                    if sym.is_hidden() && !sym.is_local() && !sym.is_undefined() {
                        hidden_names.push(obj.object.symbol_name(sym)?);
                    }
                }
            }
            loaded.objects.push(parsed);
        }
        Ok(hidden_names)
    }

    fn extract_file<P: Platform>(
        &mut self,
        index: FileLoadIndex,
        script_path: Option<&'data Path>,
        files: &mut [Option<LoadedFileState<'data, P, F::Input>>],
        loaded: &mut LoadedInputs<'data, P>,
        plugin: &mut Option<LtoBackend<'data>>,
    ) -> Result {
        match core::mem::take(&mut files[index.0]) {
            None => {}
            Some(LoadedFileState::Loaded(input_file, mut parse_result)) => {
                if let Some(path) = script_path {
                    parse_result.set_script_path(path, None);
                }

                if parse_result.is_dynamic_object() {
                    self.has_dynamic = true;
                }
                loaded.add_record(parse_result, plugin);
                self.loaded_files.push(input_file);
            }
            Some(LoadedFileState::Archive(input_file, parsed_parts)) => {
                for mut part in parsed_parts {
                    if let Some(path) = script_path {
                        part.set_script_path(path, None);
                    }

                    loaded.add_record(part, plugin);
                }

                self.loaded_files.push(input_file);
            }
            Some(LoadedFileState::ThinArchive(members)) => {
                for mut member in members {
                    if let Some(archive) = script_path {
                        let path = self
                            .script_paths
                            .alloc(archive.parent().unwrap().join(member.name.as_path()));
                        member.record.set_script_path(path, Some(archive));
                    }

                    loaded.add_record(member.record, plugin);
                    self.loaded_files.push(member.file);
                }
            }
            Some(LoadedFileState::LinkerScript(input_file, loaded_linker_script_state)) => {
                self.loaded_files.push(input_file);

                let LoadedLinkerScriptState { mut script, inputs } = loaded_linker_script_state;
                if let Some(path) = script_path {
                    script.input_file.script_filename = path;
                }
                let dir = script.input_file.script_filename.parent().unwrap();
                loaded.linker_scripts.push(script);

                for input in inputs {
                    if files[input.index.0].is_none() {
                        continue;
                    }

                    let path = match input.path {
                        ScriptPath::RelativeToScript(name) => dir.join(name),
                        ScriptPath::Resolved(path) => path,
                    };

                    let path = self.script_paths.alloc(path);
                    self.extract_file(input.index, Some(path), files, loaded, plugin)?;
                }
            }
            Some(LoadedFileState::StubLibrary(input_file, defined_stub_library)) => {
                self.has_dynamic = true;
                loaded.stub_libraries.push(LoadedStubLibrary {
                    input: InputRef {
                        file: input_file.as_ref(),
                        data: input_file.data(),
                        entry: None,
                    },
                    defined_symbols: defined_stub_library,
                });
                self.loaded_files.push(input_file);
            }
            Some(LoadedFileState::Error(error)) => {
                // For now, we just report the first error that we come to.
                return Err(error);
            }
        }

        Ok(())
    }
}

/// Returns the key under which requests to load `path` are recorded, so that each file is loaded
/// once. TBD files are often reached through different symlinks, e.g. `Foo.framework/Foo.tbd` for
/// `-framework Foo` and `Foo.framework/Versions/A/Foo.tbd` when another TBD file reexports Foo, so
/// we use their real path.
fn load_key(path: &Path, file_system: &impl FileSystem) -> PathBuf {
    if path.extension().is_some_and(|extension| extension == "tbd")
        && let Ok(real_path) = file_system.canonicalize(path)
    {
        return real_path;
    }
    path.to_owned()
}

/// Links the libraries that are only loaded because a TBD file reexports them like ld64 does. They
/// come after the other libraries, sorted by install name. Only implicitly linkable ones are linked
/// directly. The symbols of the others are added to the first linked library that reexports them,
/// directly or through other reexported libraries.
///
/// `load_reexported_libraries` loads these libraries with `as_needed` set, which is how they're
/// told apart from the libraries given on the command line.
fn arrange_reexported_libraries(stub_libraries: &mut Vec<LoadedStubLibrary<'_>>) {
    if !stub_libraries
        .iter()
        .any(|library| library.input.file.modifiers.as_needed)
    {
        return;
    }

    let (mut libraries, mut reexported): (Vec<_>, Vec<_>) = std::mem::take(stub_libraries)
        .into_iter()
        .partition(|library| !library.input.file.modifiers.as_needed);

    // A library can be found through different paths, e.g. with -framework and as a reexport.
    let mut install_names: HashSet<&str> = libraries
        .iter()
        .map(|library| library.defined_symbols.install_name)
        .collect();
    reexported.retain(|library| install_names.insert(library.defined_symbols.install_name));
    reexported.sort_by_key(|library| library.defined_symbols.install_name);

    let (linked, mut merged): (Vec<_>, Vec<_>) = reexported
        .into_iter()
        .partition(|library| library.defined_symbols.implicitly_linkable);
    libraries.extend(linked);

    for library in &mut libraries {
        let mut pending = library.defined_symbols.reexported_libraries.clone();
        while let Some(install_name) = pending.pop() {
            let Some(index) = merged
                .iter()
                .position(|child| child.defined_symbols.install_name == install_name)
            else {
                continue;
            };
            let child = merged.remove(index).defined_symbols;
            pending.extend(child.reexported_libraries);
            library.defined_symbols.symbols.extend(child.symbols);
            library
                .defined_symbols
                .weak_symbols
                .extend(child.weak_symbols);
        }
    }

    // Libraries that no other library reexports by their install name are linked directly.
    libraries.extend(merged);
    *stub_libraries = libraries;
}

fn process_linker_script<'data, I: InputFileData>(
    input_file: &'data InputFile<I>,
    logical_sysroot: Option<&Path>,
    physical_sysroot: Option<&Path>,
    file_system: &impl FileSystem,
) -> Result<LoadedLinkerScript<'data>> {
    let bytes = input_file.data();
    let script = LinkerScript::parse(bytes, &input_file.filename)?;

    let mut script_path = file_system.canonicalize(&input_file.filename)?;
    let script_is_in_sysroot =
        physical_sysroot.is_some_and(|sysroot| script_path.starts_with(sysroot));

    script_path.pop();
    let mut extra_inputs = Vec::new();

    script.foreach_input(input_file.modifiers, |mut input| {
        if let InputSpec::File(file) = &mut input.spec
            && let Some(new_file) = crate::linker_script::maybe_apply_sysroot(
                script_is_in_sysroot,
                file,
                logical_sysroot,
            )
        {
            *file = new_file;
        }

        extra_inputs.push(input);

        Ok(())
    })?;

    Ok(LoadedLinkerScript {
        script: InputLinkerScript {
            script,
            input_file: input_file.as_ref(),
            script_bytes: bytes,
        },
        directory: script_path,
        extra_inputs,
    })
}

fn process_archive<'data, P: Platform, F: FileSystem>(
    opened: &'data InputFile<F::Input>,
    input_ref: &InputRef<'data>,
    file: Option<&Arc<std::fs::File>>,
    state: &TemporaryState<'data, '_, P, F>,
) -> Result<LoadedFileState<'data, P, F::Input>> {
    let archive_data = input_ref.data();
    let parent_file = input_ref.file;
    let mut members = Vec::new();

    for entry in ArchiveIterator::from_archive_bytes(archive_data)? {
        let entry = entry?;
        match entry {
            ArchiveEntry::Regular(archive_entry) => {
                let start_offset = archive_entry.data_offset;
                let end_offset = archive_entry.data_offset + archive_entry.entry_data.len();
                let member_data = &archive_data[start_offset..end_offset];
                let kind =
                    FileKind::identify_bytes(member_data, state.has_plugin).with_context(|| {
                        format!(
                            "Failed process input `{}` in archive `{}`",
                            archive_entry.ident.as_path().display(),
                            parent_file.filename.display()
                        )
                    })?;
                members.push((start_offset, end_offset, archive_entry.ident, kind));
            }
            ArchiveEntry::Thin(_) => unreachable!(),
        }
    }

    let outputs = members
        .into_par_iter()
        .map(|(start_offset, end_offset, ident, kind)| {
            let member_ref = InputRef {
                file: parent_file,
                data: &archive_data[start_offset..end_offset],
                entry: Some(EntryMeta {
                    identifier: ident,
                    start_offset,
                    end_offset,
                }),
            };
            state.process_input(member_ref, file, kind)
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(LoadedFileState::Archive(opened, outputs))
}

fn process_thin_archive<'data, P: Platform, F: FileSystem>(
    input_file: &'data InputFile<F::Input>,
    state: &TemporaryState<'data, '_, P, F>,
) -> Result<LoadedFileState<'data, P, F::Input>> {
    let input_path = &input_file.filename;
    let parent_path = input_path.parent().unwrap();
    let modifiers = input_file.modifiers;
    let archive_display = input_path.display().to_string();

    let mut member_names = Vec::new();

    for entry in ArchiveIterator::from_archive_bytes(input_file.data())? {
        match entry? {
            ArchiveEntry::Thin(entry) => {
                member_names.push(entry.ident);
            }
            ArchiveEntry::Regular(_) => {}
        }
    }

    let results = member_names
        .into_par_iter()
        .map(|name| {
            let member = name.as_path();
            let entry_path = state
                .args
                .common()
                .resolve_input_from_physical_dir(&member, parent_path);
            let entry_path = state.file_system.absolute_path(&entry_path)?;
            let (input, file) = state
                .file_system
                .open_input(&entry_path, state.args.common().prepopulate_maps)
                .with_context(|| {
                    format!("Failed to open file referenced by thin archive `{archive_display}`")
                })?;

            let original_filename = input_file.original_filename.parent().unwrap().join(&member);
            let searched_filename = input_file
                .searched_filename
                .as_ref()
                .map(|path| path.parent().unwrap().join(&member));

            let member_file = InputFile {
                filename: entry_path,
                original_filename,
                searched_filename,
                modifiers: Modifiers {
                    archive_semantics: true,
                    ..modifiers
                },
                data: InputStorage::File(input),
            };

            let member_file = &*state.inputs_arena.alloc(member_file);

            let input_ref = InputRef {
                file: InputFileRef {
                    thin_archive_filename: Some(input_file.script_filename()),
                    ..member_file.as_ref()
                },
                data: member_file.data(),
                entry: None,
            };

            let kind = FileKind::identify_bytes(input_ref.data(), state.has_plugin)
                .with_context(|| format!("Failed process input `{input_ref}`"))?;

            let parsed = state.process_input(input_ref, file.as_ref(), kind)?;
            Ok::<_, Error>(ThinMember {
                file: member_file,
                name,
                record: parsed,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(LoadedFileState::ThinArchive(results))
}

fn process_fat_macho_object<'data, P: Platform, F: FileSystem>(
    file: &'data InputFile<F::Input>,
    input_ref: InputRef<'data>,
    native_file: Option<&Arc<std::fs::File>>,
    state: &TemporaryState<'data, '_, P, F>,
) -> Result<LoadedFileState<'data, P, F::Input>> {
    let data = select_fat_entry_for_cpu_type(input_ref.data(), object::macho::CPU_TYPE_ARM64)
        .with_context(|| format!("Failed to parse FAT object {input_ref}"))?;

    let kind = FileKind::identify_bytes(data, state.has_plugin)
        .context("Unrecognised entry in FAT file")?;

    let input_ref = InputRef {
        file: input_ref.file,
        data,
        entry: None,
    };

    match kind {
        FileKind::Archive => process_archive(file, &input_ref, native_file, state),
        FileKind::MachOObject | FileKind::MachODylib => {
            let parsed = state.process_input(input_ref, native_file, kind)?;
            Ok(LoadedFileState::Loaded(file, parsed))
        }
        _ => bail!("Unsupported file type {kind} found in FAT object"),
    }
}

impl<'data, P: Platform, F: FileSystem> TemporaryState<'data, '_, P, F> {
    fn process_and_record_open_file_request<'scope>(
        &'scope self,
        request: OpenFileRequest,
        scope: &Scope<'scope>,
    ) {
        let file_index = request.file_index;
        let loaded_state = self
            .process_open_file_request(request, scope)
            .unwrap_or_else(LoadedFileState::Error);
        self.files.push(LoadedFile {
            index: file_index,
            state: loaded_state,
        });
    }

    fn process_open_file_request<'scope>(
        &'scope self,
        request: OpenFileRequest,
        scope: &Scope<'scope>,
    ) -> Result<LoadedFileState<'data, P, F::Input>> {
        let input_path = &request.paths.absolute;
        verbose_timing_phase!("Open file", path = input_path.to_string_lossy().to_string());

        let result = self
            .file_system
            .open_input(input_path.as_path(), self.args.common().prepopulate_maps);
        let (data, file) = match request.referenced_by.as_ref() {
            Some(referenced_by) => {
                result.with_context(|| format!("Failed to process `{}`", referenced_by.display()))
            }
            None => result,
        }?;

        let input_file = self.inputs_arena.alloc(InputFile {
            filename: input_path.to_owned(),
            original_filename: request.paths.original,
            searched_filename: request.paths.searched,
            modifiers: request.modifiers,
            data: InputStorage::File(data),
        });

        let input_ref = InputRef {
            file: input_file.as_ref(),
            data: input_file.data(),
            entry: None,
        };

        let kind = FileKind::identify_bytes(input_ref.data(), self.has_plugin)
            .with_context(|| format!("Failed to identify {input_ref}"))?;

        match kind {
            FileKind::Archive => process_archive(input_file, &input_ref, file.as_ref(), self),
            FileKind::ThinArchive => process_thin_archive(input_file, self),
            FileKind::Text => {
                ensure!(
                    P::SUPPORTS_LINKER_SCRIPTS,
                    "Unsupported input file type (text): {input_ref}"
                );
                let script = process_linker_script(
                    input_file,
                    self.logical_sysroot,
                    self.physical_sysroot,
                    self.file_system.as_ref(),
                )?;

                let inputs = script
                    .extra_inputs
                    .iter()
                    .map(|input| self.load_input(input, scope, &script))
                    .collect::<Result<Vec<_>>>()?;

                Ok(LoadedFileState::LinkerScript(
                    input_file,
                    LoadedLinkerScriptState {
                        inputs,
                        script: script.script,
                    },
                ))
            }
            FileKind::MachOStubLibrary => {
                let defined_library = parse_defined_library(str::from_utf8(input_file.data())?)
                    .with_context(|| format!("Failed to process `{}`", input_path.display()))?;
                tracing::debug!(file = ?input_file.filename, symbols = defined_library.symbols.len(),
                    weak_symbols = defined_library.weak_symbols.len(), "loaded TBD library");
                self.load_reexported_libraries(&defined_library, input_file, scope)?;
                Ok(LoadedFileState::StubLibrary(input_file, defined_library))
            }
            FileKind::FatMachOObject => {
                process_fat_macho_object(input_file, input_ref, file.as_ref(), self)
            }
            _ => {
                verbose_timing_phase!(
                    "Process input",
                    path = input_path.to_string_lossy().to_string()
                );
                let parsed = self.process_input(input_ref, file.as_ref(), kind)?;
                Ok(LoadedFileState::Loaded(input_file, parsed))
            }
        }
    }

    /// Sends a request to load `input` unless it has already been requested. In either case, return
    /// the index for `input` in our files Vec.
    fn load_input<'scope>(
        &'scope self,
        input: &Input,
        scope: &Scope<'scope>,
        script: &LoadedLinkerScript,
    ) -> Result<ScriptInput> {
        let mut paths = input.path(
            self.args.common(),
            self.lib_search_path,
            self.framework_search_path,
            Some(&script.directory),
            self.file_system.as_ref(),
        )?;

        let path = match paths.searched.take() {
            Some(path) => ScriptPath::Resolved(path),
            None => ScriptPath::RelativeToScript(paths.original.clone()),
        };

        let index = self.request_file(
            paths,
            input.modifiers,
            script.script.input_file.filename,
            scope,
        );

        Ok(ScriptInput { index, path })
    }

    /// Sends a request to load the file at `paths` unless it has already been requested. In either
    /// case, return the index for the file in our files Vec.
    fn request_file<'scope>(
        &'scope self,
        paths: InputPath,
        modifiers: Modifiers,
        referenced_by: &Path,
        scope: &Scope<'scope>,
    ) -> FileLoadIndex {
        let key = load_key(&paths.absolute, self.file_system.as_ref());
        let mut inputs_by_path = self.inputs_by_path.lock().unwrap();

        match inputs_by_path.entry(key) {
            hashbrown::hash_map::Entry::Occupied(mut e) => {
                let info = e.get_mut();
                info.as_needed &= modifiers.as_needed;
                info.index
            }
            hashbrown::hash_map::Entry::Vacant(e) => {
                let new_index =
                    FileLoadIndex(self.next_file_load_index.fetch_add(1, Ordering::Relaxed));
                e.insert(InputLoadInfo {
                    index: new_index,
                    as_needed: modifiers.as_needed,
                });

                drop(inputs_by_path);

                let request = OpenFileRequest {
                    file_index: new_index,
                    paths,
                    modifiers,
                    referenced_by: Some(referenced_by.to_owned()),
                };

                scope.spawn(|scope| {
                    self.process_and_record_open_file_request(request, scope);
                });

                new_index
            }
        }
    }

    /// Requests the libraries that a TBD file reexports from other files. We look for each
    /// library's TBD file at its install name under the sysroot, or under `/` without one. These
    /// libraries are only linked if they're used, so they're loaded as needed.
    ///
    /// TODO: ld64 and LLD first search the `-L` and `-F` directories by the library's leaf name,
    /// then the sysroot, and then the install name itself.
    fn load_reexported_libraries<'scope>(
        &'scope self,
        library: &DefinedStubLibrary,
        reexported_by: &InputFile<F::Input>,
        scope: &Scope<'scope>,
    ) -> Result {
        let root = [Box::from(self.args.sysroot().unwrap_or(Path::new("/")))];
        for install_name in &library.reexported_libraries {
            let found = install_name.strip_prefix('/').and_then(|relative| {
                let filename = format!(
                    "{}.tbd",
                    relative.strip_suffix(".dylib").unwrap_or(relative)
                );
                search_for_file(
                    self.file_system.as_ref(),
                    self.args.common(),
                    &root,
                    &filename,
                )
                .map(|path| (path, filename))
            });
            let Some((path, filename)) = found else {
                self.args.warning(format!(
                    "ignoring missing indirect library: library for install name \
                     '{install_name}' not found"
                ));
                continue;
            };
            let paths = path.into_input_path(filename.into(), self.file_system.as_ref())?;
            let modifiers = Modifiers {
                as_needed: true,
                ..Default::default()
            };
            self.request_file(paths, modifiers, &reexported_by.filename, scope);
        }

        Ok(())
    }

    fn process_input(
        &self,
        input_ref: InputRef<'data>,
        file: Option<&Arc<std::fs::File>>,
        kind: FileKind,
    ) -> Result<InputRecord<'data, P>> {
        let data = input_ref.data();

        // The plugin API docs say to pass files to the plugin before the linker tries to identify
        // the them. Unfortunately the plugin API doesn't provide a fast way to identify files. The
        // plugin API doesn't say anything about thread-safety and although the GCC plugin appears
        // to be threadsafe, the clang plugin definitely isn't. This means that using the API to
        // identify files is much too slow, so we do our own file identification and only pass files
        // to the plugin if we think it can handle them. We can't rely on a plugin only being
        // supplied when actually needed, since GCC seems to pretty much always pass a plugin to the
        // linker.
        if kind.is_compiler_ir() {
            return Ok(InputRecord::LtoInput(Box::new(UnclaimedLtoInput {
                input_ref,
                file: file.cloned(),
                kind,
            })));
        }

        if input_ref.is_archive_entry() && !P::is_allowed_in_archive(kind) {
            bail!("Unexpected archive member of kind {kind:?}: {input_ref}");
        }

        let input_bytes = InputBytes {
            kind,
            input: input_ref,
            data,
            modifiers: input_ref.file.modifiers,
        };

        let allocator = self.allocators.get_or(|| self.herd.get());
        let object =
            InputRecord::Object(ParsedInputObject::new(&input_bytes, self.args, allocator));

        if object.is_dynamic_object() && !input_ref.file.modifiers.allow_shared {
            bail!(
                "Attempted static link of dynamic object {}",
                input_ref.file.filename.display()
            );
        }

        Ok(object)
    }
}

fn select_fat_entry_for_cpu_type(
    data: &[u8],
    target_cpu_type: object::macho::CpuType,
) -> Result<&[u8]> {
    if data.starts_with(&object::macho::FAT_MAGIC_64.to_be_bytes()) {
        select_fat_entry_for_cpu_type_arch::<object::read::macho::FatArch64>(data, target_cpu_type)
    } else {
        select_fat_entry_for_cpu_type_arch::<object::read::macho::FatArch32>(data, target_cpu_type)
    }
}

fn select_fat_entry_for_cpu_type_arch<A: object::read::macho::FatArch>(
    data: &[u8],
    target_cpu_type: object::macho::CpuType,
) -> Result<&[u8]> {
    let parsed = object::read::macho::MachOFatFile::<A>::parse(data)?;

    let fat = parsed
        .arches()
        .iter()
        .find(|arch| arch.cputype() == target_cpu_type)
        .with_context(|| {
            format!(
                "Mach-O fat object didn't contain suitable architecture. Found {}",
                parsed
                    .arches()
                    .iter()
                    .map(|a| a.cpusubtype().to_string())
                    .join(", ")
            )
        })?;

    let offset = fat.offset().into() as usize;
    let size = fat.size().into() as usize;
    Ok(&data[offset..offset + size])
}

fn read_auxiliary_data<'data, F: FileSystem>(
    path: &Path,
    inputs_arena: &'data Arena<InputFile<F::Input>>,
    file_system: &F,
) -> Result<ScriptData<'data>> {
    let (input, _) = file_system
        .open_input(path, false)
        .with_context(|| format!("Failed to read {}", path.display()))?;

    let file = inputs_arena.alloc(InputFile {
        filename: path.to_owned(),
        original_filename: path.to_owned(),
        searched_filename: None,
        modifiers: Default::default(),
        data: InputStorage::File(input),
    });

    Ok(ScriptData { raw: file.data() })
}

impl Input {
    fn path(
        &self,
        args: &CommonArgs,
        lib_search_path: &[Box<Path>],
        framework_search_path: &[Box<Path>],
        script_dir: Option<&Path>,
        file_system: &impl FileSystem,
    ) -> Result<InputPath> {
        match &self.spec {
            InputSpec::File(p) => {
                if let Some(dir) = script_dir {
                    let physical = args.resolve_input_from_physical_dir(p, dir);
                    if file_system.file_type(&physical).is_ok() {
                        return Ok(InputPath {
                            absolute: file_system.absolute_path(&physical)?,
                            original: p.as_ref().to_owned(),
                            searched: None,
                        });
                    }

                    let path = SearchedPath::new(p.as_ref().to_owned(), args);
                    if file_system.file_type(&path.physical).is_ok() {
                        return path.into_input_path(p.as_ref().to_owned(), file_system);
                    }

                    if let Some(path) = search_for_file(file_system, args, lib_search_path, p) {
                        return path.into_input_path(p.as_ref().to_owned(), file_system);
                    }
                }

                Ok(InputPath {
                    absolute: if self.modifiers.temporary {
                        file_system.absolute_path(p)?
                    } else {
                        file_system.absolute_path(&args.resolve_input_path(p))?
                    },
                    original: p.as_ref().to_owned(),
                    searched: None,
                })
            }
            InputSpec::Lib(lib_name) => {
                let mut filenames = Vec::new();
                if self.modifiers.allow_shared {
                    filenames.push(PathBuf::from(format!("lib{lib_name}.so")));
                }
                filenames.push(PathBuf::from(format!("lib{lib_name}.a")));
                if let Some((path, filename_index)) =
                    search_for_files(file_system, args, lib_search_path, &filenames)
                {
                    return path.into_input_path(filenames[filename_index].clone(), file_system);
                }
                let filename = format!("lib{lib_name}.tbd");
                if let Some(path) = search_for_file(file_system, args, lib_search_path, &filename) {
                    return path.into_input_path(PathBuf::from(filename), file_system);
                }
                bail!("Couldn't find library `{lib_name}` on library search path");
            }
            InputSpec::Search(filename) => {
                if let Some(path) =
                    search_for_file(file_system, args, lib_search_path, filename.as_ref())
                {
                    return path.into_input_path(PathBuf::from(filename.as_ref()), file_system);
                }
                bail!("Couldn't find library `{filename}` on library search path");
            }
            InputSpec::Framework(framework_name) => {
                let framework = format!("{framework_name}.framework/{framework_name}");
                let filenames = [
                    PathBuf::from(format!("{framework}.tbd")),
                    PathBuf::from(framework),
                ];

                if let Some((path, filename_index)) =
                    search_for_files(file_system, args, framework_search_path, &filenames)
                {
                    return path.into_input_path(filenames[filename_index].clone(), file_system);
                }
                bail!("Couldn't find framework `{framework_name}` on framework search path");
            }
        }
    }
}

struct SearchedPath {
    physical: PathBuf,
    /// Path for matching when it can differ from the physical path.
    logical: Option<PathBuf>,
}

impl SearchedPath {
    fn into_input_path(
        self,
        original: PathBuf,
        file_system: &impl FileSystem,
    ) -> Result<InputPath> {
        Ok(InputPath {
            absolute: file_system.absolute_path(&self.physical)?,
            original,
            searched: Some(self.logical.unwrap_or(self.physical)),
        })
    }

    fn new(path: PathBuf, args: &CommonArgs) -> Self {
        match args.resolve_input_path(&path) {
            std::borrow::Cow::Borrowed(_) => Self {
                physical: path,
                logical: None,
            },
            std::borrow::Cow::Owned(physical) => Self {
                physical,
                logical: Some(path),
            },
        }
    }
}

fn search_for_file(
    file_system: &impl FileSystem,
    args: &CommonArgs,
    lib_search_path: &[Box<Path>],
    filename: impl AsRef<Path>,
) -> Option<SearchedPath> {
    search_for_files(file_system, args, lib_search_path, &[filename]).map(|(path, _)| path)
}

fn search_for_files(
    file_system: &impl FileSystem,
    args: &CommonArgs,
    lib_search_path: &[Box<Path>],
    filenames: &[impl AsRef<Path>],
) -> Option<(SearchedPath, usize)> {
    for directory in lib_search_path {
        for (index, filename) in filenames.iter().enumerate() {
            let path = SearchedPath::new(directory.join(filename), args);

            if file_system.file_type(&path.physical).is_ok() {
                return Some((path, index));
            }
        }
    }

    None
}

const FILE_INDEX_BITS: u32 = 8;
pub(crate) const MAX_FILES_PER_GROUP: u32 = 1 << FILE_INDEX_BITS;

impl FileId {
    pub(crate) const fn new(group: u32, file: u32) -> Self {
        Self((group << FILE_INDEX_BITS) | file)
    }

    pub(crate) const fn from_encoded(v: u32) -> Self {
        Self(v)
    }

    pub(crate) fn group(self) -> usize {
        self.0 as usize >> FILE_INDEX_BITS
    }

    pub(crate) fn file(self) -> usize {
        self.0 as usize & ((1 << FILE_INDEX_BITS) - 1)
    }

    pub(crate) fn as_u32(self) -> u32 {
        self.0
    }
}

impl std::fmt::Display for InputRef<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.file.filename.display(), f)?;
        if let Some(entry) = &self.entry {
            std::fmt::Display::fmt(" @ ", f)?;
            std::fmt::Display::fmt(&String::from_utf8_lossy(entry.identifier.as_slice()), f)?;
        }
        Ok(())
    }
}

impl std::fmt::Debug for InputRef<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::fmt::Display for FileId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({}/{})", self.0, self.group(), self.file())
    }
}

impl<'data> InputRef<'data> {
    pub(crate) fn lib_name(&self) -> &'data [u8] {
        self.file.original_filename.as_os_str().as_encoded_bytes()
    }

    pub(crate) fn has_archive_semantics(&self) -> bool {
        self.entry.is_some() || self.file.modifiers.archive_semantics
    }

    pub(crate) fn data(&self) -> &'data [u8] {
        self.data
    }

    fn is_archive_entry(&self) -> bool {
        self.entry.is_some()
    }
}

impl Display for InputBytes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Display::fmt(&self.input, f)
    }
}

impl<'data, P: Platform> LoadedInputs<'data, P> {
    fn add_record(
        &mut self,
        record: InputRecord<'data, P>,
        plugin: &mut Option<LtoBackend<'data>>,
    ) {
        match record {
            InputRecord::Object(obj) => self.objects.push(obj),
            InputRecord::LtoInput(obj) => {
                let UnclaimedLtoInput {
                    input_ref,
                    file,
                    kind,
                } = *obj;
                let plugin_result = plugin.as_mut()
                    .with_context(|| {
                        format!(
                            "Input file {input_ref} contains {kind}, but linker plugin was not supplied"
                        )
                    })
                    .and_then(|plugin| {
                        plugin.process_input(input_ref, file.as_deref(), kind)
                    });
                match plugin_result {
                    Ok(Some(info)) => self.lto_objects.push(Ok(info)),
                    Ok(None) => {} // Skipped, e.g. unclaimed IR member inside an archive
                    Err(e) => self.lto_objects.push(Err(e)),
                }
            }
        }
    }
}

impl<'data, P: Platform> InputRecord<'data, P> {
    fn set_script_path(&mut self, path: &'data Path, archive: Option<&'data Path>) {
        let input = match self {
            Self::Object(Ok(object)) => &mut object.input,
            Self::Object(Err(_)) => return,
            Self::LtoInput(object) => &mut object.input_ref,
        };

        input.file.script_filename = path;
        input.file.thin_archive_filename = archive;
    }

    fn is_dynamic_object(&self) -> bool {
        match self {
            InputRecord::Object(Ok(obj)) => obj.is_dynamic(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FileLoader;
    use super::Input;
    use super::InputSpec;
    use crate::args::CommonArgs;
    use crate::args::macho::MachOArgs;
    use crate::error::Result;
    use crate::fs::FileSystem;
    use crate::fs::FileType;
    use crate::fs::OsInputFile;
    use crate::fs::OsOutputFile;
    use crate::fs::OutputOptions;
    use crate::platform::Args as _;
    use bumpalo_herd::Herd;
    use colosseum::sync::Arena;
    use hashbrown::HashMap;
    use std::path::Path;
    use std::path::PathBuf;
    use std::sync::Arc;

    struct MemoryFileSystem {
        entries: HashMap<PathBuf, FileType>,
    }

    impl FileSystem for MemoryFileSystem {
        type Input = OsInputFile;
        type Output = OsOutputFile;

        fn open_input(
            &self,
            _path: &Path,
            _prepopulate_maps: bool,
        ) -> Result<(Self::Input, Option<Arc<std::fs::File>>)> {
            unreachable!()
        }

        fn file_type(&self, path: &Path) -> Result<FileType> {
            self.entries
                .get(path)
                .copied()
                .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into())
        }

        fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
            Ok(path.to_owned())
        }

        fn create_output(&self, _path: Arc<Path>, _options: OutputOptions) -> Result<Self::Output> {
            unreachable!()
        }

        fn write_auxiliary(&self, _path: &Path, _bytes: &[u8]) -> Result {
            unreachable!()
        }
    }

    #[test]
    fn input_paths_use_file_system_namespace() {
        let args = CommonArgs::default();
        let lib_search_path = [Path::new("libs").into()];
        for (spec, script_dir, filename) in [
            (
                InputSpec::File(Path::new("main.o").into()),
                Some(Path::new("libs")),
                "main.o",
            ),
            (InputSpec::Lib("foo".into()), None, "libfoo.so"),
            (InputSpec::Lib("foo".into()), None, "libfoo.a"),
            (InputSpec::Lib("foo".into()), None, "libfoo.tbd"),
            (InputSpec::Search("foo.o".into()), None, "foo.o"),
        ] {
            let path = Path::new("libs").join(filename);
            let file_system = MemoryFileSystem {
                entries: [(path.clone(), FileType::File)].into(),
            };

            let input = Input {
                spec,
                modifiers: Default::default(),
            };

            let resolved = input
                .path(&args, &lib_search_path, &[], script_dir, &file_system)
                .unwrap();
            assert_eq!(resolved.absolute, path, "{input:?}");
            assert_eq!(resolved.original, Path::new(filename));

            let direct = Input {
                spec: InputSpec::File(path.clone().into()),
                modifiers: Default::default(),
            };

            assert_eq!(
                direct
                    .path(&args, &lib_search_path, &[], None, &file_system)
                    .unwrap()
                    .absolute,
                resolved.absolute
            );

            let os_path = direct
                .path(&args, &lib_search_path, &[], None, &crate::fs::OsFileSystem)
                .unwrap();

            assert_eq!(os_path.absolute, std::path::absolute(&path).unwrap());

            let absolute = Input {
                spec: InputSpec::File(os_path.absolute.clone().into()),
                modifiers: Default::default(),
            };

            assert_eq!(
                absolute
                    .path(&args, &lib_search_path, &[], None, &crate::fs::OsFileSystem)
                    .unwrap()
                    .absolute,
                os_path.absolute
            );
        }
    }

    #[test]
    fn resolves_framework_inputs() {
        let framework_search_path = [Path::new("Frameworks").into()];
        for filename in ["Foo.framework/Foo.tbd", "Foo.framework/Foo"] {
            let path = Path::new("Frameworks").join(filename);
            let file_system = MemoryFileSystem {
                entries: [(path.clone(), FileType::File)].into(),
            };
            let input = Input {
                spec: InputSpec::Framework("Foo".into()),
                modifiers: Default::default(),
            };

            let resolved = input
                .path(
                    &CommonArgs::default(),
                    &[],
                    &framework_search_path,
                    None,
                    &file_system,
                )
                .unwrap();
            assert_eq!(resolved.absolute, path);
            assert_eq!(resolved.original, Path::new(filename));
        }
    }

    #[test]
    fn input_loading_uses_custom_file_system_for_framework_directories() {
        for chroot in [None, Some("/virtual-root"), Some("relative-root")] {
            let mut common = CommonArgs::default();
            common.chroot = chroot.map(|path| Path::new(path).into());
            let file_system = MemoryFileSystem {
                entries: [
                    (
                        common
                            .resolve_input_path(Path::new("/sdk/vendor"))
                            .into_owned(),
                        FileType::Directory,
                    ),
                    (
                        common
                            .resolve_input_path(Path::new("/vendor/Foo.framework/Foo"))
                            .into_owned(),
                        FileType::File,
                    ),
                ]
                .into(),
            };
            let mut args = MachOArgs {
                common,
                sysroot: Some(Path::new("/sdk").into()),
                ..Default::default()
            };
            args.parse(
                ["-F/vendor", "-framework", "Foo"].into_iter(),
                &crate::fs::OsFileSystem,
            )
            .unwrap();
            let arena = Arena::new();
            let paths = Arena::new();
            let mut loader = FileLoader::new(&arena, &paths, Arc::new(file_system));
            let herd = Herd::new();
            let result = loader.load_inputs::<crate::macho::MachO>(
                &args.common.inputs,
                &args,
                &mut None,
                &herd,
            );
            assert!(
                result
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("Couldn't find framework `Foo`")
            );
        }
    }
}
