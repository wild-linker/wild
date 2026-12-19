//! Filesystem abstraction used by the linker.
//!
//! The main output is exposed as a sized random-access byte buffer because linker writers fill
//! disjoint regions in parallel. Auxiliary outputs are written as complete byte slices.

use crate::bail;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Result;
use crate::host::fs::FilesystemKind;
use memmap2::MmapOptions;
use std::fs::File;
use std::io::ErrorKind;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileReplacementMode {
    /// The existing output file, if any, will be unlinked (deleted) and a new file with the same
    /// name put in its place. Any hard links to the file will not be affected.
    UnlinkAndReplace,

    /// The existing output file, if any, will be edited in-place. Any hard links to the file will
    /// update accordingly. If the file is locked due to currently being executed, then our write
    /// will fail.
    UpdateInPlace,

    /// As for `UpdateInPlace`, but unlink and replace if the file is currently being executed
    /// or has hard links.
    UpdateInPlaceWithFallback,
}

#[derive(Debug, Clone, Copy)]
pub enum FileWriteMode {
    Mmap,
    BufferThenWrite,
}

#[derive(Debug, Clone, Copy)]
pub struct OutputOptions {
    pub size: u64,
    pub file_replacement_mode: FileReplacementMode,
    pub write_mode: Option<FileWriteMode>,
    pub fallocate: Option<bool>,
    pub madvise_huge_pages: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    File,
    Directory,
    Other,
}

/// An opened linker input. Implementations own the storage returned by [`InputFile::bytes`].
pub trait InputFileData: Send + Sync + std::fmt::Debug {
    fn bytes(&self) -> &[u8];

    /// Returns whether the input still has the same identity as when it was opened.
    fn verify_unchanged(&self) -> std::io::Result<bool> {
        Ok(true)
    }

    /// Hint that the file will not be read again.
    fn release_memory(&self) {}
}

/// A sized, random-access linker output.
pub trait OutputFileData: Send {
    /// Returns the complete output buffer for reading.
    fn bytes(&self) -> &[u8];

    /// Returns the output buffer for random-access writing.
    fn bytes_mut(&mut self) -> &mut [u8];

    /// Persist the bytes, release writable mappings and apply final file attributes. Keep failure
    /// cleanup armed until `commit` is called. The byte buffer is no longer used after this call.
    fn finish_writing(&mut self) -> Result;

    /// Keep the finished output after the entire link has succeeded. Implementations that clean up
    /// abandoned outputs on drop should disarm that cleanup here.
    fn commit(self)
    where
        Self: Sized,
    {
    }

    /// Invalidate any OS caches that may have observed partially written output.
    fn invalidate(&mut self, _len: usize) {}
}

