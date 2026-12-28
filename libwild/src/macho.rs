use crate::FileSystem;
use crate::OutputKind;
use crate::alignment;
use crate::alignment::Alignment;
use crate::alignment::MACHO_PAGE_ALIGNMENT_VALUE;
use crate::args::macho::MachOArgs;
use crate::bail;
use crate::ensure;
use crate::error::Context;
use crate::error::Result;
use crate::file_kind::FileKind;
use crate::file_writer::copy_section_data;
use crate::grouping::SequencedInput;
use crate::input_data::FileId;
use crate::layout;
use crate::layout::CommonGroupState;
use crate::layout::HandlerData as _;
use crate::layout::Layout;
use crate::layout::OutputRecordLayout;
use crate::layout::Resolution;
use crate::layout::SectionGcUnit;
use crate::layout::StubLibraryLayoutState;
use crate::layout::SymbolCopyInfo;
use crate::layout::SymbolResolutions;
use crate::layout_rules::SectionKind;
use crate::layout_rules::SectionRule;
use crate::layout_rules::SectionRuleOutcome;
use crate::macho::output_section_id::CHAINED_FIXUP_TABLE;
use crate::macho::output_section_id::CODE_SIGNATURE;
use crate::macho::output_section_id::DATA_IN_CODE;
use crate::macho::output_section_id::EXPORTS_TRIE;
use crate::macho::output_section_id::FUNCTION_STARTS;
use crate::macho::output_section_id::LOAD_COMMANDS;
use crate::macho::output_section_id::LOAD_COMMANDS_PADDING;
use crate::macho::output_section_id::STRTAB;
use crate::macho::output_section_id::SYMTAB_GLOBAL;
use crate::macho_writer;
use crate::output_section_id::FILE_HEADER;
use crate::output_section_id::OrderEvent;
use crate::output_section_id::OutputOrderBuilder;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::SectionIdentity;
use crate::output_section_id::SectionName;
use crate::output_section_id::SectionOutputInfo;
use crate::output_section_map::OutputSectionMap;
use crate::output_section_part_map::OutputSectionPartMap;
use crate::part_id::PartId;
use crate::platform;
use crate::platform::Args;
use crate::platform::ObjectFile;
use crate::platform::Relaxation;
use crate::platform::SectionAttributes as _;
use crate::platform::SectionHeader as _;
use crate::platform::Symbol as _;
use crate::program_segments::ProgramSegmentId;
use crate::program_segments::ProgramSegments;
use crate::resolution;
use crate::resolution::SectionSlot;
use crate::symbol::UnversionedSymbolName;
use crate::symbol_db::SymbolId;
use crate::symbol_db::Visibility;
use crate::timing_phase;
use crate::value_flags::ValueFlags;
use crate::verbose_timing_phase;
use itertools::Itertools;
use linker_utils::elf::RelocationKind;
use linker_utils::elf::RelocationKindInfo;
use linker_utils::elf::RelocationSize;
use linker_utils::relaxation::opt_input_to_output;
use object::Endianness;
use object::SectionIndex;
use object::SymbolIndex;
use object::macho;
use object::macho::ARM64_RELOC_SUBTRACTOR;
use object::macho::N_ABS;
use object::macho::N_EXT;
use object::macho::N_PEXT;
use object::macho::N_SECT;
use object::macho::N_WEAK_DEF;
use object::macho::RelocationInfo;
use object::macho::S_ATTR_EXT_RELOC;
use object::macho::S_ATTR_LOC_RELOC;
use object::macho::S_ATTR_PURE_INSTRUCTIONS;
use object::macho::S_ATTR_SOME_INSTRUCTIONS;
use object::macho::S_GB_ZEROFILL;
use object::macho::S_THREAD_LOCAL_REGULAR;
use object::macho::S_THREAD_LOCAL_VARIABLES;
use object::macho::S_THREAD_LOCAL_ZEROFILL;
use object::macho::S_ZEROFILL;
use object::macho::SECTION_ATTRIBUTES;
use object::macho::SEG_LINKEDIT;
use object::macho::Section64;
pub use object::macho::SectionFlags;
use object::read::macho::MachHeader;
use object::read::macho::Nlist;
use object::read::macho::Section;
use object::read::macho::Segment;
use rayon::iter::IntoParallelRefIterator;
use rayon::iter::ParallelIterator;
use rayon::slice::ParallelSliceMut;
use std::borrow::Cow;
use std::mem::offset_of;
use std::num::NonZeroU8;
use std::num::NonZeroU64;
use std::slice::Iter;
use std::sync::atomic::Ordering;
use zerocopy::FromBytes;

// Useful format documents:
// - https://github.com/aidansteele/osx-abi-macho-file-format-reference
// - https://alexdremov.me/mystery-of-mach-o-object-file-builders/

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct MachO;

pub(crate) fn link_for_arch<'data, F: FileSystem>(
    linker: &'data crate::Linker<F>,
    args: &'data MachOArgs,
) -> Result<crate::LinkerOutput<'data>> {
    if !(cfg!(feature = "macho") || args.common().experimental_platforms) {
        crate::bail!(
            "Mach-O support is still experimental. Rebuild with `--features macho` to enable it."
        );
    }

    linker.link_for_arch::<MachO, crate::macho_aarch64::MachOAArch64>(args)
}

#[repr(u32)]
#[derive(Clone, Copy)]
enum SinglePartSectionId {
    Strtab = crate::output_section_id::NUM_COMMON_SINGLE_PART_SECTIONS,
    Got,
    PltGot,
    SymtabGlobal,
    LinkEditSegment,
    LoadCommands,
    LoadCommandsPadding,
    CodeSignature,
    ChainedFixupTable,
    ExportsTrie,
    FunctionStarts,
    DataInCode,
    InitOffsets,
    UnwindInfo,

    // Must be last.
    Count,
}

pub(crate) mod part_id {
    use super::SinglePartSectionId;
    use crate::part_id::PartId;

    pub(crate) const STRTAB: PartId = SinglePartSectionId::Strtab.part_id();
    pub(crate) const GOT: PartId = SinglePartSectionId::Got.part_id();
    pub(crate) const PLT_GOT: PartId = SinglePartSectionId::PltGot.part_id();
    pub(crate) const SYMTAB_GLOBAL: PartId = SinglePartSectionId::SymtabGlobal.part_id();
    pub(crate) const LOAD_COMMANDS: PartId = SinglePartSectionId::LoadCommands.part_id();
    pub(crate) const LOAD_COMMANDS_PADDING: PartId =
        SinglePartSectionId::LoadCommandsPadding.part_id();
    pub(crate) const CODE_SIGNATURE: PartId = SinglePartSectionId::CodeSignature.part_id();
    pub(crate) const CHAINED_FIXUP_TABLE: PartId = SinglePartSectionId::ChainedFixupTable.part_id();
    pub(crate) const EXPORTS_TRIE: PartId = SinglePartSectionId::ExportsTrie.part_id();
    pub(crate) const FUNCTION_STARTS: PartId = SinglePartSectionId::FunctionStarts.part_id();
    pub(crate) const DATA_IN_CODE: PartId = SinglePartSectionId::DataInCode.part_id();
    pub(crate) const INIT_OFFSETS: PartId = SinglePartSectionId::InitOffsets.part_id();
    pub(crate) const COMPACT_UNWIND: PartId = SinglePartSectionId::UnwindInfo.part_id();
}

pub(crate) mod output_section_id {
    use super::SinglePartSectionId;
    use crate::output_section_id::OutputSectionId;

    pub(crate) const COMMON: OutputSectionId =
        crate::output_section_id::regular_section_base::<super::MachO>();
    pub(crate) const STRTAB: OutputSectionId = SinglePartSectionId::Strtab.output_section_id();
    pub(crate) const GOT: OutputSectionId = SinglePartSectionId::Got.output_section_id();
    pub(crate) const PLT_GOT: OutputSectionId = SinglePartSectionId::PltGot.output_section_id();
    pub(crate) const SYMTAB_GLOBAL: OutputSectionId =
        SinglePartSectionId::SymtabGlobal.output_section_id();
    pub(crate) const LINK_EDIT_SEGMENT: OutputSectionId =
        SinglePartSectionId::LinkEditSegment.output_section_id();
    pub(crate) const LOAD_COMMANDS: OutputSectionId =
        SinglePartSectionId::LoadCommands.output_section_id();
    pub(crate) const LOAD_COMMANDS_PADDING: OutputSectionId =
        SinglePartSectionId::LoadCommandsPadding.output_section_id();
    pub(crate) const CODE_SIGNATURE: OutputSectionId =
        SinglePartSectionId::CodeSignature.output_section_id();
    pub(crate) const CHAINED_FIXUP_TABLE: OutputSectionId =
        SinglePartSectionId::ChainedFixupTable.output_section_id();
    pub(crate) const EXPORTS_TRIE: OutputSectionId =
        SinglePartSectionId::ExportsTrie.output_section_id();
    pub(crate) const FUNCTION_STARTS: OutputSectionId =
        SinglePartSectionId::FunctionStarts.output_section_id();
    pub(crate) const DATA_IN_CODE: OutputSectionId =
        SinglePartSectionId::DataInCode.output_section_id();
    pub(crate) const INIT_OFFSETS: OutputSectionId =
        SinglePartSectionId::InitOffsets.output_section_id();
    pub(crate) const UNWIND_INFO: OutputSectionId =
        SinglePartSectionId::UnwindInfo.output_section_id();
}

const LE: Endianness = Endianness::Little;

/// Mach-O uses a zero page for all 32bit addresses and thus we begin the memory
/// offsets right after that (1GiB).
pub(crate) const MACHO_START_MEM_ADDRESS: u64 = 0x1_0000_0000;

/// The command alignment is 8B for 64-bit platforms.
pub(crate) const MACHO_COMMAND_ALIGNMENT: usize = 8;

/// A path to the default dynamic linker.
pub(crate) const DYLINKER_PATH: &[u8] = b"/usr/lib/dyld";

/// Section names
pub const UNWIND_INFO_SECTION_NAME: &str = "__unwind_info";
pub const COMPACT_UNWIND_SECTION_NAME: &str = "__compact_unwind";

// TODO: Getting the number of active segments in epilogue depends on determine_header_size
// which is called later for the prologue. We potentially over-allocate a couple of bytes.
pub(crate) const MAX_SEGMENT_COUNT: usize = 6;
pub(crate) const CHAINED_FIXUP_TABLE_BASE_SIZE: u64 = (size_of::<ChainedFixupsHeader>()
    + size_of::<u32>() * (MAX_SEGMENT_COUNT + /* leading segment count */ 1)
    + size_of::<ChainedStartsInSegment>() * MAX_SEGMENT_COUNT)
    as u64;
pub(crate) const CHAINED_FIXUP_IMPORT_SIZE: u64 = size_of::<u32>() as u64;
/// Import entry size when using `DYLD_CHAINED_IMPORT_ADDEND`, which appends an i32 addend.
pub(crate) const CHAINED_FIXUP_IMPORT_ADDEND_SIZE: u64 =
    CHAINED_FIXUP_IMPORT_SIZE + size_of::<i32>() as u64;
pub(crate) const CHAINED_FIXUP_PAGE_START_SIZE: u64 = size_of::<u16>() as u64;
pub(crate) const GOT_ENTRY_SIZE: u64 = 8;
pub(crate) const PLT_ENTRY_SIZE: u64 = 12;
pub(crate) const INIT_OFFSET_ENTRY_SIZE: u64 = size_of::<u32>() as u64;

type SectionHeader = Section64<crate::macho::Endianness>;
type SectionTable<'data> = &'data [Section64<crate::macho::Endianness>];
type SymbolTable<'data> = object::read::macho::SymbolTable<'data, macho::MachHeader64<Endianness>>;
type SymtabEntry = object::macho::Nlist64<Endianness>;
type Relocation = object::macho::Relocation<Endianness>;

pub(crate) type FileHeader = object::macho::MachHeader64<Endianness>;
pub(crate) type SegmentCommand = object::macho::SegmentCommand64<Endianness>;
pub(crate) type SectionEntry = object::macho::Section64<Endianness>;
pub(crate) type EntryPointCommand = object::macho::EntryPointCommand<Endianness>;
pub(crate) type DylinkerCommand = object::macho::DylinkerCommand<Endianness>;
pub(crate) type DylibCommand = object::macho::DylibCommand<Endianness>;
pub(crate) type RpathCommand = object::macho::RpathCommand<Endianness>;
pub(crate) type CodeSignatureCommand = object::macho::LinkeditDataCommand<Endianness>;
pub(crate) type DyldChainedFixupsCommand = object::macho::LinkeditDataCommand<Endianness>;
pub(crate) type ChainedFixupsHeader = object::macho::DyldChainedFixupsHeader<Endianness>;
pub(crate) type ChainedStartsInSegment = object::macho::DyldChainedStartsInSegment<Endianness>;
pub(crate) type SymtabCommand = object::macho::SymtabCommand<Endianness>;
pub(crate) type BuildVersionCommand = object::macho::BuildVersionCommand<Endianness>;
pub(crate) type BuildToolVersion = object::macho::BuildToolVersion<Endianness>;
pub(crate) type UuidCommand = object::macho::UuidCommand<Endianness>;
pub(crate) type DataInCodeEntry = object::macho::DataInCodeEntry<Endianness>;

pub(crate) const CS_SECTION_ALIGNMENT_EXP: u8 = 4;
pub(crate) const CS_SECTION_ALIGNMENT: u64 = 2u64.pow(CS_SECTION_ALIGNMENT_EXP as u32);

pub(crate) const CS_BLOB_HEADERS_SIZE: u64 =
    (size_of::<macho::CsSuperBlob>() + size_of::<macho::CsBlobIndex>()) as u64;
pub(crate) const CS_CODE_DIRECTORY_SIZE: u64 = (size_of::<macho::CsCodeDirectoryV0>()
    + size_of::<macho::CsCodeDirectoryV1>()
    + size_of::<macho::CsCodeDirectoryV2>()
    + size_of::<macho::CsCodeDirectoryV3>()
    + size_of::<macho::CsCodeDirectoryV4>()) as u64;
pub(crate) const CS_HEADERS_SIZE: u64 = CS_BLOB_HEADERS_SIZE + CS_CODE_DIRECTORY_SIZE;
pub(crate) const CS_BLOCK_SIZE_EXP: u8 = 14;
pub(crate) const CS_BLOCK_SIZE: usize = 2usize.pow(CS_BLOCK_SIZE_EXP as u32);
// SHA-256 is being used
pub(crate) const CS_HASH_SIZE: u8 = 32;

pub(crate) fn code_signature_identifier(args: &MachOArgs) -> &[u8] {
    args.output()
        .file_name()
        .expect("File name should be present at this point")
        .as_encoded_bytes()
}

pub(crate) fn code_signature_padded_identifier_size(args: &MachOArgs) -> u64 {
    (code_signature_identifier(args).len() as u64 + 1).next_multiple_of(CS_SECTION_ALIGNMENT)
}

// Includes the terminating NUL. Use the target's value rather than a host libc constant.
const MAXPATHLEN: usize = 1024;

pub(crate) fn load_dylib_command_size(path: &[u8]) -> usize {
    (size_of::<DylibCommand>() + path.len() + 1).next_multiple_of(MACHO_COMMAND_ALIGNMENT)
}

pub(crate) fn rpath_command_size(path: &[u8]) -> usize {
    (size_of::<RpathCommand>() + path.len() + 1).next_multiple_of(MACHO_COMMAND_ALIGNMENT)
}

// TODO: promote to object crate

#[derive(FromBytes, Clone, Copy, Debug)]
#[repr(C)]
pub(crate) struct UnwindInfoEntry {
    pub(crate) start: u64,
    pub(crate) length: u32,
    pub(crate) encoding: u32,
    pub(crate) personality: u64,
    pub(crate) lsda: u64,
}

pub(crate) const START_FIELD_OFFSET: usize = offset_of!(UnwindInfoEntry, start);
pub(crate) const PERSONALITY_FIELD_OFFSET: usize = offset_of!(UnwindInfoEntry, personality);
pub(crate) const LSDA_FIELD_OFFSET: usize = offset_of!(UnwindInfoEntry, lsda);

#[derive(Debug, Clone)]
pub(crate) struct UnwindInfoWithRelocs {
    pub(crate) entry: UnwindInfoEntry,
    pub(crate) start_relocation: Option<RelocationInfo>,
    pub(crate) personality_relocation: Option<RelocationInfo>,
    // Definition of the personality symbol used for getting the function index
    // that's added to the `encoding`.
    pub(crate) personality_symbol_id: Option<SymbolId>,
    pub(crate) lsda_relocation: Option<RelocationInfo>,
    pub(crate) file_id: FileId,
}

#[derive(Debug)]
pub(crate) struct ResolvedUnwindInfo {
    pub(crate) entry: UnwindInfoEntry,
    pub(crate) start_address: u64,
    // Personality function GOT slot address.
    pub(crate) personality_address: Option<u64>,
    // Definition of the personality symbol used for getting the function index
    // that's added to the `encoding`.
    pub(crate) personality_symbol_id: Option<SymbolId>,
    pub(crate) lsda_address: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) struct SegmentName([u8; 16]);