/// Filesystem services needed by the core linker.
///
/// # Examples
///
/// ```
/// use libwild::error::Context as _;
/// use libwild::{FileSystem, FileType, InputFileData, Linker, OutputFileData, OutputOptions};
/// use object::write::{Object, StandardSection, Symbol, SymbolSection};
/// use object::{Architecture, BinaryFormat, Endianness, SymbolFlags, SymbolKind, SymbolScope};
/// use std::collections::HashMap;
/// use std::fs::File;
/// use std::mem;
/// use std::path::{Path, PathBuf};
/// use std::sync::{Arc, Mutex};
///
/// // A small in-memory filesystem backed by a dictionary of path -> contents.
/// #[derive(Clone, Default)]
/// pub(crate) struct InMemoryFileSystem {
///     pub(crate) files: Arc<Mutex<HashMap<PathBuf, Vec<u8>>>>,
/// }
///
/// #[derive(Debug)]
/// struct Input(Vec<u8>);
///
/// impl InputFileData for Input {
///     fn bytes(&self) -> &[u8] {
///         &self.0
///     }
/// }
///
/// struct Output {
///     path: PathBuf,
///     bytes: Vec<u8>,
///     files: Arc<Mutex<HashMap<PathBuf, Vec<u8>>>>,
/// }
///
/// impl OutputFileData for Output {
///     fn bytes(&self) -> &[u8] {
///         &self.bytes
///     }
///
///     fn bytes_mut(&mut self) -> &mut [u8] {
///         &mut self.bytes
///     }
///
///     fn finish_writing(&mut self) -> libwild::error::Result {
///         let data = mem::take(&mut self.bytes);
///         self.files
///             .lock()
///             .unwrap()
///             .insert(self.path.clone(), data);
///         Ok(())
///     }
/// }
///
/// impl FileSystem for InMemoryFileSystem {
///     type Input = Input;
///     type Output = Output;
///
///     fn open_input(
///         &self,
///         path: &Path,
///         _prepopulate_maps: bool,
///     ) -> libwild::error::Result<(Self::Input, Option<Arc<File>>)> {
///         let bytes = self
///             .files
///             .lock()
///             .unwrap()
///             .get(&path.to_path_buf())
///             .cloned()
///             .with_context(|| format!("No such in-memory file: {}", path.display()))?;
///         Ok((Input(bytes), None))
///     }
///
///     fn file_type(&self, path: &Path) -> libwild::error::Result<FileType> {
///         if self
///             .files
///             .lock()
///             .unwrap()
///             .contains_key(&path.to_path_buf())
///         {
///             Ok(FileType::File)
///         } else {
///             Err(std::io::Error::new(
///                 std::io::ErrorKind::NotFound,
///                 "no such in-memory file",
///             )
///             .into())
///         }
///     }
///
///     fn canonicalize(&self, path: &Path) -> libwild::error::Result<PathBuf> {
///         Ok(path.to_path_buf())
///     }
///
///     fn create_output(
///         &self,
///         path: Arc<Path>,
///         options: OutputOptions,
///     ) -> libwild::error::Result<Self::Output> {
///         let size = usize::try_from(options.size)
///             .context("output is too large for this platform")?;
///         Ok(Output {
///             path: path.to_path_buf(),
///             bytes: vec![0; size],
///             files: Arc::clone(&self.files),
///         })
///     }
///
///     fn write_auxiliary(&self, path: &Path, bytes: &[u8]) -> libwild::error::Result {
///         self.files
///             .lock()
///             .unwrap()
///             .insert(path.to_path_buf(), bytes.to_vec());
///         Ok(())
///     }
/// }
///
/// fn create_main_object() -> object::write::Result<Vec<u8>> {
///     let mut object = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
///     let data = object.section_id(StandardSection::Data);
///     let symbol = object.add_symbol(Symbol {
///         name: b"foo".to_vec(),
///         value: 0,
///         size: 0,
///         kind: SymbolKind::Data,
///         scope: SymbolScope::Dynamic,
///         weak: false,
///         section: SymbolSection::Undefined,
///         flags: SymbolFlags::None,
///     });
///     object.add_symbol_data(symbol, data, &42_u32.to_le_bytes(), 4);
///     object.write()
/// }
///
/// fn run() -> libwild::error::Result {
///     let fs = InMemoryFileSystem::default();
///
///     fs.files
///         .lock()
///         .unwrap()
///         .insert(PathBuf::from("main.o"), create_main_object()?);
///
///     fs.files.lock().unwrap().insert(
///         PathBuf::from("args.rsp"),
///         b"-m elf_x86_64 -shared @inputs.rsp -o libx.so".to_vec(),
///     );
///     fs.files.lock().unwrap().insert(
///         PathBuf::from("inputs.rsp"),
///         b"main.o".to_vec(),
///     );
///
///     let linker = Linker::with_file_system(fs.clone());
///     let get_arguments = || ["wild", "-flavor", "gnu", "@args.rsp"].into_iter();
///     let mut args = libwild::Args::new(get_arguments)?;
///     args.parse(get_arguments, linker.file_system())?;
///
///     linker.run(&args)?;
///
///     let output = fs
///         .files
///         .lock()
///         .unwrap()
///         .get(Path::new("libx.so"))
///         .cloned()
///         .context("linker did not create libx.so")?;
///     // std::fs::write("libx.so", &output)?;
///     Ok(())
/// }
/// run().unwrap();
/// ```
pub trait FileSystem: Send + Sync + 'static {
    type Input: InputFileData;
    type Output: OutputFileData;

    /// Opens an input and optionally requests that its pages be populated in advance.
    fn open_input(
        &self,
        path: &Path,
        prepopulate_maps: bool,
    ) -> Result<(Self::Input, Option<Arc<File>>)>;

    /// Reads a complete UTF-8 text file.
    fn read_to_string(&self, path: &Path) -> Result<String> {
        let (input, _) = self.open_input(path, false)?;
        Ok(std::str::from_utf8(input.bytes())?.to_owned())
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.file_type(path).is_ok_and(|t| t == FileType::Directory)
    }

    /// Returns the type of the file at `path`.
    fn file_type(&self, path: &Path) -> Result<FileType>;

    /// Like std::path::absolute. Filesystems without a "working directory" can just use default
    /// no-op implementation.
    fn absolute_path(&self, path: &Path) -> Result<PathBuf> {
        Ok(path.to_owned())
    }

    /// Resolves symbolic links and returns the canonical absolute path.
    fn canonicalize(&self, path: &Path) -> Result<PathBuf>;

    /// Creates the sized random-access output.
    fn create_output(&self, path: Arc<Path>, options: OutputOptions) -> Result<Self::Output>;

    /// Reopens the existing output, preserving its contents. Must be implemented if using
    /// incremental linking.
    fn open_output_for_update(
        &self,
        _path: Arc<Path>,
        _options: OutputOptions,
    ) -> Result<Self::Output> {
        bail!("Incremental linking with custom FileSystem requires open_output_for_update");
    }

    /// Writes a complete auxiliary output.
    fn write_auxiliary(&self, path: &Path, bytes: &[u8]) -> Result;

    /// Returns a function that reports whether an input is the same file as `path`, or false if
    /// that's unknown.
    fn same_file_checker(&self, _path: &Path) -> impl Fn(&Self::Input) -> bool {
        |_| false
    }
}

fn replace_output_for_update<F: FileSystem + ?Sized>(
    fs: &F,
    path: Arc<Path>,
    mut options: OutputOptions,
) -> Result<F::Output> {
    let (input, _) = fs.open_input(&path, false)?;
    check_update_size(&path, input.bytes().len() as u64, options.size)?;
    options.file_replacement_mode = FileReplacementMode::UnlinkAndReplace;
    let mut output = fs.create_output(path, options)?;
    output.bytes_mut().copy_from_slice(input.bytes());
    Ok(output)
}

fn check_update_size(path: &Path, actual: u64, expected: u64) -> Result {
    ensure!(
        actual == expected,
        "Cannot update `{}`: expected {expected} bytes, found {actual}",
        path.display()
    );

    Ok(())
}

/// The normal host operating-system filesystem.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsFileSystem;

impl OsFileSystem {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[derive(Debug)]
pub struct OsInputFile {
    bytes: crate::host::fs::InputBytes,
    path: PathBuf,
    /// The modification timestamp of the input file just before we opened it. We expect our input
    /// files not to change while we're running.
    modification_time: std::time::SystemTime,
    metadata: std::fs::Metadata,
}

impl InputFileData for OsInputFile {
    fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn verify_unchanged(&self) -> std::io::Result<bool> {
        Ok(std::fs::metadata(&self.path)?.modified()? == self.modification_time)
    }

    fn release_memory(&self) {
        crate::host::fs::release_input_memory(&self.bytes);
    }
}

enum OsOutputBuffer {
    Mmap(memmap2::MmapMut),
    InMemory(Vec<u8>),
}

pub struct OsOutputFile {
    file: File,
    buffer: OsOutputBuffer,
    path: Arc<Path>,
    cleanup_on_drop: bool,
}

impl OutputFileData for OsOutputFile {
    fn bytes(&self) -> &[u8] {
        match &self.buffer {
            OsOutputBuffer::Mmap(mmap) => mmap,
            OsOutputBuffer::InMemory(bytes) => bytes,
        }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        match &mut self.buffer {
            OsOutputBuffer::Mmap(mmap) => mmap,
            OsOutputBuffer::InMemory(bytes) => bytes,
        }
    }

    fn finish_writing(&mut self) -> Result {
        let buffer = std::mem::replace(&mut self.buffer, OsOutputBuffer::InMemory(Vec::new()));
        if let OsOutputBuffer::InMemory(bytes) = &buffer {
            self.file
                .write_all(bytes)
                .with_context(|| format!("Failed to write to {}", self.path.display()))?;
        }

        drop(buffer);

        // Making the file executable is best-effort only. For example if we're writing to a pipe or
        // something, it isn't going to work and that's OK.
        let _ = make_executable(&self.file);

        Ok(())
    }

    fn commit(mut self) {
        self.cleanup_on_drop = false;
    }