impl SegmentName {
    pub(crate) const PAGEZERO: Self = Self::from_bytes(b"__PAGEZERO");
    pub(crate) const TEXT: Self = Self::from_bytes(b"__TEXT");
    pub(crate) const DATA: Self = Self::from_bytes(b"__DATA");
    pub(crate) const DATA_CONST: Self = Self::from_bytes(b"__DATA_CONST");
    pub(crate) const LINKEDIT: Self = Self::from_bytes(b"__LINKEDIT");
    pub(crate) const LLVM: Self = Self::from_bytes(b"__LLVM");

    pub(crate) const fn into_bytes(self) -> [u8; 16] {
        self.0
    }

    const fn from_bytes(name: &[u8]) -> Self {
        assert!(name.len() <= 16);
        let mut bytes = [0; 16];
        bytes.split_at_mut(name.len()).0.copy_from_slice(name);
        Self(bytes)
    }

    fn is_writable(self) -> bool {
        !matches!(self, Self::PAGEZERO | Self::TEXT | Self::LINKEDIT)
    }
}

impl std::fmt::Display for SegmentName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = String::from_utf8_lossy(&self.0);
        write!(f, "{}", name.trim_end_matches('\0'))
    }
}

#[derive(Debug, Default)]
pub(crate) struct LayoutExt {
    pub(crate) reexports: Vec<Reexport>,
    pub(crate) exports_trie: crate::trie::PreparedTrie,
    pub(crate) function_starts: Vec<u8>,
    /// Output LC_DATA_IN_CODE entries, sorted by offset.
    pub(crate) data_in_code: Vec<DataInCodeEntry>,
    /// Imported STUB library symbols, sorted by GOT.
    pub(crate) imported_symbols: Vec<ImportedSymbolWithResolution>,
    /// Additional entries of the chained fixups import table, placed after `imported_symbols`.
    pub(crate) imports_with_addend: Vec<ImportWithAddend>,
    /// Final addresses of initializer functions, in input relocation order.
    pub(crate) init_function_addresses: Vec<u64>,
    pub(crate) fixups: Vec<Fixup>,
    pub(crate) unwind_info_entries: Vec<Vec<UnwindInfoWithRelocs>>,
}

/// Metadata resolved from addresses before joining with exports-trie construction.
#[derive(Debug, Default)]
pub(crate) struct AddressLayoutExt {
    imported_symbols: Vec<ImportedSymbolWithResolution>,
    init_function_addresses: Vec<u64>,
    fixups: Vec<Fixup>,
}

#[derive(Debug, Default)]
pub(crate) struct FinaliseSizesExt {
    reexports: Vec<Reexport>,
    imported_libraries: Vec<FileId>,
    imported_symbols: Vec<SymbolId>,
    init_functions: Vec<SymbolId>,
    pending_fixups: Vec<PendingFixup>,
    /// Sorted and deduplicated.
    imports_with_addend: Vec<ImportWithAddend>,
    unwind_info_entries: Vec<Vec<UnwindInfoWithRelocs>>,
    local_got_entries: Vec<SymbolId>,
}

#[derive(Debug, Default)]
pub(crate) struct ObjectLayoutStateExt {
    init_functions: Vec<SymbolId>,
    unwind_info_entries: Vec<Vec<UnwindInfoWithRelocs>>,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct PreludeLayoutExt {
    pub(crate) imported_library_file_ids: Vec<FileId>,
    pub(crate) load_dylib_command_sizes: Vec<usize>,
    pub(crate) load_command_count: usize,
}

pub(crate) struct ExportNames<'scope, 'data> {
    definitions: &'scope [layout::DynamicSymbolDefinition<'data, MachO>],
    reexports: &'scope [Reexport],
}

impl<'scope, 'data> ExportNames<'scope, 'data> {
    pub(crate) fn new(
        definitions: &'scope [layout::DynamicSymbolDefinition<'data, MachO>],
        reexports: &'scope [Reexport],
    ) -> Self {
        Self {
            definitions,
            reexports,
        }
    }

    pub(crate) fn get(&self, index: usize) -> &'scope [u8] {
        if index < self.definitions.len() {
            self.definitions[index].name
        } else {
            &self.reexports[index - self.definitions.len()].name
        }
    }

    fn iter(&self) -> impl Iterator<Item = &'scope [u8]> {
        (0..self.definitions.len() + self.reexports.len()).map(|index| self.get(index))
    }
}

#[derive(derive_more::Debug, Clone, Copy)]
pub(crate) struct ImportedSymbolWithResolution {
    pub(crate) symbol_id: SymbolId,
    pub(crate) got_address: Option<NonZeroU64>,
    pub(crate) plt_address: Option<NonZeroU64>,
}

/// An imported symbol together with an addend that's too large to be stored in the bind fixup
/// itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ImportWithAddend {
    pub(crate) symbol_id: SymbolId,
    pub(crate) addend: i32,
}

#[derive(Debug)]
struct PendingFixup {
    file_id: FileId,
    section_index: SectionIndex,
    output_section_id: OutputSectionId,
    offset_in_section: u64,
    kind: PendingFixupKind,
}

#[derive(Debug)]
enum PendingFixupKind {
    Rebase,
    Bind { symbol_id: SymbolId, addend: i64 },
}

#[derive(Debug)]
pub(crate) struct Fixup {
    pub(crate) address: u64,
    pub(crate) kind: FixupKind,
}

#[derive(Debug)]
pub(crate) enum FixupKind {
    Rebase {
        // Used for obtaining the target symbol address in a local GOT entry.
        target_address: Option<u64>,
    },
    Bind {
        ordinal: u64,
        // Larger (or negative) addends are stored in the import that `ordinal` refers to.
        inline_addend: u8,
    },
}

#[derive(derive_more::Debug)]
pub(crate) struct File<'data> {
    #[debug(skip)]
    pub(crate) data: &'data [u8],
    #[debug(skip)]
    pub(crate) symbols: SymbolTable<'data>,
    #[allow(unused)]
    pub(crate) flags: object::macho::FileFlags,
    kind: ObjectKind<'data>,
}

#[derive(Debug)]
enum ObjectKind<'data> {
    Regular(RegularObject<'data>),
    Dylib(Dylib<'data>),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Dylib<'data> {
    pub(crate) install_name: &'data [u8],
    pub(crate) current_version: macho::Version,
    pub(crate) compatibility_version: macho::Version,
}

#[derive(derive_more::Debug)]
struct RegularObject<'data> {
    #[debug(skip)]
    pub(crate) sections: SectionTable<'data>,
    #[debug(skip)]
    data_in_code: &'data [DataInCodeEntry],
}

impl<'data> platform::ObjectFile<'data> for File<'data> {
    type Platform = MachO;

    fn parse_bytes(input: &'data [u8], is_dynamic: bool) -> Result<Self> {
        let header = macho::MachHeader64::<object::Endianness>::parse(input, 0)?;
        let mut commands = header.load_commands(LE, input, 0)?;

        let mut symbols = None;
        let mut sections = None;
        let mut dylib = None;
        let mut data_in_code = None;

        while let Some(command) = commands.next()? {
            if let Some(symtab_command) = command.symtab()? {
                ensure!(symbols.is_none(), "At most one symtab command expected");
                symbols = Some(symtab_command.symbols::<macho::MachHeader64<_>, _>(LE, input)?);
            } else if is_dynamic && command.cmd() == macho::LC_ID_DYLIB {
                ensure!(dylib.is_none(), "Duplicate LC_ID_DYLIB command");
                let id = command.data::<macho::DylibCommand<Endianness>>()?;

                dylib = Some(Dylib {
                    install_name: command
                        .string(LE, id.dylib.name)
                        .context("Invalid LC_ID_DYLIB install name")?,
                    current_version: id.dylib.current_version.get(LE),
                    compatibility_version: id.dylib.compatibility_version.get(LE),
                });
            } else if !is_dynamic
                && let Some((segment_command, segment_data)) = command.segment_64()?
            {
                ensure!(sections.is_none(), "At most one segment command expected");
                let section_list = segment_command.sections(LE, segment_data)?;
                sections = Some(section_list);
            } else if !is_dynamic && command.cmd() == macho::LC_DATA_IN_CODE {
                ensure!(data_in_code.is_none(), "Duplicate LC_DATA_IN_CODE command");
                let table = command.data::<macho::LinkeditDataCommand<Endianness>>()?;
                let size = table.datasize.get(LE) as usize;
                data_in_code = Some(
                    object::ReadRef::read_slice_at(
                        input,
                        table.dataoff.get(LE).into(),
                        size / size_of::<DataInCodeEntry>(),
                    )
                    .ok()
                    .context("LC_DATA_IN_CODE table is out of bounds")?,
                );
            }
        }

        let kind = if is_dynamic {
            ObjectKind::Dylib(dylib.context("Missing LC_ID_DYLIB command")?)
        } else {
            ObjectKind::Regular(RegularObject {
                sections: sections.ok_or("Missing segment command")?,
                data_in_code: data_in_code.unwrap_or_default(),
            })
        };

        Ok(File {
            data: input,
            symbols: symbols.ok_or("Missing symbol table")?,
            flags: header.flags(LE),
            kind,
        })
    }

    fn parse(input: &crate::input_data::InputBytes<'data>, _args: &MachOArgs) -> Result<Self> {
        // TODO
        Self::parse_bytes(input.data, input.kind == FileKind::MachODylib)
    }

    fn is_dynamic(&self) -> bool {
        matches!(self.kind, ObjectKind::Dylib(_))
    }

    fn num_symbols(&self) -> usize {
        self.symbols.len()
    }

    fn symbols_iter(&self) -> impl Iterator<Item = &SymtabEntry> {
        self.symbols.iter()
    }

    fn symbol(&self, index: object::SymbolIndex) -> Result<&SymtabEntry> {
        Ok(self.symbols.symbol(index)?)
    }

    fn section_size(&self, header: &SectionHeader) -> Result<u64> {
        Ok(header.size.get(LE))
    }

    fn symbol_name(&self, symbol: &SymtabEntry) -> Result<&'data [u8]> {
        Ok(symbol.name(LE, self.symbols.strings())?)
    }

    fn symbol_offset_in_section(
        &self,
        symbol: &SymtabEntry,
        section_index: object::SectionIndex,
    ) -> Result<u64> {
        let section = self.section(section_index)?;
        // On Mach-O the symbol value is the global offset, not a relative to the start of a
        // section.
        symbol
            .n_value
            .get(LE)
            .checked_sub(section.addr.get(LE))
            .context("Mach-O symbol value is before its section address")
    }

    fn num_sections(&self) -> usize {
        self.sections().len()
    }

    fn section_iter<'a>(&'a self) -> Iter<'a, SectionHeader> {
        self.sections().iter()
    }

    fn enumerate_sections(&self) -> impl Iterator<Item = (object::SectionIndex, &SectionHeader)> {
        self.sections()
            .iter()
            .enumerate()
            .map(|(i, section)| (object::SectionIndex(i), section))
    }

    #[inline(always)]
    fn section(&self, index: object::SectionIndex) -> Result<&SectionHeader> {
        self.sections()
            .get(index.0)
            .context("section index out of range")
    }

    fn section_by_name(&self, name: &str) -> Option<(object::SectionIndex, &SectionHeader)> {
        self.sections()
            .iter()
            .enumerate()
            .find(|(_, section)| section.name() == name.as_bytes())
            .map(|(index, section)| (object::SectionIndex(index), section))
    }

    fn symbol_section(
        &self,
        symbol: &SymtabEntry,
        _index: object::SymbolIndex,
    ) -> Result<Option<object::SectionIndex>> {
        if symbol.n_type.typ() == N_SECT && symbol.n_sect != 0 {
            // The index is one-based, NO_SECT == 0, marks a missing section for the symbol.
            Ok(Some(object::SectionIndex(usize::from(symbol.n_sect - 1))))
        } else {
            Ok(None)
        }
    }

    fn symbol_versions(&self) -> &[()] {
        todo!()
    }

    fn dynamic_symbol_used(
        &self,
        symbol_index: object::SymbolIndex,
        file: &mut layout::DynamicLayoutState<'data, MachO>,
    ) -> Result {
        file.format_specific
            .imported_symbols
            .push(file.symbol_id_range.input_to_id(symbol_index));
        Ok(())
    }

    fn finalise_sizes_dynamic(
        &self,
        _lib_name: &[u8],
        _state: &mut DynamicLayoutStateExt,
        _mem_sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) -> Result {
        Ok(())
    }

    fn apply_non_addressable_indexes_dynamic(
        &self,
        _indexes: &mut NonAddressableIndexes,
        _counts: &mut (),
        _state: &mut DynamicLayoutStateExt,
    ) -> Result {
        Ok(())
    }

    fn section_name(&self, index: object::SectionIndex) -> Result<&'data [u8]> {
        let section = self
            .sections()
            .get(index.0)
            .context("section index out of range")?;
        Ok(section.name())
    }

    fn raw_section_data(&self, section: &SectionHeader) -> Result<&'data [u8]> {
        section
            .data(LE, self.data, section.offset(LE).into())
            .context("cannot get section data")
    }

    fn section_data(
        &self,
        section: &SectionHeader,
        _member: &bumpalo_herd::Member<'data>,
        loaded_metrics: &crate::resolution::LoadedMetrics,
    ) -> Result<&'data [u8]> {
        let data = self.raw_section_data(section)?;
        loaded_metrics
            .loaded_bytes
            .fetch_add(data.len(), Ordering::Relaxed);
        Ok(data)
    }

    fn copy_section_data(&self, section: &SectionHeader, out: &mut [u8]) -> Result {
        let data = section
            .data(LE, self.data, section.offset(LE).into())
            .context("cannot get section data")?;
        copy_section_data(data, out);

        Ok(())
    }

    fn section_data_cow(&self, _section: &SectionHeader) -> Result<std::borrow::Cow<'data, [u8]>> {
        todo!()
    }

    fn section_alignment(&self, section: &SectionHeader) -> Result<u64> {
        Ok(2u64.pow(section.align(LE)))
    }

    fn relocations(
        &self,
        index: object::SectionIndex,
        _relocations: &(),
    ) -> Result<RelocationList<'data>> {
        Ok(RelocationList {
            relocations: self
                .sections()
                .get(index.0)
                .context("section index out of range")?
                .relocations(LE, self.data)?,
        })
    }

    fn parse_relocations(&self) -> Result<()> {
        Ok(())
    }

    fn symbol_version_debug(&self, _symbol_index: object::SymbolIndex) -> Option<String> {
        None
    }

    fn section_display_name(&self, index: object::SectionIndex) -> Cow<'data, str> {
        self.section_name(index).map_or_else(
            |_| format!("<index {}>", index.0).into(),
            String::from_utf8_lossy,
        )
    }

    fn dynamic_tag_values(&self) -> Option<DynamicTagValues<'data>> {
        match self.kind {
            ObjectKind::Regular(_) => None,
            ObjectKind::Dylib(_) => Some(DynamicTagValues::default()),
        }
    }

    fn get_version_names(&self) -> Result<()> {
        Ok(())
    }

    fn get_symbol_name_and_version(
        &self,
        symbol: &SymtabEntry,
        _local_index: usize,
        _version_names: &(),
    ) -> Result<RawSymbolName<'data>> {
        Ok(RawSymbolName {
            name: self.symbol_name(symbol)?,
        })
    }

    fn should_enforce_undefined(
        &self,
        _resources: &crate::layout::GraphResources<'data, '_, Self::Platform>,
    ) -> bool {
        todo!()
    }

    fn verneed_table(&self) -> Result<VerneedTable<'data>> {
        Ok(VerneedTable { _phantom: &[] })
    }

    fn process_gnu_note_section(
        &self,
        _state: &mut ObjectLayoutStateExt,
        _section_index: object::SectionIndex,
    ) -> Result {
        todo!()
    }

    fn dynamic_tags(&self) -> Result<&'data [()]> {
        todo!()
    }
}

impl platform::SectionHeader for SectionHeader {
    fn is_alloc(&self) -> bool {
        // TODO: Surely not everything is alloc. But this is for now consistent with
        // SectionFlags::is_alloc.
        true
    }

    fn is_writable(&self) -> bool {
        SegmentName::from_bytes(self.segment_name()).is_writable()
    }

    fn is_executable(&self) -> bool {
        self.flags
            .get(LE)
            .intersects(S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS)
    }

    fn is_tls(&self) -> bool {
        todo!()
    }

    fn is_merge_section(&self) -> bool {
        self.flags.get(LE).typ() == macho::S_CSTRING_LITERALS
    }

    fn is_strings(&self) -> bool {
        self.flags.get(LE).typ() == macho::S_CSTRING_LITERALS
    }

    fn should_retain(&self) -> bool {
        // TODO
        false
    }

    fn should_exclude(&self) -> bool {
        // TODO: We need support for sections backed by the Mach-O indirect symbol table for dynamic
        // linking.
        (self.flags.get(LE).intersects(macho::S_ATTR_DEBUG)
            && self.name() != COMPACT_UNWIND_SECTION_NAME.as_bytes())
            || matches!(
                SegmentName::from_bytes(self.segment_name()),
                SegmentName::PAGEZERO | SegmentName::LINKEDIT | SegmentName::LLVM
            )
            || matches!(
                self.flags.get(LE).typ(),
                macho::S_NON_LAZY_SYMBOL_POINTERS
                    | macho::S_LAZY_SYMBOL_POINTERS
                    | macho::S_SYMBOL_STUBS
                    | macho::S_LAZY_DYLIB_SYMBOL_POINTERS
                    | macho::S_THREAD_LOCAL_VARIABLE_POINTERS
            )
    }

    fn is_group(&self) -> bool {
        false
    }

    fn is_note(&self) -> bool {
        false
    }

    fn is_prog_bits(&self) -> bool {
        todo!()
    }

    fn is_no_bits(&self) -> bool {
        matches!(
            self.flags.get(LE).typ(),
            S_ZEROFILL | S_GB_ZEROFILL | S_THREAD_LOCAL_ZEROFILL
        )
    }

    fn is_null(&self) -> bool {
        false
    }
}

impl platform::SectionType for macho::SectionType {
    fn is_rela(&self) -> bool {
        todo!()
    }

    fn is_rel(&self) -> bool {
        todo!()
    }

    fn is_symtab(&self) -> bool {
        todo!()
    }

    fn is_strtab(&self) -> bool {
        todo!()
    }
}

impl platform::SectionFlags for SectionFlags {
    fn is_alloc(self) -> bool {
        true
    }
}

// Documentation link for Nlist64 type: https://leopard-adc.pepas.com/documentation/DeveloperTools/Conceptual/MachORuntime/Reference/reference.html
impl platform::Symbol for SymtabEntry {
    fn as_common(&self) -> Option<platform::CommonSymbol> {
        if !Nlist::is_common(self) {
            return None;
        }

        // Common symbols store their size in n_value.
        let alignment = Alignment {
            exponent: self.n_desc.get(LE).common_alignment(),
        };
        Some(platform::CommonSymbol {
            size: alignment.align_up(self.n_value.get(LE)),
            part_id: output_section_id::COMMON.regular_part_id::<MachO>(alignment),
            alignment,
        })
    }

    fn is_undefined(&self) -> bool {
        Nlist::is_undefined(self)
    }

    fn is_local(&self) -> bool {
        !self.n_type.contains(N_EXT)
    }

    fn is_absolute(&self) -> bool {
        self.n_type.typ() == N_ABS
    }

    fn is_weak(&self) -> bool {
        self.n_desc.get(LE).contains(N_WEAK_DEF)
    }

    fn visibility(&self) -> crate::symbol_db::Visibility {
        if self.n_type.contains(N_PEXT) {
            Visibility::Hidden
        } else {
            Visibility::Default
        }
    }

    fn value(&self) -> u64 {
        self.n_value.get(LE)
    }

    fn size(&self) -> u64 {
        if Nlist::is_common(self) {
            self.value()
        } else {
            0
        }
    }

    fn has_name(&self) -> bool {
        self.n_strx.get(LE) != 0
    }

    fn is_default_strippable(&self, name: &[u8]) -> bool {
        self.is_local() && name.starts_with(b"ltmp")
    }

    fn debug_string(&self) -> String {
        // TODO
        String::new()
    }

    fn is_tls(&self) -> bool {
        // TODO: derive from section name
        false
    }

    fn is_interposable(&self) -> bool {
        self.visibility() == Visibility::Default
    }

    fn is_func(&self) -> bool {
        // TODO: derive from section name
        false
    }

    fn is_ifunc(&self) -> bool {
        false
    }

    fn is_hidden(&self) -> bool {
        self.visibility() == Visibility::Hidden
    }

    fn is_gnu_unique(&self) -> bool {
        false
    }

    fn with_hidden(mut self, hidden: bool) -> Self {
        if hidden {
            self.n_type.insert(N_PEXT);
        } else {
            self.n_type.remove(N_PEXT);
        }
        self
    }
}

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct SectionAttributes {
    ty: macho::SectionType,
    attr: SectionFlags,
    writable: bool,
}

impl SectionAttributes {
    fn new(flags: SectionFlags, segment: Option<SegmentName>) -> Self {
        Self {
            ty: flags.typ(),
            attr: SectionFlags(flags.0 & SECTION_ATTRIBUTES),
            writable: segment.is_some_and(SegmentName::is_writable),
        }
    }
}

impl platform::SectionAttributes for SectionAttributes {
    const SECTION_FLAGS_PROPAGATION_MASK: SectionFlags = S_ATTR_EXT_RELOC.with(S_ATTR_LOC_RELOC);
    type Platform = MachO;

    fn merge(&mut self, rhs: Self) {
        self.ty = self.ty.max(rhs.ty);
        self.attr |= rhs.attr;
        self.writable |= rhs.writable;
    }

    fn apply(
        &self,
        output_sections: &mut crate::output_section_id::OutputSections<Self::Platform>,
        section_id: crate::output_section_id::OutputSectionId,
    ) {
        let info = output_sections.section_infos.get_mut(section_id);
        // TODO: For now, we copy what ELF does to break ties in types. This acts as a workaround
        // since S_REGULAR = 0 and more specialized types should win this tiebreak.
        info.section_attributes.ty = info.section_attributes.ty.max(self.ty);
        info.section_attributes.attr |= self.attr.without(Self::SECTION_FLAGS_PROPAGATION_MASK);
        info.section_attributes.writable |= self.writable;
    }

    fn is_null(&self) -> bool {
        false
    }

    fn is_alloc(&self) -> bool {
        true
    }

    fn is_executable(&self) -> bool {
        self.flags()
            .intersects(S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS)
    }

    fn is_tls(&self) -> bool {
        matches!(self.ty, S_THREAD_LOCAL_REGULAR | S_THREAD_LOCAL_ZEROFILL)
    }

    fn occupies_only_tls_address_space(&self) -> bool {
        false
    }

    fn is_writable(&self) -> bool {
        self.writable
    }

    fn is_no_bits(&self) -> bool {
        matches!(
            self.ty,
            S_ZEROFILL | S_GB_ZEROFILL | S_THREAD_LOCAL_ZEROFILL
        )
    }

    fn flags(&self) -> SectionFlags {
        self.attr.with_type(self.ty)
    }

    fn ty(&self) -> macho::SectionType {
        self.ty
    }

    fn set_to_default_type(&mut self) {}
}

pub(crate) struct NonAddressableIndexes {}

impl platform::NonAddressableIndexes for NonAddressableIndexes {
    fn new<P: platform::Platform>(_symbol_db: &crate::symbol_db::SymbolDb<P>) -> Self {
        NonAddressableIndexes {}
    }
}

impl platform::SegmentType for () {}

/// Represents an actual segment.
#[derive(Debug, Copy, Clone)]
pub(crate) struct ProgramSegmentDef {
    // TODO: When we implement -segprot, we should support both initprot and maxprot here.
    pub(crate) name: SegmentName,
    pub(crate) prot: macho::VmProt,
    pub(crate) flags: macho::SegmentFlags,
}

impl ProgramSegmentDef {
    fn new(name: SegmentName) -> Self {
        let (prot, flags) = match name {
            SegmentName::TEXT => (
                macho::VM_PROT_READ | macho::VM_PROT_EXECUTE,
                macho::SegmentFlags::default(),
            ),
            SegmentName::DATA_CONST => (
                macho::VM_PROT_READ | macho::VM_PROT_WRITE,
                macho::SG_READ_ONLY,
            ),
            SegmentName::LINKEDIT => (macho::VM_PROT_READ, macho::SegmentFlags::default()),
            _ => (
                macho::VM_PROT_READ | macho::VM_PROT_WRITE,
                macho::SegmentFlags::default(),
            ),
        };

        Self { name, prot, flags }
    }
}

impl std::fmt::Display for ProgramSegmentDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.name, f)
    }
}

impl platform::ProgramSegmentDef for ProgramSegmentDef {
    fn is_writable(self) -> bool {
        self.prot.contains(macho::VM_PROT_WRITE)
    }

    fn is_executable(self) -> bool {
        self.prot.contains(macho::VM_PROT_EXECUTE)
    }

    fn always_keep(self) -> bool {
        matches!(self.name, SegmentName::TEXT | SegmentName::LINKEDIT)
    }

    fn is_loadable(self) -> bool {
        true
    }

    fn is_stack(self) -> bool {
        false
    }

    fn is_tls(self) -> bool {
        false
    }

    fn order_key(self) -> usize {
        match self.name {
            SegmentName::TEXT => 0,
            SegmentName::DATA_CONST => 1,
            SegmentName::DATA => 2,
            SegmentName::LINKEDIT => 4,
            _ => 3,
        }
    }
}

pub(crate) struct BuiltInSectionDetails {
    pub(crate) kind: SectionKind<'static, MachO>,
    pub(crate) section_flags: SectionFlags,
    pub(crate) min_alignment: Alignment,
}

impl platform::BuiltInSectionDetails for BuiltInSectionDetails {}

const DEFAULT_DEFS: BuiltInSectionDetails = BuiltInSectionDetails {
    kind: SectionKind::Primary(SectionIdentity::new(SectionName(&[]), None)),
    section_flags: SectionFlags(0),
    min_alignment: alignment::MIN,
};

#[allow(unused)]
#[derive(Default, Debug, Clone, Copy)]
pub(crate) struct DynamicTagValues<'data> {
    phantom: &'data [u8],
}

#[derive(Debug)]
pub(crate) struct RelocationList<'data> {
    pub(crate) relocations: &'data [Relocation],
}

impl<'data> platform::RelocationList<'data> for RelocationList<'data> {
    fn num_relocations(&self) -> usize {
        self.relocations.len()
    }
}

impl<'data> platform::DynamicTagValues<'data> for DynamicTagValues<'data> {
    fn lib_name(&self, _input: &crate::input_data::InputRef<'data>) -> &'data [u8] {
        &[]
    }
}

#[derive(Debug)]
pub(crate) struct RawSymbolName<'data> {
    pub(crate) name: &'data [u8],
}

impl<'data> platform::RawSymbolName<'data> for RawSymbolName<'data> {
    fn parse(bytes: &'data [u8]) -> Self {
        Self { name: bytes }
    }

    fn name(&self) -> &'data [u8] {
        self.name
    }

    fn version_name(&self) -> Option<&'data [u8]> {
        None
    }

    fn is_default(&self) -> bool {
        // This port does not use symbol versioning, so every symbol is treated as
        // the default version.
        true
    }
}

impl std::fmt::Display for RawSymbolName<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&String::from_utf8_lossy(self.name), f)
    }
}

pub(crate) struct VerneedTable<'data> {
    // TODO
    _phantom: &'data [u8],
}

impl<'data> platform::VerneedTable<'data> for VerneedTable<'data> {
    fn version_name(&self, _local_symbol_index: object::SymbolIndex) -> Option<&'data [u8]> {
        todo!()
    }
}

impl platform::Platform for MachO {
    const WEAK_SYMBOLS_OVERRIDE_COMMON: bool = true;

    const NUM_SINGLE_PART_SECTIONS: u32 = SinglePartSectionId::Count as u32;
    const NUM_BUILT_IN_REGULAR_SECTIONS: usize = 1;

    // The macOS kernel caches code signature state by vnode. Reusing a previously executed output's
    // inode after changing its contents can therefore cause the new executable to SIGKILL, even
    // though its new signature verifies successfully.
    const DEFAULT_FILE_REPLACEMENT_MODE: crate::FileReplacementMode = if crate::host::os::IS_MACOS {
        crate::FileReplacementMode::UnlinkAndReplace
    } else {
        crate::FileReplacementMode::UpdateInPlaceWithFallback
    };