    fn invalidate(&mut self, len: usize) {
        if let OsOutputBuffer::Mmap(output) = &mut self.buffer {
            crate::host::fs::invalidate_mapped_output(output, len);
        }
    }
}

impl OsOutputFile {
    fn remove_failed_output(&self) -> Result {
        let metadata = self.file.metadata()?;
        if !metadata.is_file() {
            return Ok(());
        }

        match std::fs::symlink_metadata(&self.path) {
            Ok(path_metadata) if path_metadata.is_file() => {
                std::fs::remove_file(&self.path).context("Failed to remove output")?;
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Failed to stat output for cleanup"),
        }
        Ok(())
    }
}

impl Drop for OsOutputFile {
    fn drop(&mut self) {
        if self.cleanup_on_drop {
            // Ensure any mmap is dropped first.
            self.buffer = OsOutputBuffer::InMemory(Vec::new());

            if let Err(error) = self.remove_failed_output() {
                let _ = writeln!(
                    std::io::stderr(),
                    "wild: failed to clean up `{}`: {error:?}",
                    self.path.display()
                );
            }
        }
    }
}

impl FileSystem for OsFileSystem {
    type Input = OsInputFile;
    type Output = OsOutputFile;

    fn read_to_string(&self, path: &Path) -> Result<String> {
        Ok(std::fs::read_to_string(path)?)
    }

    fn open_input(
        &self,
        path: &Path,
        prepopulate_maps: bool,
    ) -> Result<(Self::Input, Option<Arc<File>>)> {
        let file = File::open(path)
            .with_context(|| format!("Failed to open input file `{}`", path.display()))?;

        let metadata = file
            .metadata()
            .with_context(|| format!("Failed to stat input file `{}`", path.display()))?;
        let modification_time = metadata.modified().with_context(|| {
            format!("Failed to read file modification time `{}`", path.display())
        })?;

        let bytes = crate::host::fs::read_input(&file, path, prepopulate_maps)?;

        Ok((
            OsInputFile {
                bytes,
                path: path.to_owned(),
                modification_time,
                metadata,
            },
            Some(Arc::new(file)),
        ))
    }

    fn file_type(&self, path: &Path) -> Result<FileType> {
        let ty = std::fs::metadata(path)?.file_type();
        Ok(if ty.is_file() {
            FileType::File
        } else if ty.is_dir() {
            FileType::Directory
        } else {
            FileType::Other
        })
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        Ok(std::fs::canonicalize(path)?)
    }

    fn absolute_path(&self, path: &Path) -> Result<PathBuf> {
        Ok(std::path::absolute(path)?)
    }

    fn create_output(&self, path: Arc<Path>, options: OutputOptions) -> Result<Self::Output> {
        // Replacement options apply only to regular files. In particular, never replace a device
        // node or a symlink to one, even when --no-update-in-place was explicitly requested.
        let replacement_mode = if std::fs::metadata(&path).is_ok_and(|meta| !meta.is_file()) {
            FileReplacementMode::UpdateInPlace
        } else {
            options.file_replacement_mode
        };

        let (file, created) = if replacement_mode == FileReplacementMode::UnlinkAndReplace {
            delete_old_output(&path)?;
            (create_new_output(&path)?, true)
        } else {
            match open_output(&path) {
                Ok(opened) => opened,
                Err(error)
                    if error.kind() == ErrorKind::ExecutableFileBusy
                        && replacement_mode == FileReplacementMode::UpdateInPlaceWithFallback =>
                {
                    (unlink_and_recreate(&path)?, true)
                }
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("Failed to open `{}`", path.display()));
                }
            }
        };

        let mut output = OsOutputFile {
            file,
            buffer: OsOutputBuffer::InMemory(Vec::new()),
            path,
            cleanup_on_drop: created,
        };

        if replacement_mode == FileReplacementMode::UpdateInPlaceWithFallback {
            let metadata = output
                .file
                .metadata()
                .with_context(|| format!("Failed to stat output `{}`", output.path.display()))?;
            if metadata.is_file() && crate::host::fs::may_have_multiple_links(&metadata) {
                output.file = unlink_and_recreate(&output.path)?;
                output.cleanup_on_drop = true;
            }
        }

        let file = &output.file;
        let path = &output.path;
        let defaults = OutputFileDefaults::for_file(file);

        let fallocate = options
            .fallocate
            .unwrap_or_else(|| defaults.should_fallocate(file, options.size));
        let huge_pages_required = options.madvise_huge_pages == Some(true);
        let madvise_huge_pages = options
            .madvise_huge_pages
            .unwrap_or(defaults.madvise_huge_pages);
        let file_write_mode = options.write_mode.unwrap_or(defaults.write_mode);