    const STRTAB_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::STRTAB);
    const SYMTAB_GLOBAL_SECTION_ID: Option<OutputSectionId> =
        Some(output_section_id::SYMTAB_GLOBAL);
    const GOT_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::GOT);

    const VERIFY_IGNORE_ALIGNMENT_SECTION_IDS: &'static [OutputSectionId] =
        &[output_section_id::CODE_SIGNATURE, output_section_id::STRTAB];

    const VERIFY_IGNORE_SECTION_IDS: &'static [OutputSectionId] = &[
        crate::output_section_id::FILE_HEADER,
        output_section_id::LINK_EDIT_SEGMENT,
        output_section_id::LOAD_COMMANDS,
        output_section_id::LOAD_COMMANDS_PADDING,
        output_section_id::CHAINED_FIXUP_TABLE,
        output_section_id::EXPORTS_TRIE,
        output_section_id::FUNCTION_STARTS,
        output_section_id::DATA_IN_CODE,
        output_section_id::CODE_SIGNATURE,
        output_section_id::UNWIND_INFO,
    ];

    type File<'data> = File<'data>;
    type FileFlags = u32;
    type SymtabEntry = SymtabEntry;
    type PlatformSpecificSymbol = core::convert::Infallible;
    type SectionHeader = SectionHeader;
    type SectionFlags = SectionFlags;
    type SectionAttributes = SectionAttributes;
    type SectionType = macho::SectionType;
    type SegmentType = ();
    type ProgramSegmentDef = ProgramSegmentDef;
    type BuiltInSectionDetails = BuiltInSectionDetails;
    type RelocationSections = ();
    type DynamicEntry = ();
    type DynamicSymbolDefinitionExt = ();
    type RelocationInfo = object::macho::RelocationInfo;
    type RelocationKindInfo = RelocationKindInfo;
    type NonAddressableIndexes = NonAddressableIndexes;
    type NonAddressableCounts = ();
    type EpilogueLayoutExt = EpilogueLayoutExt;
    type GroupLayoutExt = ();
    type CommonGroupStateExt = CommonGroupStateExt;
    type StubLibraryLayoutStateExt = DynamicLayoutStateExt;
    type StubLibraryLayoutExt = DynamicLayoutExt;
    type ArchIdentifier = ();
    type Args = MachOArgs;
    type ResolutionExt = ResolutionExt;
    type SymtabShndxEntry = ();
    type SymbolVersionIndex = ();
    type FinaliseSizesExt<'data> = FinaliseSizesExt;
    type LayoutMetadata = crate::trie::Trie;
    type AddressLayoutExt = AddressLayoutExt;
    type LayoutExt<'data> = LayoutExt;
    type GdbIndexScanResult<'data> = ();
    type SectionIterator<'a> = Iter<'a, SectionHeader>;
    type DynamicTagValues<'data> = DynamicTagValues<'data>;
    type RelocationList<'data> = RelocationList<'data>;
    type DynamicLayoutStateExt<'data> = DynamicLayoutStateExt;
    type DynamicLayoutExt<'data> = DynamicLayoutExt;
    type LayoutResourcesExt<'data> = ();
    type PreludeLayoutStateExt = PreludeLayoutExt;
    type PreludeLayoutExt = PreludeLayoutExt;
    type ObjectLayoutStateExt<'data> = ObjectLayoutStateExt;
    type RawSymbolName<'data> = RawSymbolName<'data>;
    type VersionNames<'data> = ();
    type VerneedTable<'data> = VerneedTable<'data>;
    type ResolvedObjectExt<'data> = ();
    type GcUnit = crate::layout::SectionGcUnit;

    /// Mach-O sections are associated with a SegmentName, while synthetic regions (FILE_HEADER,
    /// LOAD_COMMANDS, etc.) are not.
    type SectionIdentityExt = Option<SegmentName>;

    const EXPORT_LIST_RESTRICTS_DEFAULT_EXPORTS: bool = true;

    fn parse_export_list(
        data: crate::input_data::ScriptData<'_>,
    ) -> Result<crate::export_list::ExportList<'_>> {
        crate::export_list::ExportList::parse_macho(data)
    }

    fn validate_export_list(symbol_db: &crate::symbol_db::SymbolDb<Self>) -> Result {
        let Some(export_list) = &symbol_db.export_list else {
            return Ok(());
        };

        let missing = export_list
            .required_symbols()
            .filter(|name| {
                symbol_db
                    .get_unversioned(&UnversionedSymbolName::prehashed(name))
                    .is_none()
            })
            .map(|name| format!("`{}`", String::from_utf8_lossy(name)))
            .join(", ");

        if !missing.is_empty() {
            bail!("exported symbol(s) not defined: {missing}");
        }

        Ok(())
    }

    fn write_output_file<'data, A: platform::Arch<Platform = Self>, F: FileSystem>(
        output: &crate::file_writer::Output<F>,
        layout: &crate::layout::Layout<'data, Self>,
    ) -> Result<F::Output> {
        output.write(layout, macho_writer::write::<A>)
    }

    fn apply_post_resolution_adjustments(
        layout: &mut Layout<'_, Self>,
        exports_trie: Self::LayoutMetadata,
    ) -> Result {
        verbose_timing_phase!("Finalise Mach-O metadata layout");

        let shared_layout = &*layout;
        let (exports_trie, function_starts) = rayon::join(
            || prepare_exports_trie(shared_layout, exports_trie),
            || prepare_function_starts(shared_layout),
        );
        let exports_trie = exports_trie?;
        let function_starts = function_starts?;
        let data_in_code = prepare_data_in_code(layout)?;

        let signature_header_size =
            (CS_HEADERS_SIZE + code_signature_padded_identifier_size(layout.args())) as usize;
        layout_linkedit_tail(
            &mut layout.section_layouts,
            &mut layout.section_part_layouts,
            exports_trie.encoded_size(),
            function_starts.len(),
            size_of_val(data_in_code.as_slice()),
            signature_header_size,
        );

        let prelude_group = &mut layout.group_layouts[0];

        for part_id in [
            part_id::EXPORTS_TRIE,
            part_id::FUNCTION_STARTS,
            part_id::DATA_IN_CODE,
            part_id::CODE_SIGNATURE,
        ] {
            let part = layout.section_part_layouts.get(part_id);
            *prelude_group.file_sizes.get_mut(part_id) = part.file_size;
            *prelude_group.mem_sizes.get_mut(part_id) = part.mem_size;
        }

        layout.format_specific.exports_trie = exports_trie;
        layout.format_specific.function_starts = function_starts;
        layout.format_specific.data_in_code = data_in_code;
        layout.refresh_file_layouts(layout::SegmentFileLayout::FromSections)
    }

    fn section_attributes(
        header: &Self::SectionHeader,
        _alignment: Alignment,
    ) -> Self::SectionAttributes {
        SectionAttributes::new(
            header.flags.get(LE),
            Some(SegmentName::from_bytes(header.segment_name())),
        )
    }

    fn apply_force_keep_sections(
        _keep_sections: &mut crate::output_section_map::OutputSectionMap<bool>,
        _args: &Self::Args,
    ) {
    }

    fn is_zero_sized_section_content(
        _section_id: crate::output_section_id::OutputSectionId,
    ) -> bool {
        true
    }

    fn built_in_section_details() -> &'static [Self::BuiltInSectionDetails] {
        &SECTION_DEFINITIONS
    }

    fn finalise_group_layout(
        _memory_offsets: &crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) -> Self::GroupLayoutExt {
    }

    fn frame_data_base_address(
        _memory_offsets: &crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) -> u64 {
        todo!()
    }

    fn activate_dynamic<'data>(
        _state: &mut crate::layout::DynamicLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
    ) {
    }

    fn pre_finalise_sizes_prelude<'scope, 'data, A: crate::platform::Arch<Platform = Self>>(
        _prelude: &mut crate::layout::PreludeLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _resources: &crate::layout::GraphResources<'data, 'scope, Self>,
    ) {
    }

    fn finalise_sizes_dynamic<'data, A: crate::platform::Arch<Platform = Self>>(
        _object: &mut crate::layout::DynamicLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
    ) -> Result {
        Ok(())
    }

    fn finalise_object_sizes<'data>(
        _object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
    ) {
    }

    fn finalise_object_layout<'data>(
        _object: &crate::layout::ObjectLayoutState<'data, Self>,
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) {
    }

    fn finalise_layout_dynamic<'data>(
        state: &mut crate::layout::DynamicLayoutState<'data, Self>,
        memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        resources: &crate::layout::FinaliseLayoutResources<'_, 'data, Self>,
        resolutions_out: &mut crate::layout::ResolutionWriter<Self>,
    ) -> Result<Option<Self::DynamicLayoutExt<'data>>> {
        layout::default_create_resolutions(
            memory_offsets,
            resolutions_out,
            resources,
            state.symbol_id_range,
        )?;

        if !state.format_specific.loaded {
            return Ok(None);
        }

        Ok(Some(create_dynamic_layout_ext(state.file_id(), resources)?))
    }

    fn finalise_layout_stub<'data>(
        state: layout::StubLibraryLayoutState<'data, Self>,
        memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        resources: &crate::layout::FinaliseLayoutResources<'_, 'data, Self>,
        resolutions_out: &mut crate::layout::ResolutionWriter<Self>,
    ) -> Result<Option<Self::StubLibraryLayoutExt>> {
        layout::default_create_resolutions(
            memory_offsets,
            resolutions_out,
            resources,
            state.symbol_id_range,
        )?;

        if !state.format_specific.loaded {
            return Ok(None);
        }

        Ok(Some(create_dynamic_layout_ext(state.file_id(), resources)?))
    }

    fn take_dynsym_index(
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _section_layouts: &crate::output_section_map::OutputSectionMap<
            crate::layout::OutputRecordLayout,
        >,
    ) -> Result<u32> {
        todo!()
    }

    fn compute_object_addresses<'data>(
        _object: &crate::layout::ObjectLayoutState<'data, Self>,
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) {
        todo!()
    }

    fn layout_resources_ext<'data>(
        _groups: &[crate::grouping::Group<'data, Self>],
    ) -> Self::LayoutResourcesExt<'data> {
    }

    fn gc_unit_for_symbol<'data>(
        object: &Self::File<'data>,
        symbol: &Self::SymtabEntry,
        symbol_index: object::SymbolIndex,
    ) -> Result<Option<Self::GcUnit>> {
        Ok(object
            .symbol_section(symbol, symbol_index)?
            .map(SectionGcUnit::new))
    }

    fn activate_object_gc<'data, 'scope, A: platform::Arch<Platform = Self>>(
        object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        common: &mut crate::layout::CommonGroupState<'data, Self>,
        resources: &'scope crate::layout::GraphResources<'data, 'scope, Self>,
        queue: &mut crate::layout::LocalWorkQueue<Self>,
        scope: &rayon::Scope<'scope>,
    ) -> Result {
        object.activate_section_gc::<A>(common, resources, queue, scope)
    }

    fn load_gc_unit<'data, 'scope, A: platform::Arch<Platform = Self>>(
        object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        common: &mut crate::layout::CommonGroupState<'data, Self>,
        resources: &'scope crate::layout::GraphResources<'data, 'scope, Self>,
        queue: &mut crate::layout::LocalWorkQueue<Self>,
        unit: Self::GcUnit,
        scope: &rayon::Scope<'scope>,
    ) -> Result {
        object.handle_section_load_request::<A>(
            common,
            resources,
            queue,
            unit.section_index(),
            scope,
        )
    }

    fn load_object_section_relocations<'data, 'scope, A: platform::Arch<Platform = Self>>(
        state: &mut crate::layout::ObjectLayoutState<'data, Self>,
        common: &mut crate::layout::CommonGroupState<'data, Self>,
        queue: &mut crate::layout::LocalWorkQueue<Self>,
        resources: &'scope crate::layout::GraphResources<'data, '_, Self>,
        _section: crate::layout::Section,
        section_index: object::SectionIndex,
        scope: &rayon::Scope<'scope>,
    ) -> Result {
        // TODO
        let mut prev_rel = None;
        for rel in state.relocations(section_index)?.relocations {
            process_relocation::<A>(
                state,
                common,
                rel,
                prev_rel,
                section_index,
                false,
                resources,
                queue,
                scope,
            )?;
            prev_rel = Some(rel);
        }
        Ok(())
    }

    fn create_dynamic_symbol_definition<'data>(
        symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        symbol_id: crate::symbol_db::SymbolId,
    ) -> Result<crate::layout::DynamicSymbolDefinition<'data, Self>> {
        Ok(crate::layout::DynamicSymbolDefinition {
            symbol_id,
            name: symbol_db.symbol_name(symbol_id)?.bytes(),
            format_specific: (),
        })
    }

    fn update_segment_keep_list(
        _program_segments: &crate::program_segments::ProgramSegments<Self::ProgramSegmentDef>,
        _keep_segments: &mut [bool],
        _args: &Self::Args,
    ) {
    }

    fn program_segment_defs() -> &'static [Self::ProgramSegmentDef] {
        &[]
    }

    fn unconditional_segment_defs() -> &'static [Self::ProgramSegmentDef] {
        &[]
    }

    fn program_segment_should_include_section(
        segment_def: Self::ProgramSegmentDef,
        section_info: &crate::output_section_id::SectionOutputInfo<Self>,
        section_id: crate::output_section_id::OutputSectionId,
        _rosegment: bool,
    ) -> bool {
        match (section_id, section_info.kind) {
            (FILE_HEADER | LOAD_COMMANDS | LOAD_COMMANDS_PADDING, _) => {
                segment_def.name == SegmentName::TEXT
            }
            (
                STRTAB | CHAINED_FIXUP_TABLE | SYMTAB_GLOBAL | EXPORTS_TRIE | FUNCTION_STARTS
                | DATA_IN_CODE | CODE_SIGNATURE,
                _,
            ) => segment_def.name == SegmentName::LINKEDIT,
            (_, SectionKind::Primary(identity)) => {
                identity.format_specific() == Some(segment_def.name)
            }
            (_, SectionKind::Secondary(_)) => false,
        }
    }

    fn create_linker_defined_symbols(
        symbols: &mut crate::parsing::InternalSymbolsBuilder<Self>,
        _output_kind: crate::output_kind::OutputKind,
        _args: &Self::Args,
        _should_emit_linker_symbols: bool,
        _linker_scripts: &[crate::parsing::ProcessedLinkerScript<Self>],
    ) {
        // Mach-O object symbol names include the C ABI's leading underscore.
        symbols
            .section_start(crate::output_section_id::FILE_HEADER, "___dso_handle")
            .hide();
    }

    fn built_in_section_infos<'data>()
    -> Vec<crate::output_section_id::SectionOutputInfo<'data, Self>> {
        SECTION_DEFINITIONS
            .iter()
            .map(|d| {
                let segment = match d.kind {
                    SectionKind::Primary(identity) => identity.format_specific(),
                    SectionKind::Secondary(_) => None,
                };
                SectionOutputInfo {
                    section_attributes: SectionAttributes::new(d.section_flags, segment),
                    kind: d.kind,
                    min_alignment: d.min_alignment,
                    location_info: None,
                    secondary_order: None,
                    region_name: None,
                    fill: None,
                    phdrs: Vec::new(),
                }
            })
            .collect()
    }

    fn create_finalise_sizes_ext<'data, 'states, 'files, A: platform::Arch<Platform = Self>>(
        _args: &Self::Args,
        groups: &'files mut [layout::GroupState<'data, Self>],
        symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        _output_sections: &crate::output_section_id::OutputSections<'data, Self>,
    ) -> Result<Self::FinaliseSizesExt<'data>>
    where
        'data: 'files,
        'data: 'states,
    {
        let reexport_symbol_ids = reexported_symbols(symbol_db);
        mark_reexport_providers_loaded(groups, symbol_db, &reexport_symbol_ids)?;

        let mut imported_libraries = Vec::new();
        let mut imported_symbols = Vec::new();
        let mut init_functions = Vec::new();
        let mut pending_fixups = Vec::new();
        let mut unwind_info_entries = Vec::new();
        let mut local_got_entries = Vec::new();

        for group in groups.iter_mut() {
            pending_fixups.append(&mut group.common.format_specific.pending_fixups);
            local_got_entries.append(&mut group.common.format_specific.local_got_entries);
            for file in &mut group.files {
                match file {
                    layout::FileLayoutState::Object(state) => {
                        init_functions.extend(
                            state
                                .format_specific
                                .init_functions
                                .iter()
                                .map(|local_symbol_id| symbol_db.definition(*local_symbol_id)),
                        );
                        unwind_info_entries.append(&mut state.format_specific.unwind_info_entries);
                    }
                    layout::FileLayoutState::StubLibrary(state) => {
                        if state.format_specific.loaded {
                            imported_libraries.push(state.file_id());
                        }
                        imported_symbols
                            .extend_from_slice(state.format_specific.imported_symbols.as_slice());
                    }
                    layout::FileLayoutState::Dynamic(state) => {
                        if state.format_specific.loaded {
                            imported_libraries.push(state.file_id());
                        }
                        imported_symbols
                            .extend_from_slice(state.format_specific.imported_symbols.as_slice());
                    }
                    _ => {}
                }
            }
        }

        let imported_libraries = imported_libraries
            .into_iter()
            .unique_by(|&file_id| install_name(file_id, symbol_db))
            .collect_vec();

        let reexports = resolve_reexports(symbol_db, &reexport_symbol_ids, &imported_libraries)?;
        let imports_with_addend = collect_imports_with_addend(&pending_fixups, symbol_db)?;

        Ok(FinaliseSizesExt {
            reexports,
            imported_libraries,
            imported_symbols,
            init_functions,
            pending_fixups,
            imports_with_addend,
            unwind_info_entries,
            local_got_entries,
        })
    }

    fn compute_layout_metadata<'data>(
        dynamic_symbol_definitions: &[layout::DynamicSymbolDefinition<'data, Self>],
        finalise_sizes_ext: &Self::FinaliseSizesExt<'data>,
    ) -> Self::LayoutMetadata {
        // Keep definitions followed by reexports in the same input order used for terminals
        // and encoding. The trie stores indexes into these borrowed names.
        let names = ExportNames::new(dynamic_symbol_definitions, &finalise_sizes_ext.reexports);
        crate::trie::Trie::new(names.iter())
    }

    fn resolve_layout_ext<'data>(
        finalise_sizes_ext: &Self::FinaliseSizesExt<'data>,
        resolutions: &SymbolResolutions<Self>,
        group_layouts: &[layout::GroupLayout<'data, Self>],
    ) -> Result<Self::AddressLayoutExt> {
        verbose_timing_phase!("Create Mach-O layout metadata");

        let imported_symbols =
            collect_imported_symbol_addresses(&finalise_sizes_ext.imported_symbols, resolutions)?;

        let imported_symbols = {
            verbose_timing_phase!("Sort imported symbols");

            // Tiebreak by both `got_address` and `symbol_id` for imports that don't have a GOT
            // entry.
            imported_symbols
                .into_iter()
                .sorted_by_key(|symbol| (symbol.got_address, symbol.symbol_id))
                .collect::<Vec<_>>()
        };

        let init_function_addresses =
            collect_initializer_addresses(&finalise_sizes_ext.init_functions, resolutions)?;

        let mut fixups = Vec::with_capacity(finalise_sizes_ext.pending_fixups.len());

        append_got_fixups(
            &imported_symbols,
            &finalise_sizes_ext.local_got_entries,
            resolutions,
            &mut fixups,
        )?;

        resolve_pending_fixups(
            &finalise_sizes_ext.pending_fixups,
            &imported_symbols,
            &finalise_sizes_ext.imports_with_addend,
            group_layouts,
            &mut fixups,
        )?;

        {
            verbose_timing_phase!("Sort Mach-O fixups");

            fixups.par_sort_unstable_by_key(|fixup| fixup.address);
        }

        Ok(AddressLayoutExt {
            imported_symbols,
            init_function_addresses,
            fixups,
        })
    }

    fn create_layout_ext<'data>(
        finalise_sizes_ext: Self::FinaliseSizesExt<'data>,
        address_layout_ext: Self::AddressLayoutExt,
    ) -> Self::LayoutExt<'data> {
        LayoutExt {
            reexports: finalise_sizes_ext.reexports,
            exports_trie: Default::default(),
            function_starts: Default::default(),
            data_in_code: Default::default(),
            imported_symbols: address_layout_ext.imported_symbols,
            imports_with_addend: finalise_sizes_ext.imports_with_addend,
            init_function_addresses: address_layout_ext.init_function_addresses,
            fixups: address_layout_ext.fixups,
            unwind_info_entries: finalise_sizes_ext.unwind_info_entries,
        }
    }

    fn load_exception_frame_data<'data, 'scope, A: platform::Arch<Platform = Self>>(
        _object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _eh_frame_section_index: object::SectionIndex,
        _resources: &'scope crate::layout::GraphResources<'data, '_, Self>,
        _queue: &mut crate::layout::LocalWorkQueue<Self>,
        _scope: &rayon::Scope<'scope>,
    ) -> Result {
        todo!()
    }

    fn process_init_func_section<'data, 'scope, A: platform::Arch<Platform = Self>>(
        object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        common: &mut crate::layout::CommonGroupState<'data, Self>,
        section_index: object::SectionIndex,
        resources: &'scope crate::layout::GraphResources<'data, '_, Self>,
        queue: &mut crate::layout::LocalWorkQueue<Self>,
        scope: &rayon::Scope<'scope>,
    ) -> Result {
        let header = object.object.section(section_index)?;
        ensure!(
            header.flags.get(LE).typ() == macho::S_MOD_INIT_FUNC_POINTERS,
            "Mach-O __mod_init_func section has an unexpected section type"
        );

        for rel in object
            .relocations(section_index)?
            .relocations
            .iter()
            .sorted_unstable_by_key(|rel| rel.info(LE).r_address)
        {
            let info = rel.info(LE);
            ensure!(
                info.r_extern
                    && !info.r_pcrel
                    && info.r_length == 3
                    && info.r_type == macho::ARM64_RELOC_UNSIGNED,
                "unsupported Mach-O initializer relocation"
            );
            object.format_specific.init_functions.push(
                object
                    .symbol_id_range
                    .input_to_id(SymbolIndex(info.r_symbolnum as usize)),
            );
            process_relocation::<A>(
                object,
                common,
                rel,
                None,
                section_index,
                false,
                resources,
                queue,
                scope,
            )?;
        }

        Ok(())
    }

    fn process_compact_unwind_section<'data, 'scope, A: platform::Arch<Platform = Self>>(
        object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        common: &mut crate::layout::CommonGroupState<'data, Self>,
        section_index: object::SectionIndex,
        resources: &'scope crate::layout::GraphResources<'data, '_, Self>,
        queue: &mut crate::layout::LocalWorkQueue<Self>,
        scope: &rayon::Scope<'scope>,
    ) -> Result {
        const ENTRY_LEN: usize = size_of::<UnwindInfoEntry>();

        let header = object.object.section(section_index)?;
        let data = header
            .data(LE, object.object.data, u64::from(header.offset(LE)))
            .context("cannot read compact unwind section data")?;

        let chunks = data.as_chunks::<ENTRY_LEN>();
        ensure!(
            chunks.1.is_empty(),
            "compact unwind info has an invalid size"
        );

        let file_id = object.file_id;
        let mut entries = chunks
            .0
            .iter()
            .map(|chunk| UnwindInfoWithRelocs {
                entry: UnwindInfoEntry::read_from_bytes(chunk).unwrap(),
                start_relocation: None,
                personality_relocation: None,
                personality_symbol_id: None,
                lsda_relocation: None,
                file_id,
            })
            .collect_vec();

        for rel in object.relocations(section_index)?.relocations {
            let info = rel.info(LE);
            ensure!(
                !info.r_pcrel && info.r_length == 3 && info.r_type == macho::ARM64_RELOC_UNSIGNED,
                "unsupported Mach-O compact unwind relocation"
            );

            let address = info.r_address as usize;
            let relocation_field_offset = address % ENTRY_LEN;
            let classified_relocation = process_relocation::<A>(
                object,
                common,
                rel,
                None,
                section_index,
                relocation_field_offset == PERSONALITY_FIELD_OFFSET,
                resources,
                queue,
                scope,
            )?;

            let entry = entries
                .get_mut(address / ENTRY_LEN)
                .context("missing unwind info entry for a relocation")?;

            match relocation_field_offset {
                START_FIELD_OFFSET => {
                    entry.start_relocation = Some(info);
                    entry.entry.start -= object
                        .object
                        .section(object::SectionIndex((info.r_symbolnum - 1) as usize))?
                        .addr
                        .get(LE);
                }
                PERSONALITY_FIELD_OFFSET => {
                    ensure!(info.r_extern, "personality symbol missing in relocation");
                    entry.personality_relocation = Some(info);
                    let Some(resolution) = classified_relocation else {
                        bail!("missing personality symbol resolution");
                    };
                    entry.personality_symbol_id = Some(resolution.symbol_id);
                }
                LSDA_FIELD_OFFSET => {
                    entry.lsda_relocation = Some(info);
                    entry.entry.lsda -= object
                        .object
                        .section(object::SectionIndex((info.r_symbolnum - 1) as usize))?
                        .addr
                        .get(LE);
                }
                _ => bail!("unexpected relocation offset for a compact unwind section"),
            }
        }

        object.format_specific.unwind_info_entries.push(entries);

        Ok(())
    }

    fn non_empty_section_loaded<'data, 'scope, A: platform::Arch<Platform = Self>>(
        _object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _queue: &mut crate::layout::LocalWorkQueue<Self>,
        _unloaded: crate::resolution::UnloadedSection,
        _resources: &'scope crate::layout::GraphResources<'data, 'scope, Self>,
        _scope: &rayon::Scope<'scope>,
    ) -> Result {
        Ok(())
    }

    fn new_epilogue_layout<'data>(
        _args: &Self::Args,
        _output_kind: crate::output_kind::OutputKind,
        _dynamic_symbol_definitions: &mut [crate::layout::DynamicSymbolDefinition<'data, Self>],
        group_states: &[layout::GroupState<'data, Self>],
    ) -> Self::EpilogueLayoutExt {
        verbose_timing_phase!("Gather imported symbol IDs");

        let imported_symbols = group_states
            .iter()
            .flat_map(|group| {
                group.files.iter().flat_map(|file| match file {
                    layout::FileLayoutState::StubLibrary(file) => {
                        file.format_specific.imported_symbols.as_slice()
                    }
                    layout::FileLayoutState::Dynamic(file) => {
                        file.format_specific.imported_symbols.as_slice()
                    }
                    _ => &[],
                })
            })
            .copied()
            .collect();

        EpilogueLayoutExt {
            imported_symbols,
            ..Default::default()
        }
    }

    fn apply_non_addressable_indexes_epilogue(
        _counts: &mut Self::NonAddressableCounts,
        _state: &mut Self::EpilogueLayoutExt,
    ) {
    }

    fn apply_non_addressable_indexes<'data, 'groups>(
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        _counts: &Self::NonAddressableCounts,
        _mem_sizes_iter: impl Iterator<
            Item = &'groups mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        >,
    ) {
    }

    fn finalise_sizes_epilogue<'data>(
        state: &mut Self::EpilogueLayoutExt,
        mem_sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _dynamic_symbol_definitions: &[crate::layout::DynamicSymbolDefinition<'data, Self>],
        format_specific: &Self::FinaliseSizesExt<'data>,
        symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
    ) -> Result<()> {
        let mut fixup_table_size = CHAINED_FIXUP_TABLE_BASE_SIZE;

        // The whole table uses the same import format.
        let import_size = if format_specific.imports_with_addend.is_empty() {
            CHAINED_FIXUP_IMPORT_SIZE
        } else {
            CHAINED_FIXUP_IMPORT_ADDEND_SIZE
        };
        fixup_table_size += format_specific.imports_with_addend.len() as u64 * import_size;

        fixup_table_size += state
            .imported_symbols
            .iter()
            .map(|&s| import_size + symbol_db.symbol_name(s).unwrap().bytes().len() as u64 + 1)
            .sum::<u64>();

        mem_sizes.increment(
            part_id::CHAINED_FIXUP_TABLE,
            alignment::USIZE.align_up(fixup_table_size),
        );

        mem_sizes.increment(
            part_id::INIT_OFFSETS,
            format_specific.init_functions.len() as u64 * INIT_OFFSET_ENTRY_SIZE,
        );
        mem_sizes.increment(
            part_id::COMPACT_UNWIND,
            crate::compact_unwind::output_size(&format_specific.unwind_info_entries)?,
        );

        Ok(())
    }

    fn finalise_sizes_all<'data>(
        _mem_sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
    ) {
    }

    fn apply_late_size_adjustments_epilogue(
        _state: &mut Self::EpilogueLayoutExt,
        current_sizes: &OutputSectionPartMap<u64>,
        extra_sizes: &mut OutputSectionPartMap<u64>,
        output_sections: &crate::output_section_id::OutputSections<Self>,
        _dynamic_symbol_defs: &[crate::layout::DynamicSymbolDefinition<Self>],
        format_specific: &Self::FinaliseSizesExt<'_>,
        _args: &Self::Args,
    ) -> Result {
        // Addresses aren't available yet, so estimate the number of pages that can contain fixups
        // from all sections in the __DATA and __DATA_CONST segments.
        let data_like_sections = output_sections
            .ids_with_info()
            .filter_map(|(section_id, info)| {
                if let SectionKind::Primary(identity) = info.kind
                    && matches!(
                        identity.format_specific(),
                        Some(SegmentName::DATA | SegmentName::DATA_CONST)
                    )
                {
                    Some(section_id)
                } else {
                    None
                }
            })
            .collect_vec();

        // Verify all the fixups are actually present in some of the data-like sections.
        // TODO: iterate segments based on listed sections connected to the pending fixups
        ensure!(
            format_specific
                .pending_fixups
                .iter()
                .all(|fixup| data_like_sections.contains(&fixup.output_section_id)),
            "Fixup out of __DATA or __DATA_CONST segment"
        );

        let estimated_page_count = data_like_sections
            .iter()
            .map(|section_id| {
                let part_range = section_id.part_id_range::<MachO>();
                current_sizes
                    .in_range(part_range)
                    .map(|(part_id, _)| {
                        (current_sizes.get(part_id) + extra_sizes.get(part_id))
                            .div_ceil(MACHO_PAGE_ALIGNMENT_VALUE)
                    })
                    .sum::<u64>()
            })
            .sum::<u64>();

        extra_sizes.increment(
            part_id::CHAINED_FIXUP_TABLE,
            alignment::USIZE.align_up(CHAINED_FIXUP_PAGE_START_SIZE * estimated_page_count),
        );
        Ok(())
    }

    fn finalise_layout_epilogue<'data>(
        _epilogue_state: &mut Self::EpilogueLayoutExt,
        memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        format_specific: &Self::FinaliseSizesExt<'data>,
        _dynsym_start_index: u32,
        _dynamic_symbol_defs: &[crate::layout::DynamicSymbolDefinition<Self>],
    ) -> Result {
        memory_offsets.increment(
            part_id::INIT_OFFSETS,
            format_specific.init_functions.len() as u64 * INIT_OFFSET_ENTRY_SIZE,
        );
        Ok(())
    }

    fn is_symbol_non_interposable<'data>(
        _object: &Self::File<'data>,
        _args: &Self::Args,
        _sym: &Self::SymtabEntry,
        _output_kind: crate::output_kind::OutputKind,
        _export_list: Option<&crate::export_list::ExportList>,
        _lib_name: &[u8],
        _archive_semantics: bool,
        _is_undefined: bool,
    ) -> bool {
        // TODO
        true
    }

    fn allocate_header_sizes<'data>(
        prelude: &mut crate::layout::PreludeLayoutState<'data, Self>,
        sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        header_info: &crate::layout::HeaderInfo,
        program_segments: &ProgramSegments<Self::ProgramSegmentDef>,
        output_sections: &crate::output_section_id::OutputSections<Self>,
        resources: &layout::FinaliseSizesResources<'data, '_, Self>,
        args: &Self::Args,
    ) {
        sizes.increment(crate::part_id::FILE_HEADER, size_of::<FileHeader>() as u64);

        let mut allocate_load_cmd = |command_size| {
            sizes.increment(part_id::LOAD_COMMANDS, command_size as u64);
            prelude.format_specific.load_command_count += 1;
        };

        // Executables have a separately emitted __PAGEZERO.
        if resources.symbol_db.output_kind.is_executable() {
            allocate_load_cmd(size_of::<SegmentCommand>());
        }

        for &segment_id in &header_info.active_segment_ids {
            let segment = program_segments.segment_def(segment_id);
            allocate_load_cmd(
                size_of::<SegmentCommand>()
                    + size_of::<SectionEntry>()
                        * count_sections_for_segment(output_sections, *segment),
            );
        }

        if resources.symbol_db.output_kind.is_executable() {
            allocate_load_cmd(size_of::<EntryPointCommand>());
            allocate_load_cmd(
                (size_of::<DylinkerCommand>() + DYLINKER_PATH.len())
                    .next_multiple_of(MACHO_COMMAND_ALIGNMENT),
            );
        } else {
            allocate_load_cmd(load_dylib_command_size(args.dylib_install_name()));
        }

        prelude.format_specific.imported_library_file_ids =
            resources.format_specific.imported_libraries.clone();

        prelude.format_specific.load_dylib_command_sizes = prelude
            .format_specific
            .imported_library_file_ids
            .iter()
            .map(|&file_id| load_dylib_command_size(install_name(file_id, resources.symbol_db)))
            .collect();
        let load_dylib_command_sizes = prelude.format_specific.load_dylib_command_sizes.clone();
        for command_size in load_dylib_command_sizes {
            allocate_load_cmd(command_size);
        }
        for rpath in &args.rpaths {
            allocate_load_cmd(rpath_command_size(rpath.as_bytes()));
        }

        allocate_load_cmd(size_of::<DyldChainedFixupsCommand>());
        if resources.symbol_db.output_kind.needs_dynsym() {
            allocate_load_cmd(size_of::<object::macho::LinkeditDataCommand<Endianness>>());
        }
        allocate_load_cmd(size_of::<SymtabCommand>());
        if args.function_starts {
            allocate_load_cmd(size_of::<object::macho::LinkeditDataCommand<Endianness>>());
        }
        // Like ld64 and LLD, emit LC_DATA_IN_CODE even when the table is empty.
        if args.data_in_code_info {
            allocate_load_cmd(size_of::<object::macho::LinkeditDataCommand<Endianness>>());
        }
        allocate_load_cmd(size_of::<CodeSignatureCommand>());
        allocate_load_cmd(size_of::<UuidCommand>());
        if args.platform_version.is_some() {
            allocate_load_cmd(size_of::<BuildVersionCommand>() + size_of::<BuildToolVersion>());
        }

        if args.headerpad_max_install_names {
            let extra_string_space = (prelude.format_specific.imported_library_file_ids.len()
                + args.rpaths.len()
                + usize::from(resources.symbol_db.output_kind.is_shared_object()))
                * MAXPATHLEN;

            sizes.increment(part_id::LOAD_COMMANDS_PADDING, extra_string_space as u64);
        }
    }

    fn new_stub_library_layout_state_ext<'data>(
        stub: &resolution::ResolvedStubLibrary<'data>,
        args: &Self::Args,
    ) -> Self::StubLibraryLayoutStateExt {
        let mut state = DynamicLayoutStateExt::new(args);
        // Libraries that are only loaded because they're reexported get a load command only if
        // they're used.
        state.loaded &= !stub.input.file.modifiers.as_needed;
        state
    }

    fn new_dynamic_layout_state_ext<'data>(
        _file: &resolution::ResolvedDynamic<'data, Self>,
        args: &Self::Args,
    ) -> Self::DynamicLayoutStateExt<'data> {
        DynamicLayoutStateExt::new(args)
    }

    fn load_stub_library_symbol<'data>(
        state: &mut StubLibraryLayoutState<Self>,
        symbol_id: SymbolId,
    ) -> Result {
        state.format_specific.loaded = true;
        state.format_specific.imported_symbols.push(symbol_id);

        Ok(())
    }

    fn finalise_sizes_for_symbol<'data>(
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        _symbol_id: crate::symbol_db::SymbolId,
        _flags: crate::value_flags::ValueFlags,
    ) -> Result {
        Ok(())
    }

    fn allocate_resolution<A: crate::platform::Arch<Platform = Self>>(
        flags: crate::value_flags::ValueFlags,
        mem_sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _output_kind: crate::output_kind::OutputKind,
        _args: &Self::Args,
        _is_linker_script_symbol: bool,
    ) {
        if flags.is_dynamic() && flags.needs_plt() {
            mem_sizes.increment(part_id::PLT_GOT, PLT_ENTRY_SIZE);
        }
        if flags.needs_got() {
            mem_sizes.increment(part_id::GOT, GOT_ENTRY_SIZE);
        }
    }

    fn allocate_object_symtab_space<'data>(
        state: &crate::layout::ObjectLayoutState<'data, Self>,
        common: &mut crate::layout::CommonGroupState<'data, Self>,
        symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        per_symbol_flags: &crate::value_flags::AtomicPerSymbolFlags,
    ) -> Result {
        let mut num_globals = 0;
        let mut strings_size = 0;

        for ((sym_index, sym), flags) in state
            .object
            .enumerate_symbols()
            .zip(per_symbol_flags.range(state.symbol_id_range))
        {
            let symbol_id = state.symbol_id_range.input_to_id(sym_index);
            let symbol_state = flags.get();

            if let Some(info) = SymbolCopyInfo::new(
                state.object,
                sym_index,
                sym,
                symbol_id,
                symbol_db,
                symbol_state,
                &state.sections,
            ) {
                // Every symbol copied to the regular symbol table needs a resolution so that we
                // can emit its actual output address, even when it isn't exported or referenced.
                if !symbol_state.has_resolution() {
                    flags.fetch_or(ValueFlags::DIRECT);
                }
                num_globals += 1;
                strings_size += info.name.len() + 1;
            }
        }

        let entry_size = size_of::<SymtabEntry>() as u64;
        common.allocate(part_id::SYMTAB_GLOBAL, num_globals * entry_size);
        common.allocate(part_id::STRTAB, strings_size as u64);

        Ok(())
    }

    fn allocate_internal_symbol(
        _symbol_id: crate::symbol_db::SymbolId,
        _def_info: &crate::parsing::InternalSymDefInfo<Self>,
        _sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _symbol_db: &crate::symbol_db::SymbolDb<Self>,
    ) -> Result {
        todo!()
    }

    fn allocate_prelude(
        common: &mut crate::layout::CommonGroupState<Self>,
        symbol_db: &crate::symbol_db::SymbolDb<Self>,
    ) {
        // Allocate one extra character as n_strx == 0 is treated as unnamed.
        common.allocate(part_id::STRTAB, 1);
        common.allocate(
            part_id::CODE_SIGNATURE,
            CS_HEADERS_SIZE + code_signature_padded_identifier_size(symbol_db.args),
        );
    }

    fn finalise_prelude_layout<'data>(
        prelude: &crate::layout::PreludeLayoutState<Self>,
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _resources: &crate::layout::FinaliseLayoutResources<'_, 'data, Self>,
    ) -> Result<Self::PreludeLayoutExt> {
        Ok(prelude.format_specific.clone())
    }

    fn create_resolution(
        flags: crate::value_flags::ValueFlags,
        raw_value: u64,
        dynamic_symbol_index: Option<std::num::NonZeroU32>,
        memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _args: &<Self as crate::platform::Platform>::Args,
        _output_kind: crate::OutputKind,
        _is_linker_script_symbol: bool,
    ) -> crate::layout::Resolution<Self> {
        let mut resolution: Resolution<MachO> = Resolution {
            raw_value,
            dynamic_symbol_index,
            format_specific: ResolutionExt {
                got_address: None,
                plt_address: None,
            },
            flags,
        };

        if flags.needs_plt() {
            let plt_address = allocate_plt(memory_offsets);
            resolution.raw_value = plt_address.get();
            resolution.format_specific.plt_address = Some(plt_address);
            resolution.format_specific.got_address = Some(allocate_got(memory_offsets));
        } else if flags.needs_got() {
            let got_address = allocate_got(memory_offsets);
            if !flags.has_link_time_address() {
                resolution.raw_value = got_address.get();
            }
            resolution.format_specific.got_address = Some(got_address);
        }

        resolution
    }

    fn raw_symbol_name<'data>(
        name_bytes: &'data [u8],
        _verneed_table: &Self::VerneedTable<'data>,
        _symbol_index: object::SymbolIndex,
    ) -> Self::RawSymbolName<'data> {
        RawSymbolName { name: name_bytes }
    }

    fn default_layout_rules(_args: &Self::Args) -> Vec<crate::layout_rules::SectionRule<'static>> {
        DEFAULT_SECTION_RULES.to_vec()
    }

    fn build_output_order_and_program_segments<'data>(
        custom: &crate::output_section_id::CustomSectionIds,
        output_kind: OutputKind,
        output_sections: &crate::output_section_id::OutputSections<'data, Self>,
        secondary: &crate::output_section_map::OutputSectionMap<
            Vec<crate::output_section_id::OutputSectionId>,
        >,
        _location_counters: &[crate::layout_rules::LocationCounter<'data>],
    ) -> (
        crate::output_section_id::OutputOrder<'data>,
        crate::program_segments::ProgramSegments<Self::ProgramSegmentDef>,
    ) {
        // TODO: Order sections within each segment according to Mach-O conventions.
        let arbitrary_segments: Vec<SegmentName> = output_sections
            .ids_with_info()
            .filter_map(|(_, info)| match info.kind {
                SectionKind::Primary(identity) => identity.format_specific(),
                SectionKind::Secondary(_) => None,
            })
            .filter(|name| {
                !matches!(
                    *name,
                    SegmentName::PAGEZERO
                        | SegmentName::TEXT
                        | SegmentName::DATA_CONST
                        | SegmentName::DATA
                        | SegmentName::LINKEDIT
                )
            })
            .unique()
            .collect();

        let segment_defs = [
            SegmentName::TEXT,
            SegmentName::DATA_CONST,
            SegmentName::DATA,
        ]
        .into_iter()
        .chain(arbitrary_segments.iter().copied())
        .chain([SegmentName::LINKEDIT])
        .map(ProgramSegmentDef::new)
        .collect();

        let mut builder = OutputOrderBuilder::<Self>::new(
            segment_defs,
            output_kind,
            output_sections,
            secondary,
            false,
            &[],
        );

        // File header and all load commands.
        builder.add_section(crate::output_section_id::FILE_HEADER);
        builder.add_section(output_section_id::LOAD_COMMANDS);
        builder.add_section(output_section_id::LOAD_COMMANDS_PADDING);

        // Content of the sections (e.g. __text, __data).
        add_sections_in_segment(
            &mut builder,
            output_sections,
            &custom.exec,
            SegmentName::TEXT,
        );
        builder.add_section(output_section_id::INIT_OFFSETS);
        builder.add_section(output_section_id::UNWIND_INFO);

        builder.add_section(output_section_id::PLT_GOT);
        add_sections_in_segment(&mut builder, output_sections, &custom.ro, SegmentName::TEXT);
        builder.add_section(output_section_id::GOT);

        for segment in [SegmentName::DATA_CONST, SegmentName::DATA] {
            add_sections_in_segment(&mut builder, output_sections, &custom.exec, segment);
            add_sections_in_segment(&mut builder, output_sections, &custom.ro, segment);
            add_sections_in_segment(&mut builder, output_sections, &custom.data, segment);
            if segment == SegmentName::DATA {
                add_sections_in_segment(&mut builder, output_sections, &custom.tdata, segment);
                add_sections_in_segment(&mut builder, output_sections, &custom.tbss, segment);
                builder.add_section(output_section_id::COMMON);
            }
            add_sections_in_segment(&mut builder, output_sections, &custom.bss, segment);
        }

        // Arbitrary segment sections are added in first-seen order.
        for segment in arbitrary_segments {
            for (section_id, info) in output_sections.ids_with_info() {
                if matches!(info.kind, SectionKind::Primary(identity) if identity.format_specific() == Some(segment))
                {
                    builder.add_section(section_id);
                }
            }
        }

        // The rest (e.g. symbol table, string table).
        builder.add_section(output_section_id::CHAINED_FIXUP_TABLE);
        for &section_id in LINKEDIT_TAIL {
            builder.add_section(section_id);
        }

        builder.build()
    }

    fn align_load_segment_start(
        _segment_def: ProgramSegmentDef,
        segment_alignment: Alignment,
        file_offset: &mut usize,
        mem_offset: &mut u64,
    ) {
        *file_offset = segment_alignment.align_up(*file_offset as u64) as usize;
        *mem_offset = segment_alignment.align_up(*mem_offset);
    }

    fn default_symtab_entry() -> Self::SymtabEntry {
        Self::SymtabEntry {
            n_strx: Default::default(),
            n_type: Default::default(),
            n_sect: Default::default(),
            n_desc: Default::default(),
            n_value: Default::default(),
        }
    }

    fn is_allowed_in_archive(kind: crate::file_kind::FileKind) -> bool {
        kind == crate::file_kind::FileKind::MachOObject
    }

    fn section_identity<'data>(
        _file: &Self::File<'data>,
        name: SectionName<'data>,
        section: &Self::SectionHeader,
    ) -> SectionIdentity<'data, Self> {
        SectionIdentity::new(name, Some(SegmentName::from_bytes(section.segment_name())))
    }

    fn fmt_section_identity(
        section_name: SectionName<'_>,
        segment_name: &Self::SectionIdentityExt,
        f: &mut std::fmt::Formatter<'_>,
    ) -> std::fmt::Result {
        match segment_name {
            Some(segment_name) => write!(f, "{segment_name},{section_name}"),
            None => write!(f, "{section_name}"),
        }
    }

    fn finalise_output_section_alignments(
        sizes: &OutputSectionPartMap<u64>,
        output_sections: &mut crate::output_section_id::OutputSections<'_, Self>,
    ) {
        let tlv_sections = output_sections
            .ids_with_info()
            .filter_map(|(section_id, info)| info.section_attributes.is_tls().then_some(section_id))
            .collect_vec();

        let tlv_descriptors = output_sections
            .ids_with_info()
            .filter_map(|(section_id, info)| {
                (info.section_attributes.ty() == S_THREAD_LOCAL_VARIABLES).then_some(section_id)
            })
            .collect_vec();

        let max_align = tlv_sections
            .iter()
            .map(|&section_id| {
                sizes.max_alignment(section_id.part_id_range::<MachO>(), output_sections)
            })
            .max();

        if let Some(max_align) = max_align {
            for section_id in tlv_sections {
                output_sections.bump_min_alignment(section_id, max_align);
            }
        }

        for section_id in tlv_descriptors {
            output_sections.bump_min_alignment(section_id, alignment::USIZE);
        }
    }
}

pub(crate) fn install_name<'data>(
    file_id: FileId,
    symbol_db: &crate::symbol_db::SymbolDb<'data, MachO>,
) -> &'data [u8] {
    dylib_metadata(file_id, symbol_db).install_name
}

pub(crate) fn dylib_metadata<'data>(
    file_id: FileId,
    symbol_db: &crate::symbol_db::SymbolDb<'data, MachO>,
) -> Dylib<'data> {
    match symbol_db.file(file_id) {
        SequencedInput::StubLibrary(stub) => {
            return Dylib {
                install_name: stub.defined_symbols.install_name.as_bytes(),
                current_version: stub.defined_symbols.current_version,
                compatibility_version: stub.defined_symbols.compatibility_version,
            };
        }
        SequencedInput::Object(obj) => match &obj.parsed.object.kind {
            ObjectKind::Dylib(dylib) => return *dylib,
            ObjectKind::Regular(_) => {}
        },
        _ => {}
    }

    panic!("Internal error: Expected StubLibrary or Dylib");
}

fn create_dynamic_layout_ext<'data>(
    target_file_id: FileId,
    resources: &layout::FinaliseLayoutResources<'_, 'data, MachO>,
) -> Result<DynamicLayoutExt> {
    let target_install_name = install_name(target_file_id, resources.symbol_db);
    let index = resources
        .format_specific
        .imported_libraries
        .iter()
        .position(|&file_id| install_name(file_id, resources.symbol_db) == target_install_name)
        .context("Internal error: Loaded library missing from imported libraries")?;

    Ok(DynamicLayoutExt {
        ordinal: NonZeroU8::new(u8::try_from(index + 1).context("Too many loaded stub libraries")?)
            .unwrap(),
    })
}