        if huge_pages_required && matches!(file_write_mode, FileWriteMode::BufferThenWrite) {
            bail!("--madvise-huge-pages requires mmapped output file");
        }

        output.cleanup_on_drop = true;
        let set_len_result = file.set_len(options.size);

        // Extending the file with `set_len` doesn't reserve space for it, so if the filesystem is
        // full, writing through the mapping would later fail with SIGBUS. Running out of space
        // therefore has to be reported here, even if we weren't asked to preallocate. Other
        // failures, e.g. because fallocate isn't supported, matter only if it was requested.
        if fallocate
            && let Err(error) = crate::host::fs::preallocate(file, options.size)
            && (options.fallocate.is_some()
                || matches!(
                    error.kind(),
                    ErrorKind::StorageFull | ErrorKind::QuotaExceeded
                ))
        {
            return Err(error).with_context(|| format!("Failed to fallocate `{}`", path.display()));
        }

        let buffer = match file_write_mode {
            FileWriteMode::Mmap => {
                // For some types of output file (e.g. character devices) we can't mmap, so we try
                // to mmap the file and if it fails, fall back to non-mmapped output.
                match set_len_result {
                    Ok(()) => match unsafe { MmapOptions::new().map_mut(file) } {
                        Ok(mmap) => {
                            if let Err(error) =
                                advise_huge_pages_if_requested(&mmap, madvise_huge_pages)
                                && huge_pages_required
                            {
                                return Err(error).with_context(|| {
                                    format!("madvise huge pages failed for `{}`", path.display())
                                });
                            }
                            OsOutputBuffer::Mmap(mmap)
                        }
                        Err(error) if huge_pages_required => {
                            return Err(error).with_context(|| {
                                format!(
                                    "--madvise-huge-pages requires mmap, but mmap of `{}` failed",
                                    path.display()
                                )
                            });
                        }
                        Err(_) => OsOutputBuffer::InMemory(vec![0; options.size as usize]),
                    },
                    Err(error) if huge_pages_required => {
                        return Err(error).with_context(|| {
                            format!("Failed to set size `{}` for mmap", path.display())
                        });
                    }
                    Err(_) => OsOutputBuffer::InMemory(vec![0; options.size as usize]),
                }
            }
            FileWriteMode::BufferThenWrite => {
                // Try to set the length of the file. We ignore failures here because it's expected
                // to fail for some types of files, e.g. /dev/null. If there's actually a problem
                // writing to the file, we'll discover that when we go to write the content later
                // on.
                let _ = set_len_result;
                OsOutputBuffer::InMemory(vec![0; options.size as usize])
            }
        };

        output.buffer = buffer;
        Ok(output)
    }

    fn open_output_for_update(
        &self,
        path: Arc<Path>,
        options: OutputOptions,
    ) -> Result<Self::Output> {
        let file = match File::options().read(true).write(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => {
                return replace_output_for_update(self, path, options);
            }

            Err(error) => {
                return Err(error).with_context(|| {
                    format!("Failed to open output `{}` for updating", path.display())
                });
            }
        };

        let metadata = file.metadata()?;

        ensure!(
            metadata.is_file(),
            "Cannot update a non-regular output file"
        );

        if crate::host::fs::may_have_multiple_links(&metadata) {
            drop(file);
            return replace_output_for_update(self, path, options);
        }

        check_update_size(&path, metadata.len(), options.size)?;
        // The caller guarantees exclusive modification and releases this mapping before execution.
        let buffer = unsafe { MmapOptions::new().map_mut(&file) }
            .with_context(|| format!("Failed to map output `{}` for updating", path.display()))?;
        advise_huge_pages_if_requested(&buffer, options.madvise_huge_pages == Some(true))?;

        Ok(OsOutputFile {
            file,
            buffer: OsOutputBuffer::Mmap(buffer),
            path,
            cleanup_on_drop: false,
        })
    }

    fn write_auxiliary(&self, path: &Path, bytes: &[u8]) -> Result {
        let file = File::create(path)?;
        (&file).write_all(bytes)?;
        Ok(())
    }

    fn same_file_checker(&self, path: &Path) -> impl Fn(&Self::Input) -> bool {
        let output = std::fs::metadata(path)
            .ok()
            .filter(std::fs::Metadata::is_file);
        move |input| {
            output
                .as_ref()
                .is_some_and(|output| crate::host::fs::is_same_file(output, &input.metadata))
        }
    }
}