const NUM_BUILT_IN_SECTIONS: usize = crate::output_section_id::num_built_in_sections::<MachO>();

const SECTION_DEFINITIONS: [BuiltInSectionDetails; NUM_BUILT_IN_SECTIONS] = {
    let mut defs = [DEFAULT_DEFS; NUM_BUILT_IN_SECTIONS];

    defs[crate::output_section_id::FILE_HEADER.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"FILE_HEADER"), None)),
        ..DEFAULT_DEFS
    };
    defs[output_section_id::LOAD_COMMANDS.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"LOAD_COMMANDS"), None)),
        ..DEFAULT_DEFS
    };
    defs[output_section_id::LOAD_COMMANDS_PADDING.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(
            SectionName(b"LOAD_COMMANDS_PADDING"),
            None,
        )),
        ..DEFAULT_DEFS
    };
    defs[output_section_id::LINK_EDIT_SEGMENT.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(
            SectionName(SEG_LINKEDIT.as_bytes()),
            None,
        )),
        ..DEFAULT_DEFS
    };
    defs[output_section_id::STRTAB.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"STRTAB"), None)),
        ..DEFAULT_DEFS
    };
    defs[output_section_id::CHAINED_FIXUP_TABLE.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(
            SectionName(b"DYLD_CHAINED_FIXUPS_TABLE"),
            None,
        )),
        min_alignment: alignment::USIZE,
        ..DEFAULT_DEFS
    };
    defs[output_section_id::EXPORTS_TRIE.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"EXPORTS_TRIE"), None)),
        ..DEFAULT_DEFS
    };
    defs[output_section_id::SYMTAB_GLOBAL.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"SYMTAB"), None)),
        min_alignment: alignment::USIZE,
        ..DEFAULT_DEFS
    };
    defs[output_section_id::FUNCTION_STARTS.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"FUNCTION_STARTS"), None)),
        min_alignment: alignment::USIZE,
        ..DEFAULT_DEFS
    };
    defs[output_section_id::DATA_IN_CODE.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"DATA_IN_CODE"), None)),
        min_alignment: alignment::USIZE,
        ..DEFAULT_DEFS
    };
    defs[output_section_id::CODE_SIGNATURE.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"CODE_SIGNATURE"), None)),
        min_alignment: Alignment {
            exponent: CS_SECTION_ALIGNMENT_EXP,
        },
        ..DEFAULT_DEFS
    };
    defs[output_section_id::COMMON.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(
            SectionName(b"__common"),
            Some(SegmentName::DATA),
        )),
        section_flags: S_ZEROFILL.to_flags(),
        ..DEFAULT_DEFS
    };
    defs[output_section_id::GOT.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(
            SectionName(b"__got"),
            Some(SegmentName::DATA_CONST),
        )),
        section_flags: macho::S_NON_LAZY_SYMBOL_POINTERS.to_flags(),
        ..DEFAULT_DEFS
    };
    defs[output_section_id::PLT_GOT.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(
            SectionName(b"__stubs"),
            Some(SegmentName::TEXT),
        )),
        section_flags: macho::S_SYMBOL_STUBS
            .to_flags()
            .with(macho::S_ATTR_PURE_INSTRUCTIONS)
            .with(macho::S_ATTR_SOME_INSTRUCTIONS),
        min_alignment: Alignment { exponent: 2 },
        ..DEFAULT_DEFS
    };
    defs[output_section_id::INIT_OFFSETS.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(
            SectionName(b"__init_offsets"),
            Some(SegmentName::TEXT),
        )),
        section_flags: macho::S_INIT_FUNC_OFFSETS.to_flags(),
        min_alignment: Alignment { exponent: 2 },
    };
    defs[output_section_id::UNWIND_INFO.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(
            SectionName(UNWIND_INFO_SECTION_NAME.as_bytes()),
            Some(SegmentName::TEXT),
        )),
        min_alignment: Alignment { exponent: 2 },
        ..DEFAULT_DEFS
    };

    defs
};

#[derive(Debug, Default)]
pub(crate) struct CommonGroupStateExt {
    pending_fixups: Vec<PendingFixup>,
    local_got_entries: Vec<SymbolId>,
}

#[derive(Debug, Default)]
pub(crate) struct EpilogueLayoutExt {
    imported_symbols: Vec<SymbolId>,
}

#[derive(Debug)]
pub(crate) struct DynamicLayoutStateExt {
    imported_symbols: Vec<SymbolId>,
    loaded: bool,
}

#[derive(Debug)]
pub(crate) struct DynamicLayoutExt {
    pub(crate) ordinal: NonZeroU8,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ResolutionExt {
    pub(crate) got_address: Option<NonZeroU64>,
    pub(crate) plt_address: Option<NonZeroU64>,
}

fn allocate_got(memory_offsets: &mut OutputSectionPartMap<u64>) -> NonZeroU64 {
    let got_address = NonZeroU64::new(memory_offsets.get(part_id::GOT)).unwrap();
    memory_offsets.increment(part_id::GOT, GOT_ENTRY_SIZE);
    got_address
}

fn allocate_plt(memory_offsets: &mut OutputSectionPartMap<u64>) -> NonZeroU64 {
    let plt_address = NonZeroU64::new(memory_offsets.get(part_id::PLT_GOT)).unwrap();
    memory_offsets.increment(part_id::PLT_GOT, PLT_ENTRY_SIZE);
    plt_address
}

impl Resolution<MachO> {
    pub(crate) fn got_address(&self) -> Result<u64> {
        Ok(self
            .format_specific
            .got_address
            .context("Missing GOT address")?
            .get())
    }
}

const DEFAULT_SECTION_RULES: &[SectionRule<'static>] = &[
    SectionRule::exact(b"__mod_init_func", SectionRuleOutcome::InitFunc),
    SectionRule::exact(
        COMPACT_UNWIND_SECTION_NAME.as_bytes(),
        SectionRuleOutcome::CompactUnwind,
    ),
];

fn section_header_name_for_segment<'data>(
    output_sections: &crate::output_section_id::OutputSections<'data, MachO>,
    section_id: OutputSectionId,
    segment_def: ProgramSegmentDef,
) -> Option<SectionName<'data>> {
    if !output_sections.will_emit_section(section_id) {
        return None;
    }

    output_sections
        .identity(section_id)
        .filter(|identity| identity.format_specific().is_some())
        .filter(|_| output_sections.should_include_in_segment(section_id, segment_def))
        .map(|identity| identity.section_name())
}

fn count_sections_for_segment(
    output_sections: &crate::output_section_id::OutputSections<MachO>,
    segment_def: ProgramSegmentDef,
) -> usize {
    output_sections
        .ids_with_info()
        .filter(|(section_id, _)| {
            section_header_name_for_segment(output_sections, *section_id, segment_def).is_some()
        })
        .count()
}

pub(crate) fn get_segment_sections<'data>(
    layout: &Layout<'data, MachO>,
    segment_id: ProgramSegmentId,
) -> Vec<(OutputRecordLayout, SectionName<'data>, SectionFlags)> {
    let mut in_matching_segment = false;
    let mut segment_sections = Vec::new();
    let segment_def = *layout.program_segments.segment_def(segment_id);

    for event in &layout.output_order {
        match event {
            OrderEvent::SegmentStart(seg_id) if seg_id == segment_id => {
                in_matching_segment = true;
            }
            OrderEvent::SegmentEnd(seg_id) if seg_id == segment_id && in_matching_segment => {
                break;
            }
            OrderEvent::Section(section_id) if in_matching_segment => {
                let Some(section_name) = section_header_name_for_segment(
                    &layout.output_sections,
                    section_id,
                    segment_def,
                ) else {
                    continue;
                };

                segment_sections.push((
                    *layout.merged_section_layouts.get(section_id),
                    section_name,
                    layout.output_sections.section_flags(section_id),
                ));
            }
            _ => {}
        }
    }

    segment_sections
}

fn add_sections_in_segment<'data>(
    builder: &mut OutputOrderBuilder<'_, 'data, MachO>,
    output_sections: &crate::output_section_id::OutputSections<'data, MachO>,
    sections: &[OutputSectionId],
    segment: SegmentName,
) {
    for &section_id in sections {
        if output_sections
            .identity(section_id)
            .is_some_and(|identity| identity.format_specific() == Some(segment))
        {
            builder.add_section(section_id);
        }
    }
}

#[derive(Debug)]
struct ClassifiedSymbolRelocation {
    symbol_id: SymbolId,
    flags: ValueFlags,
    flags_to_add: ValueFlags,
    rel_offset: u64,
    rel_kind: RelocationKind,
    rel_size: RelocationSize,
}

#[inline(always)]
fn process_relocation<'data, 'scope, A: platform::Arch<Platform = MachO>>(
    object: &layout::ObjectLayoutState<'data, MachO>,
    common: &mut CommonGroupState<'data, MachO>,
    rel: &Relocation,
    prev_rel: Option<&Relocation>,
    section_index: object::SectionIndex,
    is_unwind_personality: bool,
    resources: &'scope layout::GraphResources<'data, '_, MachO>,
    queue: &mut layout::LocalWorkQueue<MachO>,
    scope: &rayon::Scope<'scope>,
) -> Result<Option<ClassifiedSymbolRelocation>> {
    let rel_info = rel.info(LE);
    // r_extern == true if the reference points to a symbol
    if rel_info.r_extern {
        let local_sym_index = SymbolIndex(rel_info.r_symbolnum as usize);
        let classified = classify_symbol_relocation::<A>(
            object,
            &rel_info,
            local_sym_index,
            section_index,
            is_unwind_personality,
            resources,
        )?;

        let atomic_flags = &resources.per_symbol_flags.get_atomic(classified.symbol_id);
        let prev_flags = atomic_flags.fetch_or(classified.flags_to_add);

        materialize_relocation_requirements(
            object,
            common,
            &classified,
            prev_rel,
            prev_flags,
            section_index,
            resources,
        )?;

        layout::check_for_undefined::<A>(
            object,
            object.object.section(section_index)?,
            rel_info.r_address.into(),
            local_sym_index,
            classified.flags,
            classified.symbol_id,
            resources,
        )?;

        if !prev_flags.has_resolution() {
            queue.send_symbol_request::<A>(classified.symbol_id, resources, scope);
        }

        Ok(Some(classified))
    } else {
        Ok(None)
    }
}

#[inline(always)]
fn classify_symbol_relocation<'data, A: platform::Arch<Platform = MachO>>(
    object: &layout::ObjectLayoutState<'data, MachO>,
    rel_info: &RelocationInfo,
    local_sym_index: SymbolIndex,
    section_index: object::SectionIndex,
    is_unwind_personality: bool,
    resources: &layout::GraphResources<'data, '_, MachO>,
) -> Result<ClassifiedSymbolRelocation> {
    let symbol_db = resources.symbol_db;
    let local_symbol_id = object.symbol_id_range.input_to_id(local_sym_index);
    let symbol_id = symbol_db.definition(local_symbol_id);
    let mut flags = resources.local_flags_for_symbol(symbol_id);
    flags.merge(resources.local_flags_for_symbol(local_symbol_id));

    let relocation = if let Some(relaxation) = A::new_relaxation(
        *rel_info,
        &[],
        u64::from(rel_info.r_address),
        flags,
        symbol_db.output_kind,
        SectionFlags::default(),
        None,
        1,
        0,
        0,
        None,
    ) {
        relaxation.rel_info()
    } else {
        A::relocation_from_raw(*rel_info)?
    };

    let mut flags_to_add = if is_unwind_personality {
        // The input pointer is consumed, not copied to the output. __unwind_info
        // refers indirectly to the personality through a GOT slot instead.
        ValueFlags::GOT
    } else {
        layout::resolution_flags(relocation.kind)
    };

    if is_dynamic_library(&symbol_db.file(symbol_db.file_id_for_symbol(symbol_id))) {
        ensure!(
            !matches!(object.sections[section_index.0], SectionSlot::InitFunc(_)),
            "Mach-O initializer is defined externally"
        );
        match rel_info.r_type {
            object::macho::ARM64_RELOC_BRANCH26 => {
                // TODO: classify symbols more reliably, likely by checking whether their
                // section is __text.
                flags_to_add |= ValueFlags::GOT | ValueFlags::DYNAMIC_FUNCTION | ValueFlags::PLT;
            }
            object::macho::ARM64_RELOC_TLVP_LOAD_PAGE21
            | object::macho::ARM64_RELOC_TLVP_LOAD_PAGEOFF12 => flags_to_add |= ValueFlags::GOT,
            _ => (),
        }
    }

    Ok(ClassifiedSymbolRelocation {
        symbol_id,
        flags,
        flags_to_add,
        rel_offset: u64::from(rel_info.r_address),
        rel_kind: relocation.kind,
        rel_size: relocation.size,
    })
}

#[inline(always)]
fn materialize_relocation_requirements<'data>(
    object: &layout::ObjectLayoutState<'data, MachO>,
    common: &mut CommonGroupState<'data, MachO>,
    classified: &ClassifiedSymbolRelocation,
    prev_rel: Option<&Relocation>,
    prev_flags: ValueFlags,
    section_index: object::SectionIndex,
    resources: &layout::GraphResources<'data, '_, MachO>,
) -> Result {
    let symbol_db = resources.symbol_db;
    let symbol_id = classified.symbol_id;
    let flags = classified.flags;
    let flags_to_add = classified.flags_to_add;

    if flags_to_add.needs_got() && !prev_flags.needs_got() && flags.has_link_time_address() {
        common.format_specific.local_got_entries.push(symbol_id);
    }

    let is_absolute_pointer = classified.rel_kind == RelocationKind::Absolute
        && classified.rel_size == RelocationSize::ByteSize(8);
    let is_consumed = matches!(
        object.sections[section_index.0],
        SectionSlot::InitFunc(_) | SectionSlot::CompactUnwind(_)
    );
    let is_subtractor_pair =
        prev_rel.is_some_and(|rel| rel.info(LE).r_type == ARM64_RELOC_SUBTRACTOR);

    if is_absolute_pointer && !is_consumed && !is_subtractor_pair {
        let from_tlv_descriptor =
            object.object.section(section_index)?.flags.get(LE).typ() == S_THREAD_LOCAL_VARIABLES;
        let is_rebase = flags.has_link_time_address() && !from_tlv_descriptor;
        let from_dynamic_lib =
            is_dynamic_library(&symbol_db.file(symbol_db.file_id_for_symbol(symbol_id)));

        let kind = if is_rebase {
            Some(PendingFixupKind::Rebase)
        } else if from_dynamic_lib {
            let section = object.object.section(section_index)?;
            let addend = object
                .object
                .raw_section_data(section)?
                .get(classified.rel_offset as usize..)
                .and_then(|data| data.first_chunk())
                .context("Bind fixup extends beyond section data")?;
            Some(PendingFixupKind::Bind {
                symbol_id,
                addend: i64::from_le_bytes(*addend),
            })
        } else {
            None
        };
        if let Some(kind) = kind {
            common.format_specific.pending_fixups.push(PendingFixup {
                file_id: object.file_id,
                section_index,
                output_section_id: object
                    .section_part_id(section_index, &resources.symbol_db.section_part_ids)
                    .output_section_id::<MachO>(),
                offset_in_section: classified.rel_offset,
                kind,
            });
        }
    }

    Ok(())
}

fn is_dynamic_library(file: &SequencedInput<MachO>) -> bool {
    match file {
        SequencedInput::StubLibrary(_) => true,
        SequencedInput::Object(obj) => obj.is_dynamic(),
        _ => false,
    }
}

impl<'data> File<'data> {
    fn sections(&self) -> &'data [SectionHeader] {
        self.kind.sections()
    }

    /// Entries of the input's LC_DATA_IN_CODE table. Their offsets are section addresses.
    fn data_in_code(&self) -> &'data [DataInCodeEntry] {
        match &self.kind {
            ObjectKind::Regular(regular_object) => regular_object.data_in_code,
            ObjectKind::Dylib(_) => &[],
        }
    }
}

impl<'data> ObjectKind<'data> {
    fn sections(&self) -> &'data [SectionHeader] {
        match self {
            ObjectKind::Regular(regular_object) => regular_object.sections,
            ObjectKind::Dylib(_) => &[],
        }
    }
}

impl DynamicLayoutStateExt {
    fn new(args: &MachOArgs) -> Self {
        Self {
            imported_symbols: Default::default(),
            loaded: !args.dead_strip_dylibs,
        }
    }
}

impl SinglePartSectionId {
    const fn part_id(self) -> PartId {
        PartId::from_u32(self as u32)
    }

    const fn output_section_id(self) -> OutputSectionId {
        OutputSectionId::from_u32(self as u32)
    }
}

fn collect_imported_symbol_addresses(
    imported_symbols: &[SymbolId],
    resolutions: &SymbolResolutions<MachO>,
) -> Result<Vec<ImportedSymbolWithResolution>> {
    verbose_timing_phase!("Collect imported symbol addresses");

    imported_symbols
        .iter()
        .map(|&symbol_id| {
            let resolution = resolutions
                .get(symbol_id)
                .with_context(|| "missing resolution for a stub library symbol".to_string())?;

            Ok(ImportedSymbolWithResolution {
                symbol_id,
                got_address: resolution.format_specific.got_address,
                plt_address: resolution.format_specific.plt_address,
            })
        })
        .collect()
}

fn collect_initializer_addresses(
    init_functions: &[SymbolId],
    resolutions: &SymbolResolutions<MachO>,
) -> Result<Vec<u64>> {
    verbose_timing_phase!("Collect initializer addresses");

    init_functions
        .iter()
        .map(|&symbol_id| {
            resolutions
                .get(symbol_id)
                .map(|resolution| resolution.raw_value)
                .with_context(|| format!("missing resolution for Mach-O initializer {symbol_id:?}"))
        })
        .collect()
}

fn append_got_fixups(
    imported_symbols: &[ImportedSymbolWithResolution],
    local_got_entries: &[SymbolId],
    resolutions: &SymbolResolutions<MachO>,
    fixups: &mut Vec<Fixup>,
) -> Result {
    verbose_timing_phase!("Create GOT fixups");

    for (ordinal, import) in imported_symbols.iter().enumerate() {
        if let Some(got_address) = import.got_address {
            fixups.push(Fixup {
                address: got_address.get(),
                kind: FixupKind::Bind {
                    ordinal: ordinal as u64,
                    inline_addend: 0,
                },
            });
        }
    }

    for &symbol_id in local_got_entries {
        let resolution = resolutions
            .get(symbol_id)
            .context("Missing local GOT entry symbol resolution")?;
        fixups.push(Fixup {
            address: resolution.got_address()?,
            kind: FixupKind::Rebase {
                target_address: Some(resolution.raw_value),
            },
        });
    }

    Ok(())
}

/// Returns the import table entries needed for bind addends that don't fit in the bind fixup.
fn collect_imports_with_addend(
    pending_fixups: &[PendingFixup],
    symbol_db: &crate::symbol_db::SymbolDb<MachO>,
) -> Result<Vec<ImportWithAddend>> {
    let mut imports = pending_fixups
        .iter()
        .filter_map(|fixup| match fixup.kind {
            PendingFixupKind::Bind { symbol_id, addend } if u8::try_from(addend).is_err() => {
                Some((symbol_id, addend))
            }
            _ => None,
        })
        .map(|(symbol_id, addend)| {
            // TODO: Support DYLD_CHAINED_IMPORT_ADDEND64.
            let addend = i32::try_from(addend).with_context(|| {
                format!(
                    "Bind addend {addend:#x} for symbol `{}` doesn't fit in 32 bits",
                    symbol_db.symbol_name_for_display(symbol_id)
                )
            })?;
            Ok(ImportWithAddend { symbol_id, addend })
        })
        .collect::<Result<Vec<_>>>()?;
    imports.sort_unstable();
    imports.dedup();
    Ok(imports)
}

fn resolve_pending_fixups(
    pending_fixups: &[PendingFixup],
    imported_symbols: &[ImportedSymbolWithResolution],
    imports_with_addend: &[ImportWithAddend],
    group_layouts: &[layout::GroupLayout<'_, MachO>],
    fixups: &mut Vec<Fixup>,
) -> Result {
    verbose_timing_phase!("Resolve pending fixups");

    for pending in pending_fixups {
        let group = &group_layouts[pending.file_id.group()];
        let layout::FileLayout::Object(object) = &group.files[pending.file_id.file()] else {
            bail!("Fixup location belongs to a non-object input");
        };

        let section_address = object.section_resolutions[pending.section_index.0]
            .address()
            .context("Invalid section address for fixup")?;
        let fixup_address = section_address
            .checked_add(pending.offset_in_section)
            .context("Invalid fixup address")?;

        let kind = match pending.kind {
            PendingFixupKind::Bind { symbol_id, addend } => {
                let (ordinal, inline_addend) = if let Ok(inline_addend) = u8::try_from(addend) {
                    let ordinal = imported_symbols
                        .iter()
                        .position(|import| import.symbol_id == symbol_id);
                    (ordinal, inline_addend)
                } else {
                    let ordinal = imports_with_addend
                        .binary_search_by_key(&(symbol_id, addend), |import| {
                            (import.symbol_id, i64::from(import.addend))
                        })
                        .ok()
                        .map(|index| imported_symbols.len() + index);
                    (ordinal, 0)
                };
                FixupKind::Bind {
                    ordinal: ordinal.context("Invalid ordinal for bind fixup")? as u64,
                    inline_addend,
                }
            }
            PendingFixupKind::Rebase => FixupKind::Rebase {
                target_address: None,
            },
        };

        fixups.push(Fixup {
            address: fixup_address,
            kind,
        });
    }

    Ok(())
}

/// A re-export can be the only use of a library, so mark libraries providing re-exported symbols as
/// loaded.
fn mark_reexport_providers_loaded(
    groups: &mut [layout::GroupState<'_, MachO>],
    symbol_db: &crate::symbol_db::SymbolDb<MachO>,
    reexport_symbol_ids: &[SymbolId],
) -> Result {
    verbose_timing_phase!("Mark re-export providers");

    for &symbol_id in reexport_symbol_ids {
        let file_id = symbol_db.file_id_for_symbol(symbol_id);
        let state = match &mut groups[file_id.group()].files[file_id.file()] {
            layout::FileLayoutState::StubLibrary(state) => &mut state.format_specific,
            layout::FileLayoutState::Dynamic(state) => &mut state.format_specific,
            _ => bail!("Re-export provider is not a library"),
        };
        state.loaded = true;
    }
    Ok(())
}

/// Resolves re-exports using the final, deduplicated order of imported libraries.
fn resolve_reexports(
    symbol_db: &crate::symbol_db::SymbolDb<MachO>,
    reexport_symbol_ids: &[SymbolId],
    imported_libraries: &[FileId],
) -> Result<Vec<Reexport>> {
    verbose_timing_phase!("Resolve re-exports");

    reexport_symbol_ids
        .iter()
        .map(|&id| {
            let provider = install_name(symbol_db.file_id_for_symbol(id), symbol_db);

            let ordinal = imported_libraries
                .iter()
                .position(|&file| install_name(file, symbol_db) == provider)
                .context("Re-export provider missing from imported libraries")?
                + 1;

            Ok(Reexport {
                name: symbol_db.symbol_name(id)?.bytes().to_vec(),
                dylib_ordinal: ordinal as u64,
            })
        })
        .collect()
}

/// Returns which symbols should be re-exported. Includes all exact-name exports. Symbols matched by
/// wildcards (e.g. "foo*") are only included if they're referenced by inputs.
fn reexported_symbols(symbol_db: &crate::symbol_db::SymbolDb<MachO>) -> Vec<SymbolId> {
    let Some(export_list) = &symbol_db.export_list else {
        return Vec::new();
    };

    timing_phase!("Compute re-exported symbols list");

    let explicit_symbols = export_list
        .required_symbols()
        .filter_map(|name| symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name)));

    let imported_symbols = symbol_db
        .groups
        .iter()
        .filter_map(|group| match group {
            crate::grouping::Group::Objects(objects) => Some(*objects),
            _ => None,
        })
        .flatten()
        .filter(|object| !object.is_dynamic())
        .flat_map(|object| object.symbol_id_range.as_usize())
        .map(SymbolId::from_usize)
        .filter(|&symbol_id| symbol_db.is_undefined(symbol_id));

    explicit_symbols
        .chain(imported_symbols)
        .filter_map(|symbol_id| {
            let definition = symbol_db.definition(symbol_id);
            if definition.is_undefined()
                || !symbol_db
                    .file(symbol_db.file_id_for_symbol(definition))
                    .is_dynamic()
            {
                return None;
            }

            let name = symbol_db.symbol_name(definition).ok()?;
            export_list
                .contains(&UnversionedSymbolName::prehashed(name.bytes()))
                .then_some(definition)
        })
        .unique()
        .collect()
}