fn delete_old_output(path: &Path) -> Result {
    let result = if rayon::current_num_threads() > 1 {
        let renamed_old_file = path.with_extension("delete");
        std::fs::rename(path, &renamed_old_file).map(|()| {
            // Unlinking large files can be slow, so continue linking while it's deleted.
            rayon::spawn(move || {
                crate::verbose_timing_phase!("Delete old output");
                let _ = std::fs::remove_file(renamed_old_file);
            });
        })
    } else {
        crate::timing_phase!("Delete old output");
        std::fs::remove_file(path)
    };
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => {
            Err(error).with_context(|| format!("Failed to remove output `{}`", path.display()))
        }
    }
}

fn open_output(path: &Path) -> std::io::Result<(File, bool)> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true);
    match options.create_new(true).open(path) {
        Ok(file) => Ok((file, true)),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            options.create_new(false);
            match options.open(path) {
                Ok(file) => Ok((file, false)),
                // Follow a dangling symlink.
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    options.create(true).open(path).map(|file| (file, true))
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

fn create_new_output(path: &Path) -> Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("Failed to create output `{}`", path.display()))
}

fn unlink_and_recreate(path: &Path) -> Result<File> {
    std::fs::remove_file(path)
        .with_context(|| format!("Failed to unlink output `{}`", path.display()))?;
    create_new_output(path)
}

fn advise_huge_pages_if_requested(mmap: &memmap2::MmapMut, requested: bool) -> Result {
    if requested {
        crate::host::fs::advise_huge_pages(mmap)?;
    }
    Ok(())
}

struct OutputFileDefaults {
    write_mode: FileWriteMode,
    fallocate: bool,
    /// Whether to fallocate only if the filesystem is short of space. Fallocate on some
    /// filesystems is slow, since it allocates and clears all the pages on one thread, whereas
    /// writing through the mapping does that on many. We only need it to turn running out of space
    /// into an error rather than SIGBUS, so there's no point in paying for it when there's plenty
    /// of space.
    fallocate_if_low_on_space: bool,
    madvise_huge_pages: bool,
}

impl OutputFileDefaults {
    fn for_file(file: &std::fs::File) -> Self {
        let mut defaults = Self {
            write_mode: if crate::host::os::IS_MACOS {
                FileWriteMode::BufferThenWrite
            } else {
                FileWriteMode::Mmap
            },
            fallocate: false,
            fallocate_if_low_on_space: false,
            madvise_huge_pages: true,
        };

        match crate::host::fs::filesystem_kind(file) {
            // Multi-threaded write performance with BTRFS is terrible without huge pages and when
            // using huge pages with Linux < 7.2. It's substantially faster to just buffer it all in
            // memory then write it afterwards.
            Some(FilesystemKind::Btrfs)
                if crate::host::os::kernel_version().is_none_or(|version| version < (7, 2)) =>
            {
                defaults.write_mode = FileWriteMode::BufferThenWrite;
                defaults.madvise_huge_pages = false;
            }
            // vfat isn't quite as bad as BTRFS in this regard, but it's still at least 4-10% faster
            // if we avoid mmap.
            Some(FilesystemKind::Vfat) => {
                defaults.write_mode = FileWriteMode::BufferThenWrite;
            }
            // Fallocate reserves space up front, so that we get an error rather than SIGBUS if the
            // filesystem fills up while we write through the mapping.
            Some(FilesystemKind::Ext4 | FilesystemKind::Xfs) => {
                defaults.fallocate = true;
            }
            Some(FilesystemKind::Tmpfs) => {
                defaults.fallocate_if_low_on_space = true;
            }
            Some(FilesystemKind::Btrfs | FilesystemKind::Other) | None => {}
        }

        defaults
    }

    fn should_fallocate(&self, file: &std::fs::File, output_size: u64) -> bool {
        self.fallocate
            || (self.fallocate_if_low_on_space
                && crate::host::fs::available_space(file).is_some_and(|available| {
                    // Allow for other things using space while we write.
                    available < output_size.saturating_mul(2)
                }))
    }
}

/// Make the the supplied file executable by adding execute permissions for all users that have read
/// permissions. On hosts without execute permissions, this is a no-op.
pub fn make_executable(file: &File) -> Result {
    crate::host::fs::make_executable(file)
}

pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    crate::host::fs::path_from_bytes(bytes)
}