#[derive(Debug, Clone)]
pub(crate) struct Reexport {
    // TODO: Change this to &'data [u8].
    pub(crate) name: Vec<u8>,
    pub(crate) dylib_ordinal: u64,
}

impl Reexport {
    pub(crate) fn trie_terminal(&self) -> crate::trie::Terminal {
        crate::trie::Terminal {
            flags: object::macho::ExportSymbolFlags(0),
            target: crate::trie::Target::Reexport {
                dylib_ordinal: self.dylib_ordinal,
            },
        }
    }
}

/// Generated, single-part sections with no addressable symbols. This suffix must end the file,
/// with the code signature last, so it can be laid out again without changing symbol addresses.
const LINKEDIT_TAIL: &[OutputSectionId] = &[
    EXPORTS_TRIE,
    FUNCTION_STARTS,
    DATA_IN_CODE,
    SYMTAB_GLOBAL,
    STRTAB,
    CODE_SIGNATURE,
];

/// Place the metadata tail after resolving symbols. These generated tables follow all input
/// sections and contain no addressable symbols, so growing them does not affect symbol values.
/// Keep their file and memory layouts in sync with __LINKEDIT's file-to-memory mapping.
fn layout_linkedit_tail(
    sections: &mut OutputSectionMap<OutputRecordLayout>,
    parts: &mut OutputSectionPartMap<OutputRecordLayout>,
    exports_size: usize,
    function_starts_size: usize,
    data_in_code_size: usize,
    signature_header_size: usize,
) {
    let start = *sections.get(LINKEDIT_TAIL[0]);
    let mut cursor = start.file_offset;
    debug_assert_eq!(LINKEDIT_TAIL.last(), Some(&CODE_SIGNATURE));

    for &section_id in LINKEDIT_TAIL {
        let part_range = section_id.part_id_range::<MachO>();
        debug_assert_eq!(part_range.end.as_usize() - part_range.start.as_usize(), 1);
        let section = sections.get_mut(section_id);
        let file_offset = section.alignment.align_up_usize(cursor);

        let file_size = match section_id {
            EXPORTS_TRIE => exports_size,
            FUNCTION_STARTS => function_starts_size,
            DATA_IN_CODE => data_in_code_size,
            CODE_SIGNATURE => {
                signature_header_size + file_offset.div_ceil(CS_BLOCK_SIZE) * CS_HASH_SIZE as usize
            }
            _ => section.file_size,
        };

        let offset_in_tail = (file_offset - start.file_offset) as u64;
        section.file_offset = file_offset;
        section.mem_offset = start.mem_offset + offset_in_tail;
        section.lma_offset = start.lma_offset + offset_in_tail;
        section.file_size = file_size;
        section.mem_size = file_size as u64;
        *parts.get_mut(section_id.base_part_id::<MachO>()) = *section;
        cursor = section.file_end();
    }
}

fn text_segment_address(layout: &Layout<'_, MachO>) -> Result<u64> {
    Ok(layout
        .segment_layouts
        .segments
        .iter()
        .find(|segment| layout.program_segments.segment_def(segment.id).name == SegmentName::TEXT)
        .context("Missing Mach-O __TEXT segment")?
        .sizes
        .mem_offset)
}

fn prepare_function_starts(layout: &Layout<'_, MachO>) -> Result<Vec<u8>> {
    if !layout.args().function_starts {
        return Ok(Vec::new());
    }

    verbose_timing_phase!("Prepare function starts");

    let addresses = collect_function_start_addresses(layout)?;
    encode_function_starts(addresses, text_segment_address(layout)?)
}

fn collect_function_start_addresses(layout: &Layout<'_, MachO>) -> Result<Vec<u64>> {
    verbose_timing_phase!("Collect function starts");

    layout
        .group_layouts
        .par_iter()
        .try_fold(Vec::new, |mut addresses, group| {
            for file in &group.files {
                let layout::FileLayout::Object(object) = file else {
                    continue;
                };

                for (symbol_index, symbol) in object.object.enumerate_symbols() {
                    if symbol.n_type.is_stab()
                        || !layout
                            .symbol_db
                            .is_canonical(object.symbol_id_range.input_to_id(symbol_index))
                    {
                        continue;
                    }

                    let Some(section_index) = object.object.symbol_section(symbol, symbol_index)?
                    else {
                        continue;
                    };

                    let Some(section_address) =
                        object.section_resolutions[section_index.0].address()
                    else {
                        continue;
                    };

                    let section = object.object.section(section_index)?;

                    if !section.is_executable() || section.size.get(LE) == 0 {
                        continue;
                    }

                    // We can't just use resolutions here, since unused local symbols in sections
                    // that were kept won't have one and we still need to include these in the
                    // function starts list.
                    let input_offset = object
                        .object
                        .symbol_offset_in_section(symbol, section_index)?;
                    let output_offset = opt_input_to_output(
                        object.section_relax_deltas.get(section_index.0),
                        input_offset,
                    );
                    addresses.push(section_address + output_offset);
                }
            }

            Ok(addresses)
        })
        .try_reduce(Vec::new, |mut left, mut right| {
            left.append(&mut right);
            Ok(left)
        })
}

fn encode_function_starts(mut addresses: Vec<u64>, image_base: u64) -> Result<Vec<u8>> {
    {
        verbose_timing_phase!("Sort function starts");
        addresses.sort_unstable();
    }

    verbose_timing_phase!("Encode function starts");

    let mut previous = image_base;
    let mut bytes = Vec::new();

    for address in addresses {
        let delta = address
            .checked_sub(previous)
            .context("Mach-O function start is before the __TEXT segment")?;

        // Aliases must not emit a zero delta, which would terminate the table early.
        if delta != 0 {
            leb128::write::unsigned(&mut bytes, delta)?;
            previous = address;
        }
    }

    bytes.push(0);
    bytes.resize(alignment::USIZE.align_up_usize(bytes.len()), 0);
    Ok(bytes)
}

/// Copies the LC_DATA_IN_CODE entries of the input objects to the output. Input offsets are
/// section addresses; output offsets are relative to the start of __TEXT. Like LLD and ld64, only
/// entries in code sections that are part of the output are kept.
fn prepare_data_in_code(layout: &Layout<'_, MachO>) -> Result<Vec<DataInCodeEntry>> {
    if !layout.args().data_in_code_info {
        return Ok(Vec::new());
    }

    verbose_timing_phase!("Prepare data in code");

    let text_address = text_segment_address(layout)?;
    let mut entries = layout
        .group_layouts
        .par_iter()
        .try_fold(Vec::new, |mut entries, group| -> Result<Vec<_>> {
            for file in &group.files {
                let layout::FileLayout::Object(object) = file else {
                    continue;
                };

                for entry in object.object.data_in_code() {
                    let input_address = u64::from(entry.offset.get(LE));
                    let Some((section_index, section)) = object
                        .object
                        .sections()
                        .iter()
                        .enumerate()
                        .find(|(_, section)| {
                            let start = section.addr.get(LE);
                            (start..start + section.size.get(LE)).contains(&input_address)
                        })
                        .filter(|(_, section)| section.is_executable())
                    else {
                        continue;
                    };

                    let Some(section_address) = object.section_resolutions[section_index].address()
                    else {
                        continue;
                    };

                    let output_offset = opt_input_to_output(
                        object.section_relax_deltas.get(section_index),
                        input_address - section.addr.get(LE),
                    );
                    let offset = (section_address + output_offset)
                        .checked_sub(text_address)
                        .and_then(|offset| u32::try_from(offset).ok())
                        .context("Mach-O data in code offset does not fit in 32 bits")?;

                    entries.push(DataInCodeEntry {
                        offset: object::U32::new(LE, offset),
                        ..*entry
                    });
                }
            }

            Ok(entries)
        })
        .try_reduce(Vec::new, |mut left, mut right| {
            left.append(&mut right);
            Ok(left)
        })?;

    entries.sort_unstable_by_key(|entry| entry.offset.get(LE));
    Ok(entries)
}

fn prepare_exports_trie(
    layout: &Layout<'_, MachO>,
    trie: crate::trie::Trie,
) -> Result<crate::trie::PreparedTrie> {
    if !layout.symbol_db.output_kind.needs_dynsym() {
        return Ok(crate::trie::PreparedTrie::default());
    }

    verbose_timing_phase!("Prepare exports trie");

    let image_base = text_segment_address(layout)?;

    let mut symbols = layout
        .dynamic_symbol_definitions
        .iter()
        .map(|symbol| {
            let resolution = layout
                .symbol_resolutions
                .get(symbol.symbol_id)
                .with_context(|| {
                    format!(
                        "Missing resolution for exported symbol `{}`",
                        String::from_utf8_lossy(symbol.name)
                    )
                })?;

            let (address, mut flags) = if resolution.is_absolute() {
                (
                    resolution.raw_value,
                    object::macho::EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE.into(),
                )
            } else {
                let is_thread_local = layout
                    .symbol_db
                    .output_section_id(symbol.symbol_id)
                    .map(|id| layout.output_sections.primary_output_section(id))
                    .is_some_and(|id| {
                        layout.output_sections.section_flags(id).typ() == S_THREAD_LOCAL_VARIABLES
                    });

                let kind = if is_thread_local {
                    object::macho::EXPORT_SYMBOL_FLAGS_KIND_THREAD_LOCAL
                } else {
                    object::macho::EXPORT_SYMBOL_FLAGS_KIND_REGULAR
                };

                (
                    resolution
                        .raw_value
                        .checked_sub(image_base)
                        .with_context(|| {
                            format!(
                                "Exported symbol `{}` is before the Mach-O image base",
                                String::from_utf8_lossy(symbol.name)
                            )
                        })?,
                    kind.into(),
                )
            };

            if exported_symbol_is_weak(layout, symbol.symbol_id)? {
                flags |= object::macho::EXPORT_SYMBOL_FLAGS_WEAK_DEFINITION;
            }

            Ok(crate::trie::Terminal {
                target: crate::trie::Target::Regular { address },
                flags,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    symbols.extend(
        layout
            .format_specific
            .reexports
            .iter()
            .map(Reexport::trie_terminal),
    );

    Ok(trie.prepare(symbols))
}

fn exported_symbol_is_weak(layout: &Layout<'_, MachO>, symbol_id: SymbolId) -> Result<bool> {
    let file_id = layout.symbol_db.file_id_for_symbol(symbol_id);
    let layout::FileLayout::Object(object) = layout.file_layout(file_id) else {
        return Ok(false);
    };
    let symbol_index = object.symbol_id_range.id_to_input(symbol_id);
    Ok(object.object.symbol(symbol_index)?.is_weak())
}

pub(crate) fn build_sectcreate_object(
    segname: &str,
    sectname: &str,
    contents: &[u8],
) -> Result<Vec<u8>> {
    let mut object = object::write::Object::new(
        object::BinaryFormat::MachO,
        object::Architecture::Aarch64,
        Endianness::Little,
    );
    let section = object.add_section(
        segname.as_bytes().to_vec(),
        sectname.as_bytes().to_vec(),
        object::SectionKind::Data,
    );
    object.section_mut(section).flags = object::SectionFlags::MachO {
        flags: macho::S_ATTR_NO_DEAD_STRIP,
        reserved2: 0,
    };
    object.set_section_data(section, contents, 1);
    Ok(object.write()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_starts_encoding() {
        for base in [0, MACHO_START_MEM_ADDRESS] {
            // Unsorted addresses, aliases, and one-, two- and three-byte ULEB128 deltas.
            let addresses = [0x40c0, 0x40, 0xc0, 0x40, 0xc0].map(|offset| base + offset);
            assert_eq!(
                encode_function_starts(addresses.to_vec(), base).unwrap(),
                [0x40, 0x80, 0x01, 0x80, 0x80, 0x01, 0, 0]
            );
        }
        assert_eq!(encode_function_starts(Vec::new(), 0).unwrap(), [0; 8]);
        assert!(encode_function_starts(vec![0xff], 0x100).is_err());
    }

    #[test]
    fn place_exports_across_signature_page_boundary() {
        let page = CS_BLOCK_SIZE;
        for (
            exports_size,
            function_starts_size,
            data_in_code_size,
            symtab_offset,
            signature_offset,
            pages,
        ) in [
            (0, 0, 0, page, page + 0x30, 2),
            (127, 0, 0, page + 0x80, page + 0xb0, 2),
            // Closest 16-byte-aligned signature offsets below, at and above a page boundary.
            (page - 0x40, 0, 0, 2 * page - 0x40, 2 * page - 0x10, 2),
            (page - 0x30, 0, 0, 2 * page - 0x30, 2 * page, 2),
            (page - 0x20, 0, 0, 2 * page - 0x20, 2 * page + 0x10, 3),
            (127, 8, 0, page + 0x88, page + 0xb0, 2),
            (page - 0x40, 8, 0, 2 * page - 0x38, 2 * page - 0x10, 2),
            (page - 0x30, 8, 0, 2 * page - 0x28, 2 * page, 2),
            (page - 0x20, 8, 0, 2 * page - 0x18, 2 * page + 0x10, 3),
            (0, page + 8, 0, 2 * page + 8, 2 * page + 0x30, 3),
            (127, 8, 16, page + 0x98, page + 0xc0, 2),
            (page - 0x30, 0, 8, 2 * page - 0x28, 2 * page, 2),
            (page - 0x20, 0, 16, 2 * page - 0x10, 2 * page + 0x20, 3),
        ] {
            let mut sections = OutputSectionMap::with_size(SinglePartSectionId::Count as usize);
            let mut parts = OutputSectionPartMap::default();
            let signature_header_size = CS_HEADERS_SIZE as usize + 16;
            for (id, offset, size, alignment) in [
                (EXPORTS_TRIE, page, 0, alignment::MIN),
                (FUNCTION_STARTS, page, 0, alignment::USIZE),
                (DATA_IN_CODE, page, 0, alignment::USIZE),
                (SYMTAB_GLOBAL, page, 32, alignment::USIZE),
                (STRTAB, page + 0x20, 7, alignment::MIN),
                (
                    CODE_SIGNATURE,
                    page + 0x30,
                    signature_header_size,
                    Alignment {
                        exponent: CS_SECTION_ALIGNMENT_EXP,
                    },
                ),
            ] {
                let record = OutputRecordLayout {
                    file_offset: offset,
                    file_size: size,
                    mem_offset: 0x1_0000_0000 + offset as u64,
                    lma_offset: 0x1_0000_0000 + offset as u64,
                    mem_size: size as u64,
                    alignment,
                };
                *sections.get_mut(id) = record;
                *parts.get_mut(id.base_part_id::<MachO>()) = record;
            }

            layout_linkedit_tail(
                &mut sections,
                &mut parts,
                exports_size,
                function_starts_size,
                data_in_code_size,
                signature_header_size,
            );

            assert_eq!(sections.get(EXPORTS_TRIE).file_size, exports_size);
            assert_eq!(
                sections.get(FUNCTION_STARTS).file_size,
                function_starts_size
            );
            assert_eq!(
                sections.get(FUNCTION_STARTS).file_end(),
                sections.get(DATA_IN_CODE).file_offset
            );
            assert_eq!(sections.get(DATA_IN_CODE).file_size, data_in_code_size);
            assert_eq!(sections.get(DATA_IN_CODE).file_end(), symtab_offset);
            assert_eq!(sections.get(SYMTAB_GLOBAL).file_offset, symtab_offset);
            assert_eq!(sections.get(STRTAB).file_offset, symtab_offset + 32);
            let signature = sections.get(CODE_SIGNATURE);
            assert_eq!(signature.file_offset, signature_offset);
            assert_eq!(
                signature.file_size,
                signature_header_size + pages * CS_HASH_SIZE as usize
            );
            for &id in LINKEDIT_TAIL {
                let record = sections.get(id);
                assert_eq!(*record, parts.get(id.base_part_id::<MachO>()));
                assert_eq!(record.mem_size, record.file_size as u64);
                assert_eq!(record.mem_offset, 0x1_0000_0000 + record.file_offset as u64);
                assert_eq!(record.lma_offset, record.mem_offset);
            }
        }
    }

    #[test]
    fn sectcreate_object_parses() {
        use object::Object as _;
        use object::ObjectSection as _;

        let bytes = build_sectcreate_object("__TEXT", "__info", b"hello").unwrap();
        assert!(File::parse_bytes(&bytes, false).is_ok());
        let object = object::File::parse(bytes.as_slice()).unwrap();
        let section = object.section_by_name("__info").unwrap();
        assert_eq!(section.segment_name().unwrap(), Some("__TEXT"));
        assert_eq!(section.data().unwrap(), b"hello");
    }

    #[test]
    fn sectcreate_rejects_long_names() {
        assert!(build_sectcreate_object("__SEGMENT_TOO_LONG", "__info", b"x").is_err());
        assert!(build_sectcreate_object("__TEXT", "__SECTION_TOO_LONG", b"x").is_err());
    }
}
