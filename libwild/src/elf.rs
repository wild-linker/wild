use crate::FileSystem;
use crate::alignment;
use crate::alignment::Alignment;
use crate::arch::Architecture;
use crate::args::BSymbolicKind;
use crate::args::RelocationModel;
use crate::args::elf::BuildIdOption;
use crate::args::elf::CetReport;
use crate::args::elf::ElfArgs;
use crate::args::elf::IcfMode;
use crate::args::elf::RwxSegmentReport;
use crate::args::elf::TextRelocationMode;
use crate::bail;
use crate::debug_assert_bail;
use crate::elf_writer;
use crate::ensure;
use crate::erratum843419::ErratumSectionInfo;
use crate::erratum843419::erratum_section_info;
use crate::error;
use crate::error::Context as _;
use crate::error::MultiErrorBuilder;
use crate::error::Result;
use crate::expression_eval;
use crate::file_kind::FileKind;
use crate::file_writer::copy_section_data;
use crate::gdb_index::InputDebugIndexSection;
use crate::grouping::Group;
use crate::grouping::SequencedLinkerScript;
use crate::input_data::FileId;
use crate::input_data::InputBytes;
use crate::input_data::InputRef;
use crate::input_section_id::InputSectionIndex;
use crate::layout;
use crate::layout::CommonGroupState;
use crate::layout::DynamicSymbolDefinition;
use crate::layout::HandlerData as _;
use crate::layout::ObjectLayout;
use crate::layout::ObjectLayoutState;
use crate::layout::OutputRecordLayout;
use crate::layout::Resolution;
use crate::layout::SectionGcUnit;
use crate::layout::SymbolCopyInfo;
use crate::layout::objects_iter;
use crate::layout_rules::SectionKind;
use crate::layout_rules::SectionRule;
use crate::layout_rules::SectionRuleOutcome;
use crate::linker_script;
use crate::output_kind::OutputKind;
use crate::output_section_id::CustomSectionIds;
use crate::output_section_id::OrderEvent;
use crate::output_section_id::OutputOrder;
use crate::output_section_id::OutputOrderBuilder;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::OutputSections;
use crate::output_section_id::SectionIdentity;
use crate::output_section_id::SectionName;
use crate::output_section_id::SectionOutputInfo;
use crate::output_section_map::OutputSectionMap;
use crate::output_section_part_map::OutputSectionPartMap;
use crate::parsing::InternalSymDefInfo;
use crate::parsing::ProcessedLinkerScript;
use crate::parsing::SymbolPlacement;
use crate::part_id::PartId;
use crate::platform;
use crate::platform::Arch;
use crate::platform::Args as _;
use crate::platform::CommonSymbol;
use crate::platform::DynamicTagValues as _;
use crate::platform::FrameIndex;
use crate::platform::ObjectFile;
use crate::platform::Platform;
use crate::platform::ProgramSegmentDef as _;
use crate::platform::RawSymbolName as _;
use crate::platform::Relaxation as _;
use crate::platform::Relocation;
use crate::platform::RelocationSequence;
use crate::platform::SectionAttributes as _;
use crate::platform::SectionFlags as _;
use crate::platform::SectionHeader as _;
use crate::platform::SectionType as _;
use crate::platform::Symbol as _;
use crate::platform::ThunkConfig;
use crate::platform::VerneedTable as _;
use crate::program_segments::ProgramSegmentId;
use crate::program_segments::ProgramSegments;
use crate::program_segments::SegmentEntry;
use crate::resolution::LoadedMetrics;
use crate::resolution::SectionSlot;
use crate::string_merging::MergedStringStartAddresses;
use crate::string_merging::MergedStringsSection;
use crate::symbol::UnversionedSymbolName;
use crate::symbol_db::SymbolDb;
use crate::symbol_db::SymbolId;
use crate::symbol_db::Visibility;
use crate::timing_phase;
use crate::value_flags::AtomicPerSymbolFlags;
use crate::value_flags::ValueFlags;
use crate::verbose_timing_phase;
use crate::version_script::VersionScript;
use crate::writable_elf::WritableCompressionHeader;
use crate::writable_elf::WritableDynamicEntry;
use crate::writable_elf::WritableFileHeader;
use crate::writable_elf::WritableNoteHeader;
use crate::writable_elf::WritableProgramHeader;
use crate::writable_elf::WritableRel;
use crate::writable_elf::WritableRela;
use crate::writable_elf::WritableRelr;
use crate::writable_elf::WritableSectionHeader;
use crate::writable_elf::WritableSymbol;
use foldhash::HashSet;
use hashbrown::HashMap;
use indexmap::IndexMap;
use itertools::Itertools as _;
use leb128::write::unsigned_len as uleb128_size;
use linker_utils::elf::PageMask;
use linker_utils::elf::RISCV_ATTRIBUTE_VENDOR_NAME;
use linker_utils::elf::RelocationKind;
use linker_utils::elf::RelocationKindInfo;
use linker_utils::elf::RelocationSize;
use linker_utils::elf::SectionFlags;
use linker_utils::elf::SectionType;
use linker_utils::elf::SegmentFlags;
use linker_utils::elf::SegmentType;
use linker_utils::elf::pf;
use linker_utils::elf::pt;
use linker_utils::elf::riscvattr::TAG_RISCV_ARCH;
use linker_utils::elf::riscvattr::TAG_RISCV_ATOMIC_ABI;
use linker_utils::elf::riscvattr::TAG_RISCV_PRIV_SPEC;
use linker_utils::elf::riscvattr::TAG_RISCV_PRIV_SPEC_MINOR;
use linker_utils::elf::riscvattr::TAG_RISCV_PRIV_SPEC_REVISION;
use linker_utils::elf::riscvattr::TAG_RISCV_STACK_ALIGN;
use linker_utils::elf::riscvattr::TAG_RISCV_UNALIGNED_ACCESS;
use linker_utils::elf::riscvattr::TAG_RISCV_WHOLE_FILE;
use linker_utils::elf::riscvattr::TAG_RISCV_X3_REG_USAGE;
use linker_utils::elf::secnames;
#[allow(clippy::wildcard_imports)]
use linker_utils::elf::secnames::*;
use linker_utils::elf::shf;
use linker_utils::elf::sht;
use linker_utils::relaxation::RelocationModifier;
use linker_utils::utils::read_string;
use linker_utils::utils::read_u32;
use linker_utils::utils::read_uleb128;
use object::LittleEndian;
use object::elf::GNU_PROPERTY_X86_FEATURE_1_AND;
use object::elf::GNU_PROPERTY_X86_FEATURE_1_IBT;
use object::elf::GNU_PROPERTY_X86_FEATURE_1_SHSTK;
use object::read::elf::CompressionHeader;
use object::read::elf::Crel;
use object::read::elf::CrelIterator;
use object::read::elf::Dyn as _;
use object::read::elf::FileHeader as _;
use object::read::elf::RelocationSections;
use object::read::elf::SectionHeader as _;
use rayon::Scope;
use rayon::prelude::*;
use smallvec::SmallVec;
use std::borrow::Cow;
use std::cmp::Reverse;
use std::marker::PhantomData;
use std::mem::offset_of;
use std::num::NonZeroU32;
use std::num::NonZeroU64;
use std::ops::Range;
use std::sync::atomic;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use zerocopy::FromBytes;
use zerocopy::IntoBytes;
use zerocopy::KnownLayout;

pub(crate) const RISCV_GLOBAL_POINTER_SYMBOL_NAME: &str = "__global_pointer$";
pub(crate) const RISCV_GLOBAL_POINTER_OFFSET: u64 = 0x800;

/// The ppc64 TOC base symbol. Defined to point at the start of the GOT.
pub(crate) const TOC_SYMBOL_NAME: &str = ".TOC.";

pub(crate) const THUNK_SYMBOL_PREFIX: &str = "__thunk_";

pub(crate) fn link_for_arch<'data, F: FileSystem>(
    linker: &'data crate::Linker<F>,
    args: &'data ElfArgs,
) -> Result<crate::LinkerOutput<'data>> {
    match args.architecture() {
        crate::arch::Architecture::X86_64 => {
            linker.link_for_arch::<Elf64, crate::elf_x86_64::ElfX86_64>(args)
        }
        crate::arch::Architecture::AArch64 => {
            linker.link_for_arch::<Elf64, crate::elf_aarch64::ElfAArch64>(args)
        }
        crate::arch::Architecture::RiscV64 => {
            linker.link_for_arch::<Elf64, crate::elf_riscv::ElfRiscV64>(args)
        }
        crate::arch::Architecture::LoongArch64 => {
            linker.link_for_arch::<Elf64, crate::elf_loongarch64::ElfLoongArch64>(args)
        }
        crate::arch::Architecture::Ppc64 => {
            linker.link_for_arch::<Elf64, crate::elf_ppc64::ElfPpc64>(args)
        }
        crate::arch::Architecture::RiscV32 => {
            linker.link_for_arch::<Elf32, crate::elf_riscv::ElfRiscV32>(args)
        }
        crate::arch::Architecture::I386 => {
            linker.link_for_arch::<Elf32, crate::elf_i386::ElfI386>(args)
        }
        crate::arch::Architecture::Unsupported => {
            bail!(
                "No default target architecture known for host platform. \
                    Please specify an architecture with -m"
            )
        }
    }
}

pub(crate) trait ElfWord:
    Copy + FromBytes + IntoBytes + Into<u64> + Send + Sync + object::Pod
{
    fn from_u64(value: u64) -> Result<Self>;
    fn from_le_bytes(bytes: &[u8]) -> Self;
}

impl ElfWord for u32 {
    fn from_u64(value: u64) -> Result<Self> {
        let hi = (value >> 32) as u32;
        if hi == 0 || hi == u32::MAX {
            Ok(value as u32)
        } else {
            bail!("ELF word value 0x{value:x} does not fit in ELF32")
        }
    }

    fn from_le_bytes(bytes: &[u8]) -> Self {
        u32::from_le_bytes(bytes.try_into().unwrap())
    }
}

impl ElfWord for u64 {
    fn from_u64(value: u64) -> Result<Self> {
        Ok(value)
    }

    fn from_le_bytes(bytes: &[u8]) -> Self {
        u64::from_le_bytes(bytes.try_into().unwrap())
    }
}

pub(crate) trait ElfClass: Copy + Default + Send + Sync + std::fmt::Debug + 'static {
    type FileHeader: object::read::elf::FileHeader<
            Endian = LittleEndian,
            Word: ElfWord,
            CompressionHeader: WritableCompressionHeader + Default,
            NoteHeader: WritableNoteHeader,
            ProgramHeader: WritableProgramHeader,
            Relr: WritableRelr,
            SectionHeader: platform::SectionHeader + WritableSectionHeader,
            Sym: ElfSymbol<Class = Self>,
            Dyn: WritableDynamicEntry + Send + Sync,
            Rel: WritableRel + Send + Sync + Copy + 'static,
            Rela: WritableRela + Send + Sync + Copy + 'static,
        > + WritableFileHeader;

    const FILE_HEADER_SIZE: u16 = size_of::<Self::FileHeader>() as u16;
    const PROGRAM_HEADER_SIZE: u16 = size_of::<ProgramHeader<Self>>() as u16;
    const SECTION_HEADER_SIZE: u16 = size_of::<SectionHeader<Self>>() as u16;
    const ADDRESS_SIZE: u64 = size_of::<Word<Self>>() as u64;
    const ADDRESS_ALIGNMENT: Alignment = Alignment {
        exponent: Self::ADDRESS_SIZE.trailing_zeros() as u8,
    };
    const GOT_ENTRY_SIZE: u64 = Self::ADDRESS_SIZE;
    const REL_ENTRY_SIZE: u64 = size_of::<Rel<Self>>() as u64;
    const RELA_ENTRY_SIZE: u64 = size_of::<Rela<Self>>() as u64;
    const RELR_ENTRY_SIZE: u64 = size_of::<Relr<Self>>() as u64;
    const SYMTAB_ENTRY_SIZE: u64 = size_of::<SymtabEntry<Self>>() as u64;
    const DYNAMIC_ENTRY_SIZE: u64 = size_of::<DynamicEntry<Self>>() as u64;
    const NOTE_HEADER_SIZE: u64 = size_of::<NoteHeader<Self>>() as u64;
    const GNU_HASH_ENTRY_SIZE: u64 = if Self::ADDRESS_SIZE == 4 { 4 } else { 0 };
    const GNU_HASH_BLOOM_SIZE: u64 = Self::ADDRESS_SIZE;
    const PROGRAM_HEADER_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const SECTION_HEADER_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const GOT_ENTRY_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const RELA_ENTRY_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const RELR_ENTRY_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const GNU_HASH_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const SYMTAB_ENTRY_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const VERSION_D_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const VERSION_R_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
    const GNU_PROPERTY_ALIGNMENT: Alignment = Self::ADDRESS_ALIGNMENT;
}

pub(crate) trait ElfSymbol:
    object::read::elf::Sym<Endian = LittleEndian>
    + WritableSymbol
    + Default
    + std::fmt::Debug
    + Copy
    + Send
    + Sync
    + 'static
{
    type Class: ElfClass;
}

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct Class64;

impl ElfClass for Class64 {
    type FileHeader = object::elf::FileHeader64<LittleEndian>;
}

impl ElfSymbol for object::elf::Sym64<LittleEndian> {
    type Class = Class64;
}

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct Class32;

impl ElfClass for Class32 {
    type FileHeader = object::elf::FileHeader32<LittleEndian>;
}

impl ElfSymbol for object::elf::Sym32<LittleEndian> {
    type Class = Class32;
}

pub(crate) type FileHeader<C> = <C as ElfClass>::FileHeader;
pub(crate) type Word<C> = <FileHeader<C> as object::read::elf::FileHeader>::Word;
pub(crate) type ProgramHeader<C> = <FileHeader<C> as object::read::elf::FileHeader>::ProgramHeader;
pub(crate) type SectionHeader<C> = <FileHeader<C> as object::read::elf::FileHeader>::SectionHeader;
pub(crate) type SymtabEntry<C> = <FileHeader<C> as object::read::elf::FileHeader>::Sym;
pub(crate) type DynamicEntry<C> = <FileHeader<C> as object::read::elf::FileHeader>::Dyn;
pub(crate) type CompressionHeaderEntry<C> =
    <FileHeader<C> as object::read::elf::FileHeader>::CompressionHeader;
pub(crate) type Rela<C> = <FileHeader<C> as object::read::elf::FileHeader>::Rela;
pub(crate) type Rel<C> = <FileHeader<C> as object::read::elf::FileHeader>::Rel;
pub(crate) type Relr<C> = <FileHeader<C> as object::read::elf::FileHeader>::Relr;
pub(crate) type NoteHeader<C> = <FileHeader<C> as object::read::elf::FileHeader>::NoteHeader;
pub(crate) type FileHeader64 = FileHeader<Class64>;
pub(crate) type FileHeader32 = FileHeader<Class32>;
pub(crate) type GnuHashHeader = object::elf::GnuHashHeader<LittleEndian>;
pub(crate) type Verdef = object::elf::Verdef<LittleEndian>;
pub(crate) type Verdaux = object::elf::Verdaux<LittleEndian>;
pub(crate) type Verneed = object::elf::Verneed<LittleEndian>;
pub(crate) type Vernaux = object::elf::Vernaux<LittleEndian>;
pub(crate) type Versym = object::elf::Versym<LittleEndian>;
pub(crate) type VerdefIterator<'data, C> = object::read::elf::VerdefIterator<'data, FileHeader<C>>;
type VerneedIterator<'data, C> = object::read::elf::VerneedIterator<'data, FileHeader<C>>;
type SectionTable<'data, C> = object::read::elf::SectionTable<'data, FileHeader<C>>;
type SymbolTable<'data, C> = object::read::elf::SymbolTable<'data, FileHeader<C>>;

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct Elf<C: ElfClass>(PhantomData<C>);

pub(crate) type Elf32 = Elf<Class32>;
pub(crate) type File32<'data> = File<'data, Class32>;

pub(crate) type Elf64 = Elf<Class64>;
pub(crate) type File64<'data> = File<'data, Class64>;

#[repr(u32)]
#[derive(Clone, Copy)]
enum SinglePartSectionId {
    ProgramHeaders = crate::output_section_id::NUM_COMMON_SINGLE_PART_SECTIONS,
    SectionHeaders,
    Shstrtab,
    Strtab,
    Got,
    GotRelr,
    PltGot,
    RelaPlt,
    RelPlt,
    EhFrameHdr,
    EhFrame,
    Sframe,
    Dynamic,
    SysvHash,
    GnuHash,
    Dynsym,
    Dynstr,
    Interp,
    GnuVersion,
    GnuVersionD,
    GnuVersionR,
    NoteGnuProperty,
    NoteGnuBuildId,
    SymtabLocal,
    SymtabGlobal,
    RelaDynRelative,
    RelaDynGeneral,
    RelDynRelative,
    RelDynGeneral,
    RiscvAttributes,
    RelroPadding,
    RelrDyn,
    SymtabShndxLocal,
    SymtabShndxGlobal,
    GdbIndex,

    // Must be last.
    Count,
}

#[repr(u32)]
#[derive(Clone, Copy)]
enum RegularSectionId {
    Rodata,
    InitArray,
    FiniArray,
    PreinitArray,
    Text,
    Init,
    Fini,
    Data,
    Tdata,
    Tbss,
    Bss,
    Comment,
    GccExceptTable,
    NoteAbiTag,
    DataRelRo,
    Toc,
    PartialLinkingSingletons,
    Sdata,
    Sbss,

    // Must be last.
    Count,
}

const ELF_NUM_SINGLE_PART_SECTIONS: u32 = SinglePartSectionId::Count as u32;
const ELF_NUM_BUILT_IN_REGULAR_SECTIONS: usize = RegularSectionId::Count as usize;
const ELF_NUM_BUILT_IN_SECTIONS: usize =
    ELF_NUM_SINGLE_PART_SECTIONS as usize + ELF_NUM_BUILT_IN_REGULAR_SECTIONS;

pub(crate) mod part_id {
    use super::SinglePartSectionId;
    use crate::part_id::PartId;

    pub(crate) const PROGRAM_HEADERS: PartId = SinglePartSectionId::ProgramHeaders.part_id();
    pub(crate) const SECTION_HEADERS: PartId = SinglePartSectionId::SectionHeaders.part_id();
    pub(crate) const SHSTRTAB: PartId = SinglePartSectionId::Shstrtab.part_id();
    pub(crate) const STRTAB: PartId = SinglePartSectionId::Strtab.part_id();
    pub(crate) const GOT: PartId = SinglePartSectionId::Got.part_id();
    pub(crate) const GOT_RELR: PartId = SinglePartSectionId::GotRelr.part_id();
    pub(crate) const PLT_GOT: PartId = SinglePartSectionId::PltGot.part_id();
    pub(crate) const RELA_PLT: PartId = SinglePartSectionId::RelaPlt.part_id();
    pub(crate) const REL_PLT: PartId = SinglePartSectionId::RelPlt.part_id();
    pub(crate) const EH_FRAME: PartId = SinglePartSectionId::EhFrame.part_id();
    pub(crate) const EH_FRAME_HDR: PartId = SinglePartSectionId::EhFrameHdr.part_id();
    pub(crate) const DYNAMIC: PartId = SinglePartSectionId::Dynamic.part_id();
    pub(crate) const SYSV_HASH: PartId = SinglePartSectionId::SysvHash.part_id();
    pub(crate) const GNU_HASH: PartId = SinglePartSectionId::GnuHash.part_id();
    pub(crate) const DYNSYM: PartId = SinglePartSectionId::Dynsym.part_id();
    pub(crate) const DYNSTR: PartId = SinglePartSectionId::Dynstr.part_id();
    pub(crate) const INTERP: PartId = SinglePartSectionId::Interp.part_id();
    pub(crate) const GNU_VERSION: PartId = SinglePartSectionId::GnuVersion.part_id();
    pub(crate) const GNU_VERSION_D: PartId = SinglePartSectionId::GnuVersionD.part_id();
    pub(crate) const GNU_VERSION_R: PartId = SinglePartSectionId::GnuVersionR.part_id();
    pub(crate) const NOTE_GNU_PROPERTY: PartId = SinglePartSectionId::NoteGnuProperty.part_id();
    pub(crate) const NOTE_GNU_BUILD_ID: PartId = SinglePartSectionId::NoteGnuBuildId.part_id();
    pub(crate) const SYMTAB_LOCAL: PartId = SinglePartSectionId::SymtabLocal.part_id();
    pub(crate) const SYMTAB_GLOBAL: PartId = SinglePartSectionId::SymtabGlobal.part_id();
    pub(crate) const RELA_DYN_RELATIVE: PartId = SinglePartSectionId::RelaDynRelative.part_id();
    pub(crate) const RELA_DYN_GENERAL: PartId = SinglePartSectionId::RelaDynGeneral.part_id();
    pub(crate) const REL_DYN_RELATIVE: PartId = SinglePartSectionId::RelDynRelative.part_id();
    pub(crate) const REL_DYN_GENERAL: PartId = SinglePartSectionId::RelDynGeneral.part_id();
    pub(crate) const RISCV_ATTRIBUTES: PartId = SinglePartSectionId::RiscvAttributes.part_id();
    pub(crate) const RELR_DYN: PartId = SinglePartSectionId::RelrDyn.part_id();
    pub(crate) const SYMTAB_SHNDX_LOCAL: PartId = SinglePartSectionId::SymtabShndxLocal.part_id();
    pub(crate) const SYMTAB_SHNDX_GLOBAL: PartId = SinglePartSectionId::SymtabShndxGlobal.part_id();
    pub(crate) const GDB_INDEX: PartId = SinglePartSectionId::GdbIndex.part_id();
}

pub(crate) mod output_section_id {
    use super::RegularSectionId;
    use super::SinglePartSectionId;
    use crate::output_section_id::OutputSectionId;

    pub(crate) const PROGRAM_HEADERS: OutputSectionId =
        SinglePartSectionId::ProgramHeaders.output_section_id();
    pub(crate) const SECTION_HEADERS: OutputSectionId =
        SinglePartSectionId::SectionHeaders.output_section_id();
    pub(crate) const SHSTRTAB: OutputSectionId = SinglePartSectionId::Shstrtab.output_section_id();
    pub(crate) const STRTAB: OutputSectionId = SinglePartSectionId::Strtab.output_section_id();
    pub(crate) const GOT: OutputSectionId = SinglePartSectionId::Got.output_section_id();
    pub(crate) const GOT_RELR: OutputSectionId = SinglePartSectionId::GotRelr.output_section_id();
    pub(crate) const PLT_GOT: OutputSectionId = SinglePartSectionId::PltGot.output_section_id();
    pub(crate) const RELA_PLT: OutputSectionId = SinglePartSectionId::RelaPlt.output_section_id();
    pub(crate) const REL_PLT: OutputSectionId = SinglePartSectionId::RelPlt.output_section_id();
    pub(crate) const EH_FRAME: OutputSectionId = SinglePartSectionId::EhFrame.output_section_id();
    pub(crate) const EH_FRAME_HDR: OutputSectionId =
        SinglePartSectionId::EhFrameHdr.output_section_id();
    pub(crate) const SFRAME: OutputSectionId = SinglePartSectionId::Sframe.output_section_id();
    pub(crate) const DYNAMIC: OutputSectionId = SinglePartSectionId::Dynamic.output_section_id();
    pub(crate) const HASH: OutputSectionId = SinglePartSectionId::SysvHash.output_section_id();
    pub(crate) const GNU_HASH: OutputSectionId = SinglePartSectionId::GnuHash.output_section_id();
    pub(crate) const DYNSYM: OutputSectionId = SinglePartSectionId::Dynsym.output_section_id();
    pub(crate) const DYNSTR: OutputSectionId = SinglePartSectionId::Dynstr.output_section_id();
    pub(crate) const INTERP: OutputSectionId = SinglePartSectionId::Interp.output_section_id();
    pub(crate) const GNU_VERSION: OutputSectionId =
        SinglePartSectionId::GnuVersion.output_section_id();
    pub(crate) const GNU_VERSION_D: OutputSectionId =
        SinglePartSectionId::GnuVersionD.output_section_id();
    pub(crate) const GNU_VERSION_R: OutputSectionId =
        SinglePartSectionId::GnuVersionR.output_section_id();
    pub(crate) const NOTE_GNU_PROPERTY: OutputSectionId =
        SinglePartSectionId::NoteGnuProperty.output_section_id();
    pub(crate) const NOTE_GNU_BUILD_ID: OutputSectionId =
        SinglePartSectionId::NoteGnuBuildId.output_section_id();
    pub(crate) const SYMTAB_LOCAL: OutputSectionId =
        SinglePartSectionId::SymtabLocal.output_section_id();
    pub(crate) const SYMTAB_GLOBAL: OutputSectionId =
        SinglePartSectionId::SymtabGlobal.output_section_id();
    pub(crate) const RELA_DYN_RELATIVE: OutputSectionId =
        SinglePartSectionId::RelaDynRelative.output_section_id();
    pub(crate) const RELA_DYN_GENERAL: OutputSectionId =
        SinglePartSectionId::RelaDynGeneral.output_section_id();
    pub(crate) const REL_DYN_RELATIVE: OutputSectionId =
        SinglePartSectionId::RelDynRelative.output_section_id();
    pub(crate) const REL_DYN_GENERAL: OutputSectionId =
        SinglePartSectionId::RelDynGeneral.output_section_id();
    pub(crate) const RISCV_ATTRIBUTES: OutputSectionId =
        SinglePartSectionId::RiscvAttributes.output_section_id();
    pub(crate) const RELRO_PADDING: OutputSectionId =
        SinglePartSectionId::RelroPadding.output_section_id();
    pub(crate) const RELR_DYN: OutputSectionId = SinglePartSectionId::RelrDyn.output_section_id();
    pub(crate) const SYMTAB_SHNDX_LOCAL: OutputSectionId =
        SinglePartSectionId::SymtabShndxLocal.output_section_id();
    pub(crate) const SYMTAB_SHNDX_GLOBAL: OutputSectionId =
        SinglePartSectionId::SymtabShndxGlobal.output_section_id();
    pub(crate) const GDB_INDEX: OutputSectionId = SinglePartSectionId::GdbIndex.output_section_id();

    pub(crate) const RODATA: OutputSectionId = RegularSectionId::Rodata.output_section_id();
    pub(crate) const INIT_ARRAY: OutputSectionId = RegularSectionId::InitArray.output_section_id();
    pub(crate) const FINI_ARRAY: OutputSectionId = RegularSectionId::FiniArray.output_section_id();
    pub(crate) const PREINIT_ARRAY: OutputSectionId =
        RegularSectionId::PreinitArray.output_section_id();
    pub(crate) const TEXT: OutputSectionId = RegularSectionId::Text.output_section_id();
    pub(crate) const INIT: OutputSectionId = RegularSectionId::Init.output_section_id();
    pub(crate) const FINI: OutputSectionId = RegularSectionId::Fini.output_section_id();
    pub(crate) const DATA: OutputSectionId = RegularSectionId::Data.output_section_id();
    pub(crate) const TDATA: OutputSectionId = RegularSectionId::Tdata.output_section_id();
    pub(crate) const TBSS: OutputSectionId = RegularSectionId::Tbss.output_section_id();
    pub(crate) const BSS: OutputSectionId = RegularSectionId::Bss.output_section_id();
    pub(crate) const SDATA: OutputSectionId = RegularSectionId::Sdata.output_section_id();
    pub(crate) const SBSS: OutputSectionId = RegularSectionId::Sbss.output_section_id();
    pub(crate) const COMMENT: OutputSectionId = RegularSectionId::Comment.output_section_id();
    pub(crate) const GCC_EXCEPT_TABLE: OutputSectionId =
        RegularSectionId::GccExceptTable.output_section_id();
    pub(crate) const NOTE_ABI_TAG: OutputSectionId =
        RegularSectionId::NoteAbiTag.output_section_id();
    pub(crate) const DATA_REL_RO: OutputSectionId = RegularSectionId::DataRelRo.output_section_id();
    pub(crate) const TOC: OutputSectionId = RegularSectionId::Toc.output_section_id();
    pub(crate) const PARTIAL_LINKING_SINGLETONS: OutputSectionId =
        RegularSectionId::PartialLinkingSingletons.output_section_id();
}

#[derive(derive_more::Debug)]
pub(crate) struct File<'data, C: ElfClass> {
    pub(crate) arch: Architecture,
    #[debug(skip)]
    pub(crate) data: &'data [u8],

    #[debug(skip)]
    pub(crate) sections: SectionTable<'data, C>,

    /// This may be symtab or dynsym depending on the file type.
    #[debug(skip)]
    pub(crate) symbols: SymbolTable<'data, C>,

    #[debug(skip)]
    pub(crate) versym: &'data [Versym],

    /// An iterator over the version definitions and the corresponding linked string table index.
    pub(crate) verdef: Option<(VerdefIterator<'data, C>, object::SectionIndex)>,

    /// Number of verdef versions according to `sh_info` of `.gnu._version_d` section.
    pub(crate) verdefnum: u32,

    /// An iterator over the version references and the corresponding linked string table index.
    pub(crate) verneed: Option<(VerneedIterator<'data, C>, object::SectionIndex)>,

    /// e_flags from the header.
    pub(crate) eflags: object::elf::FileFlags,

    pub(crate) dynamic_tag_values: Option<DynamicTagValues<'data>>,

    /// There won't be any SHT_GROUP sections outside of this range. This is here as an
    /// optimisation to avoid rescanning more sections than necessary.
    group_sections: std::ops::Range<usize>,
}

#[derive(Clone, Copy)]
pub(crate) struct ElfRela<C: ElfClass> {
    raw: Rela<C>,
}

impl<C: ElfClass> ElfRela<C> {
    pub(crate) fn new(raw: Rela<C>) -> Self {
        Self { raw }
    }
}

impl<C: ElfClass> Relocation for ElfRela<C> {
    type Sequence<'data> = RelaSequence<'data, C>;
    type Platform = Elf<C>;

    fn symbol(&self) -> Option<object::SymbolIndex> {
        object::read::elf::Rela::symbol(&self.raw, LittleEndian, false)
    }

    fn raw_type(&self) -> object::elf::RelocationType {
        object::read::elf::Rela::r_type(&self.raw, LittleEndian, false)
    }

    fn offset(&self) -> u64 {
        object::read::elf::Rela::r_offset(&self.raw, LittleEndian).into()
    }

    fn addend_at_offset<A: Arch<Platform = Self::Platform>>(
        &self,
        _section_bytes: &[u8],
        _offset: u64,
    ) -> Result<i64> {
        Ok(object::read::elf::Rela::r_addend(&self.raw, LittleEndian).into())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ElfCrel<C: ElfClass> {
    raw: Crel,
    class: PhantomData<C>,
}

impl<C: ElfClass> ElfCrel<C> {
    pub(crate) fn new(raw: Crel) -> Self {
        Self {
            raw,
            class: PhantomData,
        }
    }
}

impl<C: ElfClass> Relocation for ElfCrel<C> {
    type Sequence<'data> = Vec<Self>;
    type Platform = Elf<C>;

    fn symbol(&self) -> Option<object::SymbolIndex> {
        object::read::elf::Crel::symbol(&self.raw)
    }

    fn raw_type(&self) -> object::elf::RelocationType {
        self.raw.r_type
    }

    fn offset(&self) -> u64 {
        self.raw.r_offset
    }

    fn addend_at_offset<A: Arch<Platform = Self::Platform>>(
        &self,
        _section_bytes: &[u8],
        _offset: u64,
    ) -> Result<i64> {
        Ok(self.raw.r_addend)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ElfRel<C: ElfClass> {
    raw: Rel<C>,
}

impl<C: ElfClass> ElfRel<C> {
    pub(crate) fn new(raw: Rel<C>) -> Self {
        Self { raw }
    }
}

impl<C: ElfClass> Relocation for ElfRel<C> {
    type Sequence<'data> = RelSequence<'data, C>;
    type Platform = Elf<C>;

    fn symbol(&self) -> Option<object::SymbolIndex> {
        object::read::elf::Rel::symbol(&self.raw, LittleEndian)
    }

    fn raw_type(&self) -> object::elf::RelocationType {
        object::read::elf::Rel::r_type(&self.raw, LittleEndian)
    }

    fn offset(&self) -> u64 {
        object::read::elf::Rel::r_offset(&self.raw, LittleEndian).into()
    }

    fn addend_at_offset<A: Arch<Platform = Self::Platform>>(
        &self,
        section_bytes: &[u8],
        offset: u64,
    ) -> Result<i64> {
        let rel_info = A::relocation_from_raw(self.raw_type())?;
        read_implicit_addend(section_bytes, offset as usize, rel_info.size)
    }
}

pub(crate) fn read_implicit_addend(
    section_bytes: &[u8],
    offset: usize,
    size: RelocationSize,
) -> Result<i64> {
    let RelocationSize::ByteSize(rel_size) = size else {
        return Ok(0);
    };
    if rel_size == 0 {
        return Ok(0);
    }
    let Some(bytes) = offset
        .checked_add(usize::from(rel_size))
        .and_then(|end| section_bytes.get(offset..end))
    else {
        return Ok(0);
    };
    match rel_size {
        1 => Ok(i64::from(i8::from_le_bytes(bytes.try_into().unwrap()))),
        2 => Ok(i64::from(i16::from_le_bytes(bytes.try_into().unwrap()))),
        4 => Ok(i64::from(i32::from_le_bytes(bytes.try_into().unwrap()))),
        8 => Ok(i64::from_le_bytes(bytes.try_into().unwrap())),
        _ => bail!("Unsupported REL relocation size {rel_size}"),
    }
}

impl platform::RelocationKindInfo for RelocationKindInfo {
    fn thunkable(&self) -> bool {
        self.thunkable
    }
}

/// A list of relocations that supports iteration.
#[derive(Clone)]
pub(crate) enum RelocationList<'data, C: ElfClass> {
    Rel(&'data [Rel<C>]),
    Rela(&'data [Rela<C>]),
    Crel(CrelIterator<'data>),
}

impl<C: ElfClass> RelocationList<'_, C> {
    pub(crate) fn for_each<A: Arch<Platform = Elf<C>>>(
        self,
        section_bytes: &[u8],
        mut process: impl FnMut(ElfCrel<C>) -> Result<RelocationModifier>,
    ) -> Result {
        let mut modifier = RelocationModifier::Normal;

        let mut visit = {
            #[inline(always)]
            |relocation: ElfCrel<C>| {
                if modifier == RelocationModifier::SkipNextRelocation {
                    modifier = RelocationModifier::Normal;
                } else {
                    modifier = process(relocation)?;
                }
                Ok(())
            }
        };

        match self {
            Self::Rela(relocations) => relocations
                .iter()
                .try_for_each(|raw| visit(ElfCrel::new(Crel::from_rela(raw, LittleEndian, false)))),
            Self::Crel(mut relocations) => {
                relocations.try_for_each(|raw| visit(ElfCrel::new(raw?)))
            }
            Self::Rel(relocations) => relocations.iter().try_for_each(|raw| {
                let mut crel = Crel::from_rel(raw, LittleEndian);
                let rel_info = A::relocation_from_raw(crel.r_type)?;
                crel.r_addend =
                    read_implicit_addend(section_bytes, crel.r_offset as usize, rel_info.size)?;
                visit(ElfCrel::new(crel))
            }),
        }
    }
}

impl<'data, C: ElfClass> platform::RelocationList<'data> for RelocationList<'data, C> {
    fn num_relocations(&self) -> usize {
        match self {
            RelocationList::Rela(rela) => rela.len(),
            RelocationList::Crel(crel) => crel.len(),
            RelocationList::Rel(rel) => rel.len(),
        }
    }
}

/// Returns `relocations` in offset order, preserving the order of those at the same offset. Most
/// inputs are ordered already, in which case we don't allocate, but that isn't required. e.g.
/// partial links can reorder frame entries without reordering their relocations.
pub(crate) fn ordered_relocations<R: Relocation, I: Iterator<Item = R> + Clone>(
    relocations: I,
) -> itertools::Either<I, std::vec::IntoIter<R>> {
    if relocations.clone().is_sorted_by_key(|rel| rel.offset()) {
        itertools::Either::Left(relocations)
    } else {
        let mut relocations: Vec<_> = relocations.collect();
        relocations.sort_by_key(Relocation::offset);
        itertools::Either::Right(relocations.into_iter())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RelaSequence<'data, C: ElfClass>(&'data [Rela<C>]);

impl<'data, C: ElfClass> RelocationSequence<'data> for RelaSequence<'data, C> {
    type Rel = ElfRela<C>;

    fn rel_iter(&self) -> impl Iterator<Item = ElfRela<C>> {
        self.0.iter().copied().map(|raw| ElfRela { raw })
    }

    fn subsequence(&self, range: Range<usize>) -> Self {
        Self(&self.0[range])
    }

    fn num_relocations(&self) -> usize {
        self.0.len()
    }
}

impl<'data, C: ElfClass> RelocationSequence<'data> for Vec<ElfCrel<C>> {
    type Rel = ElfCrel<C>;

    fn rel_iter(&self) -> impl Iterator<Item = ElfCrel<C>> {
        self.clone().into_iter()
    }

    fn subsequence(&self, range: Range<usize>) -> Self {
        self[range].to_vec()
    }

    fn num_relocations(&self) -> usize {
        self.len()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RelSequence<'data, C: ElfClass>(&'data [Rel<C>]);

impl<'data, C: ElfClass> RelocationSequence<'data> for RelSequence<'data, C> {
    type Rel = ElfRel<C>;

    fn rel_iter(&self) -> impl Iterator<Item = ElfRel<C>> {
        self.0.iter().copied().map(|raw| ElfRel { raw })
    }

    fn subsequence(&self, range: Range<usize>) -> Self {
        Self(&self.0[range])
    }

    fn num_relocations(&self) -> usize {
        self.0.len()
    }
}

// Not needing Drop opens the option of storing this type in an arena that doesn't support dropping
// its contents.
const _: () = assert!(!core::mem::needs_drop::<File32>());
const _: () = assert!(!core::mem::needs_drop::<File64>());

/// Returns the name to use when writing a symbol into .symtab's string table.
/// Unlike .dynsym (which encodes version info separately in .gnu.version), .symtab has no
/// .gnu.version section, so version suffixes must be embedded in the name itself
/// (e.g. `foo@VER_1.0`, `bar@@VER_1.0`, `remain_unversioned@`), matching GNU ld behaviour.
pub(crate) fn symtab_name_for_strtab(raw_name: &[u8]) -> &[u8] {
    raw_name
}

#[derive(Default)]
pub(crate) struct SymbolTableSizes {
    pub(crate) locals: usize,
    pub(crate) globals: usize,
    pub(crate) strings: usize,
}

impl SymbolTableSizes {
    pub(crate) fn add_symbol(&mut self, name: &[u8], local: bool) {
        if local {
            self.locals += 1;
        } else {
            self.globals += 1;
        }

        self.strings += symtab_name_for_strtab(name).len() + 1;
    }

    pub(crate) fn add_got_plt_symbols(&mut self, name_len: usize, needs_plt: bool) {
        let count = 1 + usize::from(needs_plt);
        let name_len = name_len + 4; // "$got" or "$plt" suffix
        self.locals += count;
        self.strings += count * (name_len + 1);
    }

    fn allocate<C: ElfClass>(&self, common: &mut CommonGroupState<Elf<C>>) {
        common.allocate(
            part_id::SYMTAB_LOCAL,
            self.locals as u64 * C::SYMTAB_ENTRY_SIZE,
        );
        common.allocate(
            part_id::SYMTAB_GLOBAL,
            self.globals as u64 * C::SYMTAB_ENTRY_SIZE,
        );
        common.allocate(part_id::STRTAB, self.strings as u64);
    }
}

/// Fields that keep same-named input sections from being combined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ElfSectionIdentity {
    exclude: bool,
    relocation_target_excluded: bool,
}

impl ElfSectionIdentity {
    pub(crate) const NONE: Self = Self {
        exclude: false,
        relocation_target_excluded: false,
    };

    const fn from_exclude_flag(exclude: bool) -> Self {
        Self {
            exclude,
            relocation_target_excluded: false,
        }
    }

    fn with_relocation_target(mut self, excluded: bool) -> Self {
        self.relocation_target_excluded = excluded;
        self
    }

    /// Identity of the section this relocation section's `sh_info` should select.
    pub(crate) const fn relocation_target(self) -> Self {
        Self {
            exclude: self.relocation_target_excluded,
            relocation_target_excluded: false,
        }
    }
}

impl<C: ElfClass> platform::Platform for Elf<C> {
    const NUM_SINGLE_PART_SECTIONS: u32 = ELF_NUM_SINGLE_PART_SECTIONS;
    const NUM_BUILT_IN_REGULAR_SECTIONS: usize = ELF_NUM_BUILT_IN_REGULAR_SECTIONS;
    const SUPPORTS_LINKER_SCRIPTS: bool = true;

    const TEXT_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::TEXT);
    const DATA_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::DATA);
    const BSS_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::BSS);
    const RODATA_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::RODATA);
    const TDATA_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::TDATA);
    const TBSS_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::TBSS);
    const STRTAB_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::STRTAB);
    const SYMTAB_GLOBAL_SECTION_ID: Option<OutputSectionId> =
        Some(output_section_id::SYMTAB_GLOBAL);
    const GOT_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::GOT);
    const SYMTAB_LOCAL_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::SYMTAB_LOCAL);
    const SYMTAB_SHNDX_LOCAL_SECTION_ID: Option<OutputSectionId> =
        Some(output_section_id::SYMTAB_SHNDX_LOCAL);
    const SYMTAB_SHNDX_GLOBAL_SECTION_ID: Option<OutputSectionId> =
        Some(output_section_id::SYMTAB_SHNDX_GLOBAL);
    const GDB_INDEX_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::GDB_INDEX);
    const DYNSTR_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::DYNSTR);
    const DYNSYM_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::DYNSYM);
    const EH_FRAME_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::EH_FRAME);
    const NOTE_GNU_PROPERTY_SECTION_ID: Option<OutputSectionId> =
        Some(output_section_id::NOTE_GNU_PROPERTY);
    const RISCV_ATTRIBUTES_SECTION_ID: Option<OutputSectionId> =
        Some(output_section_id::RISCV_ATTRIBUTES);
    const GNU_VERSION_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::GNU_VERSION);
    const COMMENT_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::COMMENT);
    const INTERP_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::INTERP);
    const SFRAME_SECTION_ID: Option<OutputSectionId> = Some(output_section_id::SFRAME);
    const RELRO_PADDING_SECTION_ID: Option<OutputSectionId> =
        Some(output_section_id::RELRO_PADDING);
    const PARTIAL_SINGLETONS_ID: Option<OutputSectionId> =
        Some(output_section_id::PARTIAL_LINKING_SINGLETONS);

    const CUSTOM_PHDR_EXCLUDED_SECTION_IDS: &'static [OutputSectionId] = &[
        output_section_id::PROGRAM_HEADERS,
        output_section_id::SECTION_HEADERS,
    ];

    /// The `.init` section `crti.o` contains the start of a function and `crtn.o` contains the end
    /// of that function. If `.init` has say alignment = 4 and we add padding after it to bring it
    /// up to a multiple of 4 bytes, then we'll break the function, since the padding bytes won't be
    /// valid instructions. Same thing applies to `.fini`.
    const PACKED_SECTION_IDS: &'static [OutputSectionId] =
        &[output_section_id::INIT, output_section_id::FINI];

    const VERIFY_IGNORE_ALIGNMENT_SECTION_IDS: &'static [OutputSectionId] = &[
        output_section_id::GNU_HASH,
        output_section_id::EH_FRAME,
        output_section_id::GNU_VERSION_D,
        output_section_id::STRTAB,
    ];

    const VERIFY_IGNORE_SECTION_IDS: &'static [OutputSectionId] = &[
        output_section_id::RELA_PLT,
        output_section_id::REL_PLT,
        output_section_id::EH_FRAME_HDR,
        output_section_id::RELA_DYN_GENERAL,
        output_section_id::RELA_DYN_RELATIVE,
        output_section_id::REL_DYN_GENERAL,
        output_section_id::REL_DYN_RELATIVE,
        output_section_id::RELR_DYN,
        output_section_id::GNU_VERSION,
        output_section_id::GNU_HASH,
        output_section_id::DYNAMIC,
        output_section_id::INTERP,
        crate::output_section_id::FILE_HEADER,
        output_section_id::PROGRAM_HEADERS,
        output_section_id::SECTION_HEADERS,
        output_section_id::SHSTRTAB,
    ];

    const HAS_NULL_SYMBOL_ENTRY: bool = true;

    type File<'data> = File<'data, C>;
    type FileFlags = object::elf::FileFlags;
    type SymtabEntry = SymtabEntry<C>;
    type PlatformSpecificSymbol = core::convert::Infallible;
    type SectionHeader = SectionHeader<C>;
    type SectionFlags = SectionFlags;
    type SectionAttributes = SectionAttributes<C>;
    type SectionType = SectionType;
    type SegmentType = SegmentType;
    type ProgramSegmentDef = ProgramSegmentDef;
    type BuiltInSectionDetails = BuiltInSectionDetails<C>;
    type RelocationSections = RelocationSections;
    type DynamicEntry = DynamicEntry<C>;
    type DynamicSymbolDefinitionExt = DynamicSymbolDefinitionExt;
    type RelocationInfo = object::elf::RelocationType;
    type RelocationKindInfo = RelocationKindInfo;
    type FinaliseSizesExt<'data> = LayoutExt;
    type LayoutMetadata = ();
    type AddressLayoutExt = ();
    type LayoutExt<'data> = LayoutExt;
    type SymbolVersionIndex = Versym;
    type NonAddressableCounts = NonAddressableCounts;
    type NonAddressableIndexes = NonAddressableIndexes;
    type EpilogueLayoutExt = EpilogueLayoutExt;
    type GroupLayoutExt = GroupLayoutExt;
    type CommonGroupStateExt = CommonGroupStateExt;
    type StubLibraryLayoutStateExt = ();
    type StubLibraryLayoutExt = ();
    type PreludeLayoutStateExt = PreludeLayoutStateExt;
    type PreludeLayoutExt = PreludeLayoutExt;
    type ArchIdentifier = object::elf::Machine;
    type SectionIterator<'a> = core::slice::Iter<'a, SectionHeader<C>>;
    type DynamicTagValues<'data> = crate::elf::DynamicTagValues<'data>;
    type RelocationList<'data> = RelocationList<'data, C>;
    type VersionNames<'data> = VersionNames<'data>;
    type RawSymbolName<'data> = RawSymbolName<'data>;
    type VerneedTable<'data> = VerneedTable<'data>;
    type ObjectLayoutStateExt<'data> = ObjectLayoutStateExt<'data, C>;
    type DynamicLayoutStateExt<'data> = DynamicLayoutStateExt<'data, C>;
    type DynamicLayoutExt<'data> = DynamicLayoutExt<'data, C>;
    type LayoutResourcesExt<'data> = LayoutResourcesExt<'data>;
    type Args = ElfArgs;
    type ResolutionExt = ResolutionExt;
    type SymtabShndxEntry = SymtabShndxEntry;
    type ResolvedObjectExt<'data> = ResolvedObjectExt<'data>;
    type SectionIdentityExt = ElfSectionIdentity;
    type GcUnit = SectionGcUnit;

    fn validate_layout(layout: &layout::Layout<Self>) -> Result {
        if layout.segment_layouts.tls_layout.is_some() {
            validate_tls_layout(layout)?;
        }
        if !layout.output_order.has_custom_phdrs() {
            validate_relro_layout(layout)?;
        }
        check_segment_permissions(layout)
    }

    fn write_output_file<'data, A: Arch<Platform = Self>, F: FileSystem>(
        output: &crate::file_writer::Output<F>,
        layout: &layout::Layout<'data, Self>,
    ) -> Result<F::Output> {
        if layout.has_textrel {
            let args = layout.args();
            match args.text_relocation_mode {
                TextRelocationMode::Ignore => {}
                TextRelocationMode::Warn => {
                    args.warning("output contains dynamic relocations in read-only sections");
                }
                TextRelocationMode::Error => {
                    bail!("output contains dynamic relocations in read-only sections (-z text)");
                }
            }
        }
        output.write(layout, elf_writer::write::<C, A>)
    }

    fn maybe_compress_debug_sections<'data, A: Arch<Platform = Self>>(
        layout: &mut layout::Layout<'data, Self>,
    ) -> Result {
        crate::compression::maybe_compress_debug_sections_elf::<C, A>(layout)
    }

    fn maybe_only_keep_debug<'data, A: Arch<Platform = Self>>(
        layout: &mut layout::Layout<'data, Self>,
    ) -> Result {
        crate::only_keep_debug::maybe_only_keep_debug_elf::<C>(layout)
    }

    fn maybe_init_lto<'data>(
        args: &'data Self::Args,
        linker_plugin_arena: &'data colosseum::sync::Arena<crate::linker_plugins::LoadedPlugin>,
        herd: &'data bumpalo_herd::Herd,
    ) -> Result<Option<crate::lto::LtoBackend<'data>>> {
        crate::lto::LtoBackend::from_args::<C>(args, linker_plugin_arena, herd)
    }

    fn lto_all_symbols_read<'data, F: FileSystem>(
        plugin: &mut crate::lto::LtoBackend<'data>,
        symbol_db: &mut SymbolDb<'data, Self>,
        resolver: &mut crate::resolution::Resolver<'data, Self>,
        file_loader: &mut crate::input_data::FileLoader<'data, F>,
        per_symbol_flags: &mut crate::value_flags::PerSymbolFlags,
        output_sections: &mut OutputSections<'data, Self>,
        layout_rules_builder: &mut crate::layout_rules::LayoutRulesBuilder<'data>,
    ) -> Result {
        plugin.all_symbols_read(
            symbol_db,
            resolver,
            file_loader,
            per_symbol_flags,
            output_sections,
            layout_rules_builder,
        )
    }

    fn resolve_lto_symbols<'data, 'scope>(
        obj: &crate::lto::LtoInput<'data>,
        resources: &'scope crate::resolution::ResolutionResources<'data, 'scope, Self>,
        definitions_out: &mut [SymbolId],
        scope: &Scope<'scope>,
    ) -> Result {
        crate::lto::resolve_lto_symbols(obj, resources, definitions_out, scope)
    }

    fn apply_force_keep_sections(keep_sections: &mut OutputSectionMap<bool>, args: &ElfArgs) {
        // Some of these sections aren't really empty, but we just haven't allocated space for them
        // yet. e.g. we don't allocate space for section headers until we know which sections we're
        // keeping, which by inherently needs to be after this method is called.
        const FORCE_KEEP_SECTIONS: &[OutputSectionId] = &[
            crate::output_section_id::FILE_HEADER,
            output_section_id::PROGRAM_HEADERS,
            output_section_id::SECTION_HEADERS,
            output_section_id::SHSTRTAB,
        ];

        for section_id in FORCE_KEEP_SECTIONS {
            *keep_sections.get_mut(*section_id) = true;
        }

        // Keep .relro_padding unless relro is disabled.
        if args.relro {
            *keep_sections.get_mut(output_section_id::RELRO_PADDING) = true;
        }
    }

    fn is_zero_sized_section_content(section_id: OutputSectionId) -> bool {
        // We always consider empty sections as content except for sframe sections.
        section_id != output_section_id::SFRAME
    }

    fn built_in_section_details() -> &'static [Self::BuiltInSectionDetails] {
        &Self::SECTION_DEFINITIONS
    }

    fn section_attributes(
        header: &Self::SectionHeader,
        alignment: Alignment,
    ) -> Self::SectionAttributes {
        SectionAttributes {
            flags: header.sh_flags(LittleEndian),
            ty: header.sh_type(LittleEndian),
            entsize: header.sh_entsize(LittleEndian).into(),
            alignment,
            has_input_sections: true,
            overrides: Default::default(),
            class: PhantomData,
        }
    }

    fn validate_sizes(mem_sizes: &OutputSectionPartMap<u64>) -> Result {
        if mem_sizes.get(part_id::GNU_VERSION) > 0 {
            let num_dynamic_symbols = mem_sizes.get(part_id::DYNSYM) / C::SYMTAB_ENTRY_SIZE;
            let num_versym = mem_sizes.get(part_id::GNU_VERSION) / size_of::<Versym>() as u64;
            if num_versym != num_dynamic_symbols {
                bail!(
                    "Object has {num_dynamic_symbols} dynamic symbols, but \
                         has {num_versym} versym entries"
                );
            }
        }

        Ok(())
    }

    fn finalise_group_layout(memory_offsets: &OutputSectionPartMap<u64>) -> Self::GroupLayoutExt {
        GroupLayoutExt {
            eh_frame_start_address: memory_offsets.get(part_id::EH_FRAME),
        }
    }

    fn frame_data_base_address(memory_offsets: &OutputSectionPartMap<u64>) -> u64 {
        // References to symbols defined in .eh_frame are a bit weird, since it's a section where
        // we're GCing stuff, but crtbegin.o and crtend.o use them in order to find the start and
        // end of the whole .eh_frame section.
        memory_offsets.get(part_id::EH_FRAME)
    }

    fn post_gc<'data>(
        groups: &mut [layout::GroupState<Elf<C>>],
        symbol_db: &SymbolDb<'data, Elf<C>>,
    ) -> Result {
        tracing::debug!(target: "metrics", total = groups
            .iter()
            .map(|g| g.common.format_specific.exception_frame_count)
            .sum::<usize>(), "exception frames");

        tracing::debug!(target: "metrics", section = "`.eh_frame`", relocations = groups
            .iter()
            .map(|g| g.common.format_specific.exception_frame_relocations)
            .sum::<usize>(), "resolved relocations");

        if symbol_db.args.is_relr_enabled() {
            load_glibc_abi_dt_relr_version(groups, symbol_db)?;
        }

        if symbol_db.args.is_plt_marking_enabled() && symbol_db.output_kind.needs_dynamic() {
            add_glibc_mark_plt_version_requirement(groups, symbol_db)?;
        }

        Ok(())
    }

    fn icf_sections<'data, A: Arch<Platform = Self>>(
        groups: &mut [layout::GroupState<'data, Self>],
        symbol_db: &SymbolDb<'data, Self>,
        per_symbol_flags: &crate::value_flags::PerSymbolFlags,
        output_sections: &OutputSections<'data, Self>,
        merged_strings: &OutputSectionMap<crate::string_merging::MergedStringsSection<'data>>,
        thunk_layout_builder: Option<&crate::thunks::ThunkLayoutBuilder>,
    ) -> Result<bool> {
        crate::icf::icf_sections_elf::<C, A>(
            groups,
            symbol_db,
            per_symbol_flags,
            output_sections,
            merged_strings,
            thunk_layout_builder,
        )
    }

    fn activate_dynamic<'data>(
        state: &mut layout::DynamicLayoutState<'data, Self>,
        common: &mut CommonGroupState<'data, Self>,
    ) {
        common.allocate(part_id::DYNAMIC, C::DYNAMIC_ENTRY_SIZE);

        common.allocate(part_id::DYNSTR, state.lib_name.len() as u64 + 1);

        state.format_specific.symbol_versions_needed = vec![false; state.object.verdefnum as usize];
    }

    fn pre_finalise_sizes_prelude<'scope, 'data, A: Arch<Platform = Self>>(
        prelude: &mut layout::PreludeLayoutState<'data, Self>,
        common: &mut layout::CommonGroupState<'data, Self>,
        resources: &layout::GraphResources<'data, 'scope, Self>,
    ) {
        if resources
            .layout_resources_ext
            .uses_tlsld
            .load(atomic::Ordering::Relaxed)
        {
            // Allocate space for a TLS module number and offset for use with TLSLD relocations.
            common.allocate(part_id::GOT, C::GOT_ENTRY_SIZE * 2);
            prelude.format_specific.needs_tlsld_got_entry = true;
            // For shared objects, we'll need to use a DTPMOD relocation to fill in the TLS module
            // number.
            if !resources.symbol_db.output_kind.is_executable() {
                common.allocate(
                    A::dyn_rel_general_part_id(),
                    relocation_entry_size::<C, A>(),
                );
            }
        }
    }

    fn finalise_sizes_dynamic<'data, A: Arch<Platform = Self>>(
        object: &mut layout::DynamicLayoutState<'data, Self>,
        common: &mut layout::CommonGroupState<'data, Self>,
    ) -> Result {
        allocate_for_copy_relocations::<C, A>(object, common)
    }

    fn finalise_object_sizes<'data>(
        object: &mut layout::ObjectLayoutState<'data, Elf<C>>,
        common: &mut layout::CommonGroupState<'data, Elf<C>>,
    ) {
        common.allocate(part_id::EH_FRAME, object.format_specific.eh_frame_size);
    }

    fn finalise_object_layout<'data>(
        object: &layout::ObjectLayoutState<'data, Elf<C>>,
        memory_offsets: &mut OutputSectionPartMap<u64>,
    ) {
        memory_offsets.increment(part_id::EH_FRAME, object.format_specific.eh_frame_size);
    }

    fn file_thunk_config<'data>(file: &File<'data, C>) -> Option<ThunkConfig> {
        thunk_config_for_object(file)
    }

    fn finalise_layout_dynamic<'data>(
        state: &mut layout::DynamicLayoutState<'data, Self>,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resources: &layout::FinaliseLayoutResources<'_, 'data, Self>,
        resolutions_out: &mut layout::ResolutionWriter<Self>,
    ) -> Result<Option<Self::DynamicLayoutExt<'data>>> {
        let mut is_last_verneed = false;

        if let Some(v) = &state.format_specific.verneed_info
            && v.version_count > 0
        {
            memory_offsets.increment(part_id::GNU_VERSION_R, version_need_size(v.version_count));

            let version_r_layout = resources
                .section_layouts
                .get(output_section_id::GNU_VERSION_R);

            is_last_verneed = memory_offsets.get(part_id::GNU_VERSION_R)
                == version_r_layout.mem_offset + version_r_layout.mem_size;
        }

        let version_mapping = compute_version_mapping(
            &state.format_specific.symbol_versions_needed,
            state.format_specific.non_addressable_indexes,
        );

        let copy_relocation_symbols = state
            .format_specific
            .copy_relocations
            .values()
            .map(|info| info.symbol_id)
            // We'll write the copy relocations in this order, so we need to sort it to ensure
            // deterministic output.
            .sorted()
            .collect_vec();

        let copy_relocation_addresses =
            assign_copy_relocation_addresses(state, &copy_relocation_symbols, memory_offsets)?;

        for (local_symbol, &flags) in state.object.symbols_iter().zip(
            resources
                .per_symbol_flags
                .raw_range(state.symbol_id_range()),
        ) {
            let flags = flags.get();

            if !flags.has_resolution() {
                resolutions_out.write(None)?;
                continue;
            }

            let (address, dynamic_symbol_index) = match imported_symbol_kind(flags, true) {
                ImportedSymbolKind::CopyRelocation => {
                    let address = *copy_relocation_addresses
                        .get(&local_symbol.value())
                        .context("Internal error: Missing copy relocation address")?;
                    (address, None)
                }
                ImportedSymbolKind::CanonicalPlt => (0, None),
                ImportedSymbolKind::Undefined => {
                    let symbol_index =
                        Self::take_dynsym_index(memory_offsets, resources.section_layouts)?;
                    let index = NonZeroU32::new(symbol_index)
                        .context("Tried to create dynamic symbol index 0")?;
                    (0, Some(index))
                }
            };

            let resolution = Self::create_resolution(
                flags,
                address,
                dynamic_symbol_index,
                memory_offsets,
                resources.symbol_db.args,
                resources.symbol_db.output_kind,
                false,
            );

            resolutions_out.write(Some(resolution))?;
        }

        Ok(Some(DynamicLayoutExt {
            version_mapping,
            verneed_info: core::mem::take(&mut state.format_specific.verneed_info),
            is_last_verneed,
            copy_relocation_symbols,
        }))
    }

    fn compute_object_addresses<'data>(
        object: &layout::ObjectLayoutState<'data, Elf<C>>,
        memory_offsets: &mut OutputSectionPartMap<u64>,
    ) {
        // Note, this is currently identical to finalise_object_layout above. The two functions are
        // however called separately and they might become different at some point.
        memory_offsets.increment(part_id::EH_FRAME, object.format_specific.eh_frame_size);
    }

    fn layout_resources_ext<'data>(
        groups: &[crate::grouping::Group<'data, Self>],
    ) -> LayoutResourcesExt<'data> {
        LayoutResourcesExt {
            sonames: Sonames::new(groups),
            uses_tlsld: AtomicBool::new(false),
        }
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

    const NEEDS_START_STOP_SECTION_GC: bool = true;

    fn gc_unit_for_section(section_index: object::SectionIndex) -> Self::GcUnit {
        SectionGcUnit::new(section_index)
    }

    fn activate_object_gc<'data, 'scope, A: Arch<Platform = Self>>(
        object: &mut layout::ObjectLayoutState<'data, Self>,
        common: &mut layout::CommonGroupState<'data, Self>,
        resources: &'scope layout::GraphResources<'data, 'scope, Self>,
        queue: &mut layout::LocalWorkQueue<Self>,
        scope: &Scope<'scope>,
    ) -> Result {
        object.activate_section_gc::<A>(common, resources, queue, scope)
    }

    fn load_gc_unit<'data, 'scope, A: Arch<Platform = Self>>(
        object: &mut layout::ObjectLayoutState<'data, Self>,
        common: &mut layout::CommonGroupState<'data, Self>,
        resources: &'scope layout::GraphResources<'data, 'scope, Self>,
        queue: &mut layout::LocalWorkQueue<Self>,
        unit: Self::GcUnit,
        scope: &Scope<'scope>,
    ) -> Result {
        object.handle_section_load_request::<A>(
            common,
            resources,
            queue,
            unit.section_index(),
            scope,
        )
    }

    fn analyze_unloaded_text_section<'data>(
        object: &mut crate::resolution::ResolvedObject<'data, Self>,
        section_index: object::SectionIndex,
        args: &Self::Args,
    ) -> Result<u64> {
        if args.fix_cortex_a53_843419
            && !args.should_output_partial_object
            && args.architecture() == Architecture::AArch64
        {
            let header = object.common.object.section(section_index)?;
            let bytes = object.common.object.section_data_cow(header)?;
            let alignment = object.common.object.section_alignment(header)?;
            if let Some(info) = erratum_section_info(&bytes, alignment)? {
                let padding = info.maximal_padding as u64;
                object
                    .format_specific
                    .erratum_sections
                    .insert(section_index.into(), info);
                return Ok(padding);
            }
        }
        Ok(0)
    }

    fn analyze_text_section<'data, A: Arch<Platform = Self>>(
        state: &mut layout::ObjectLayoutState<'data, Self>,
        section_index: object::SectionIndex,
        _args: &Self::Args,
        section: &mut layout::Section,
    ) -> Result {
        let section_id: InputSectionIndex = section_index.into();
        if let Some(info) = state.format_specific.erratum_sections.remove(&section_id) {
            tracing::trace!(info.maximal_padding, section = %state.object.section_display_name(section_index));
            section.size += info.maximal_padding as u64;
            state.erratum_sections.insert(section_index.0, info);
        }
        Ok(())
    }

    fn load_object_section_relocations<'data, 'scope, A: Arch<Platform = Self>>(
        state: &mut layout::ObjectLayoutState<'data, Self>,
        common: &mut layout::CommonGroupState<'data, Self>,
        queue: &mut layout::LocalWorkQueue<Self>,
        resources: &'scope layout::GraphResources<'data, '_, Self>,
        _section: layout::Section,
        section_index: object::SectionIndex,
        scope: &Scope<'scope>,
    ) -> Result {
        if resources.symbol_db.args.should_output_partial_object() {
            let header = state.object.section(section_index)?;
            if header.sh_type(LittleEndian) == object::elf::SHT_CREL {
                bail!("CREL with partial linking isn't yet supported: {state}");
            }
            let keep_referenced_locals = !resources.symbol_db.args.discard_none();
            let gc_sections = resources.symbol_db.args.should_gc_sections();

            let mut process_symbol = |s: object::SymbolIndex| -> Result {
                let local_symbol_id = state.symbol_id_range.input_to_id(s);

                // relocation ref to local sym in a section that is discarded like copy
                // of COMDAT, typically an FDE in `.eh_frame` for a fn whose group was
                // discarded. Such a symbol has no output address, so we mustn't request
                // it or flag it for writing to the symbol table. The relocation is
                // written against symbol 0 instead.
                let symbol = state.object.symbol(s)?;
                if platform::Symbol::is_local(symbol)
                    && let Some(symbol_section) = state.object.symbol_section(symbol, s)?
                    && matches!(state.sections[symbol_section.0], SectionSlot::Discard)
                {
                    return Ok(());
                }

                // Request the definition so that its section gets
                // loaded. We only need the symbol's value, so we deliberately don't
                // reuse `note_relocation_symbol_reference`, which would also account
                // for GOT / PLT entries that a relocatable object doesn't have.
                //
                // This must come before we flag `local_symbol_id` .
                if gc_sections {
                    let symbol_id = resources.symbol_db.definition(local_symbol_id);
                    let previous_flags = resources
                        .per_symbol_flags
                        .get_atomic(symbol_id)
                        .fetch_or(ValueFlags::DIRECT);
                    if !previous_flags.has_resolution() {
                        queue.send_symbol_request::<A>(symbol_id, resources, scope);
                    }
                }

                if keep_referenced_locals {
                    resources
                        .per_symbol_flags
                        .get_atomic(local_symbol_id)
                        .fetch_or(ValueFlags::DIRECT);
                }
                Ok(())
            };

            if keep_referenced_locals || gc_sections {
                match state.relocations(section_index)? {
                    RelocationList::Rela(relocations) => {
                        for raw in relocations {
                            if let Some(s) = ElfRela::<C>::new(*raw).symbol() {
                                process_symbol(s)?;
                            }
                        }
                    }
                    RelocationList::Rel(relocations) => {
                        for raw in relocations {
                            if let Some(s) = ElfRel::<C>::new(*raw).symbol() {
                                process_symbol(s)?;
                            }
                        }
                    }
                    RelocationList::Crel(_) => {
                        bail!("CREL with partial linking isn't yet supported: {state}")
                    }
                }
            }
            return Ok(());
        }

        let needs_sorting = matches!(
            &state.sections[section_index.0],
            SectionSlot::Unloaded(section) | SectionSlot::MustLoad(section)
                if section.sort_kind.is_sorted()
        );
        let relocations_before = DynamicRelocationSizes::allocated::<C, A>(common);

        load_section_relocations::<C, A>(state, common, queue, resources, section_index, scope)?;

        let relocations =
            DynamicRelocationSizes::allocated::<C, A>(common).since(relocations_before);
        if needs_sorting {
            // Sorted sections and their dynamic relocations are written by the epilogue.
            relocations.deallocate::<C, A>(common);
            common
                .format_specific
                .sorted_section_relocations
                .add(relocations);
        } else {
            state.format_specific.record_dynamic_relocations(
                section_index.into(),
                relocations,
                resources.symbol_db.args,
            );
        }

        Ok(())
    }

    fn create_dynamic_symbol_definition<'data>(
        symbol_db: &SymbolDb<'data, Self>,
        symbol_id: SymbolId,
    ) -> Result<layout::DynamicSymbolDefinition<'data, Self>> {
        let symbol_name = symbol_db.symbol_name(symbol_id)?;
        let RawSymbolName {
            name,
            version_name,
            is_default,
        } = RawSymbolName::parse(symbol_name.bytes());

        let mut version = object::elf::VER_NDX_GLOBAL.into();
        if (symbol_db.version_script.version_count() > 0 || version_name.is_some())
            && let Some(v) = symbol_db
                .version_script
                .version_for_symbol(&UnversionedSymbolName::prehashed(name), version_name)?
        {
            version = v.versym(!is_default);
        }
        Ok(layout::DynamicSymbolDefinition {
            symbol_id,
            name,
            format_specific: DynamicSymbolDefinitionExt {
                hash: object::elf::gnu_hash(name),
                version,
            },
        })
    }

    fn validate_section<'data>(
        section_info: &SectionOutputInfo<Elf<C>>,
        section_flags: SectionFlags,
        section_layout: &OutputRecordLayout,
        merge_target: OutputSectionId,
        output_sections: &OutputSections<'data, Elf<C>>,
        section_id: OutputSectionId,
        should_load_headers: bool,
    ) -> Result {
        // TODO: Remove the NOTE exception. Non-alloc sections should be placed outside of program
        // segments. NOTE sections are sometimes alloc and sometimes not. Alloc NOTE sections should
        // be placed within a LOAD segment and within a NOTE segment. Non-alloc NOTE sections
        // shouldn't be in any segment.

        // The .riscv.attributes section is non-alloc but is expected to be put into a
        // RISCV_ATTRIBUTES segment.
        if [sht::NOTE, sht::RISCV_ATTRIBUTES].contains(&section_info.section_attributes.ty) {
        } else if !section_flags.is_alloc() {
            return Ok(());
        } else {
            // All segments should only cover sections that are allocated and have a non-zero
            // address.
            ensure!(
                section_layout.mem_offset != 0
                    || merge_target == crate::output_section_id::FILE_HEADER
                    || !should_load_headers,
                "Missing memory offset for section {} present in a program segment.",
                output_sections.section_debug(section_id),
            );
        }

        Ok(())
    }

    fn update_segment_keep_list(
        program_segments: &ProgramSegments<ProgramSegmentDef>,
        keep_segments: &mut [bool],
        args: &ElfArgs,
    ) {
        // If relro is disabled, then discard the relro segment.
        if !args.relro {
            for (segment_def, keep) in program_segments.into_iter().zip(keep_segments.iter_mut()) {
                if segment_def.segment_type == pt::GNU_RELRO {
                    *keep = false;
                }
            }
        }

        // The PHDR program header should only be present if --nmagic is not set
        for (segment_def, keep) in program_segments.into_iter().zip(keep_segments.iter_mut()) {
            if segment_def.segment_type == pt::PHDR {
                *keep = !args.nmagic;
            }
            if segment_def.segment_type == pt::RISCV_ATTRIBUTES
                && !matches!(
                    args.architecture(),
                    Architecture::RiscV64 | Architecture::RiscV32
                )
            {
                *keep = false;
            }
        }
    }

    fn program_segment_defs() -> &'static [ProgramSegmentDef] {
        PROGRAM_SEGMENT_DEFS
    }

    fn unconditional_segment_defs() -> &'static [ProgramSegmentDef] {
        &[STACK_SEGMENT_DEF]
    }

    fn program_segment_should_include_section(
        segment_def: ProgramSegmentDef,
        info: &SectionOutputInfo<Self>,
        section_id: OutputSectionId,
        rosegment: bool,
    ) -> bool {
        match segment_def.segment_type {
            pt::NOTE => info.section_attributes.ty == sht::NOTE,
            pt::TLS => info.section_attributes.flags.contains(shf::TLS),
            pt::LOAD => {
                let mut exec = info.section_attributes.flags.contains(shf::EXECINSTR);
                if !rosegment && !info.section_attributes.flags.contains(shf::WRITE) {
                    exec = true;
                }

                info.section_attributes.flags.contains(shf::ALLOC)
                    && info.section_attributes.flags.contains(shf::WRITE)
                        == segment_def.is_writable()
                    && exec == segment_def.is_executable()
            }
            pt::GNU_RELRO => {
                info.section_attributes.flags.contains(shf::TLS)
                    || section_id
                        .opt_built_in_details::<Self>()
                        .is_some_and(|details| details.is_relro)
            }
            other => section_id
                .opt_built_in_details::<Self>()
                .and_then(|details| details.target_segment_type)
                .is_some_and(|target_segment_type| target_segment_type == other),
        }
    }

    fn get_segment_flags_for_section(section_flags: &Self::SectionFlags) -> u32 {
        let mut flags = 0;
        if section_flags.contains(shf::ALLOC) {
            flags |= pf::READABLE.0;
        }
        if section_flags.contains(shf::WRITE) {
            flags |= pf::WRITABLE.0;
        }
        if section_flags.contains(shf::EXECINSTR) {
            flags |= pf::EXECUTABLE.0;
        }
        flags
    }

    fn create_linker_defined_symbols(
        symbols: &mut crate::parsing::InternalSymbolsBuilder<Elf<C>>,
        output_kind: OutputKind,
        args: &ElfArgs,
        should_emit_linker_symbols: bool,
        linker_scripts: &[ProcessedLinkerScript<Self>],
    ) {
        // The undefined symbol must always be symbol 0.
        symbols
            .add_symbol(InternalSymDefInfo::new(SymbolPlacement::Undefined, b""))
            .hide();

        // relocatable object has no file header, GOT, etc. for these symbols to refer to. Compilers
        // emit refs to some of them, so for a partial link we leave them undefined and let final
        // link to resolve them.
        if output_kind == OutputKind::PartialLink {
            return;
        }

        symbols
            .section_start(output_section_id::GOT, "_GLOBAL_OFFSET_TABLE_")
            .hide();

        if output_kind != OutputKind::StaticExecutable(RelocationModel::Fixed) {
            symbols
                .section_start(output_section_id::DYNAMIC, "_DYNAMIC")
                .hide();
        }

        if args.architecture() == Architecture::Ppc64 {
            symbols
                .section_start(output_section_id::GOT, crate::elf::TOC_SYMBOL_NAME)
                .hide();
        }

        if matches!(
            args.architecture(),
            Architecture::RiscV64 | Architecture::RiscV32
        ) && !output_kind.is_shared_object()
        {
            symbols.section_start_offset(
                output_section_id::SDATA,
                RISCV_GLOBAL_POINTER_OFFSET,
                RISCV_GLOBAL_POINTER_SYMBOL_NAME,
            );
        }

        // We define _TLS_MODULE_BASE_ at the start of the TLS segment for shared objects and at
        // its aligned end for executables. This symbol is used for TLSDESC.
        // See https://www.fsfla.org/~lxoliva/writeups/TLS/RFC-TLSDESC-x86.txt for more details.
        let mut elf_symbol = SymtabEntry::<C>::default();
        elf_symbol.set_binding_and_type(object::elf::STB_GLOBAL, object::elf::STT_TLS);
        symbols
            .add_symbol(InternalSymDefInfo {
                placement: if output_kind == OutputKind::SharedObject {
                    SymbolPlacement::SectionStart(output_section_id::TDATA)
                } else {
                    SymbolPlacement::TlsEnd(output_section_id::TBSS)
                },
                name: b"_TLS_MODULE_BASE_",
                symbol: elf_symbol,
            })
            .hide();

        symbols
            .add_symbol(InternalSymDefInfo::new(
                SymbolPlacement::LoadBaseAddress,
                b"__executable_start",
            ))
            .hide();

        if Self::should_map_file_header(linker_scripts.iter()) {
            symbols
                .section_start(crate::output_section_id::FILE_HEADER, "__ehdr_start")
                .hide();
        }

        symbols
            .section_start(crate::output_section_id::FILE_HEADER, "__dso_handle")
            .hide();

        // Don't emit .rela.plt start/stop symbols for static PIE executables. Doing so causes glibc
        // to call the resolver functions without taking into account that the binary has been
        // relocated.
        if output_kind != OutputKind::StaticExecutable(RelocationModel::PositionIndependent) {
            symbols
                .section_start(output_section_id::RELA_PLT, "__rela_iplt_start")
                .hide();
            symbols
                .section_end(output_section_id::RELA_PLT, "__rela_iplt_end")
                .hide();
        }

        symbols
            .section_start(output_section_id::PREINIT_ARRAY, "__preinit_array_start")
            .hide();
        symbols
            .section_group_end(output_section_id::PREINIT_ARRAY, "__preinit_array_end")
            .hide();

        symbols
            .section_start(output_section_id::INIT_ARRAY, "__init_array_start")
            .hide();
        symbols
            .section_group_end(output_section_id::INIT_ARRAY, "__init_array_end")
            .hide();

        symbols
            .section_start(output_section_id::FINI_ARRAY, "__fini_array_start")
            .hide();
        symbols
            .section_group_end(output_section_id::FINI_ARRAY, "__fini_array_end")
            .hide();

        if !should_emit_linker_symbols {
            return;
        }

        // GNU ld doesn't emit these symbols in shared libraries, so we hide them
        let hidden = output_kind.is_shared_object();
        symbols
            .section_end(output_section_id::TEXT, "etext")
            .set_hidden(hidden);
        symbols
            .section_end(output_section_id::TEXT, "_etext")
            .set_hidden(hidden);
        symbols
            .section_end(output_section_id::TEXT, "__etext")
            .set_hidden(hidden);

        symbols
            .section_start(output_section_id::BSS, "__bss_start")
            .set_hidden(hidden);

        symbols
            .section_end(output_section_id::BSS, "end")
            .set_hidden(hidden);
        symbols
            .section_end(output_section_id::BSS, "_end")
            .set_hidden(hidden);
        symbols.section_end(output_section_id::BSS, "__end").hide();

        symbols
            .section_end(output_section_id::DATA, "edata")
            .set_hidden(hidden);
        symbols
            .section_end(output_section_id::DATA, "_edata")
            .set_hidden(hidden);

        symbols
            .section_start(output_section_id::TDATA, "__tdata_start")
            .hide();
    }

    fn built_in_section_infos<'data>()
    -> Vec<crate::output_section_id::SectionOutputInfo<'data, Elf<C>>> {
        Self::SECTION_DEFINITIONS
            .iter()
            .map(|d| SectionOutputInfo {
                section_attributes: SectionAttributes {
                    flags: d.section_flags,
                    ty: d.ty,
                    entsize: d.element_size,
                    alignment: d.min_alignment,
                    has_input_sections: false,
                    overrides: Default::default(),
                    class: PhantomData,
                },
                kind: d.kind,
                min_alignment: d.min_alignment,
                location_info: None,
                secondary_order: None,
                region_name: None,
                fill: None,
                phdrs: Vec::new(),
            })
            .collect()
    }

    fn create_finalise_sizes_ext<'data, 'states, 'files, A: Arch<Platform = Self>>(
        args: &ElfArgs,
        groups: &'files mut [layout::GroupState<'data, Self>],
        symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        _output_sections: &OutputSections<'data, Self>,
    ) -> Result<LayoutExt>
    where
        'data: 'files,
        'data: 'states,
    {
        allocate_exception_frames::<C, A>(groups, args);
        let shared_cies = plan_cie_dedup::<C, A>(groups, symbol_db).apply::<C, A>(groups);
        let mut layout_ext = LayoutExt::new::<C, A>(groups, args)?;
        layout_ext.shared_cies = shared_cies;
        Ok(layout_ext)
    }

    fn create_layout_ext<'data>(
        finalise_sizes_ext: Self::FinaliseSizesExt<'data>,
        _address_layout_ext: Self::AddressLayoutExt,
    ) -> Self::LayoutExt<'data> {
        finalise_sizes_ext
    }

    fn load_exception_frame_data<'data, 'scope, A: Arch<Platform = Self>>(
        object: &mut crate::layout::ObjectLayoutState<'data, Elf<C>>,
        common: &mut crate::layout::CommonGroupState<'data, Elf<C>>,
        eh_frame_section_index: object::SectionIndex,
        resources: &'scope crate::layout::GraphResources<'data, '_, Elf<C>>,
        _queue: &mut crate::layout::LocalWorkQueue<Self>,
        _scope: &rayon::Scope<'scope>,
    ) -> Result {
        object.format_specific.has_eh_frame_input = true;
        let eh_frame_section = object.object.section(eh_frame_section_index)?;
        let data = object.object.raw_section_data(eh_frame_section)?;
        let frame_index_offset = object.format_specific.exception_frames.len();
        let cie_index_offset = object.format_specific.exception_frames.num_cies();
        let exception_frames = match object.relocations(eh_frame_section_index)? {
            RelocationList::Rela(relocations) => {
                let relocations =
                    match ordered_relocations(relocations.iter().copied().map(ElfRela::<C>::new)) {
                        itertools::Either::Left(_) => relocations,
                        itertools::Either::Right(ordered) => resources
                            .symbol_db
                            .herd
                            .get()
                            .alloc_slice_fill_iter(ordered.map(|rel| rel.raw)),
                    };
                ExceptionFrames::Rela(process_eh_frame_relocations::<C, A, ElfRela<C>>(
                    object,
                    common,
                    eh_frame_section_index,
                    frame_index_offset,
                    cie_index_offset,
                    data,
                    &RelaSequence(relocations),
                )?)
            }
            RelocationList::Rel(relocations) => {
                let relocations =
                    match ordered_relocations(relocations.iter().copied().map(ElfRel::<C>::new)) {
                        itertools::Either::Left(_) => relocations,
                        itertools::Either::Right(ordered) => resources
                            .symbol_db
                            .herd
                            .get()
                            .alloc_slice_fill_iter(ordered.map(|rel| rel.raw)),
                    };
                ExceptionFrames::Rel(process_eh_frame_relocations::<C, A, ElfRel<C>>(
                    object,
                    common,
                    eh_frame_section_index,
                    frame_index_offset,
                    cie_index_offset,
                    data,
                    &RelSequence(relocations),
                )?)
            }
            RelocationList::Crel(crel_iterator) => {
                let mut relocations = crel_iterator
                    .map(|raw| raw.map(ElfCrel::<C>::new))
                    .collect::<Result<Vec<_>, _>>()?;
                if !relocations.is_sorted_by_key(Relocation::offset) {
                    relocations.sort_by_key(Relocation::offset);
                }
                ExceptionFrames::Crel(process_eh_frame_relocations::<C, A, ElfCrel<C>>(
                    object,
                    common,
                    eh_frame_section_index,
                    frame_index_offset,
                    cie_index_offset,
                    data,
                    &relocations,
                )?)
            }
        };

        object
            .format_specific
            .exception_frames
            .extend(exception_frames);
        Ok(())
    }

    fn non_empty_section_loaded<'data, 'scope, A: Arch<Platform = Self>>(
        object: &mut layout::ObjectLayoutState<'data, Elf<C>>,
        common: &mut layout::CommonGroupState<'data, Elf<C>>,
        queue: &mut layout::LocalWorkQueue<Self>,
        unloaded: crate::resolution::UnloadedSection,
        resources: &'scope layout::GraphResources<'data, 'scope, Elf<C>>,
        scope: &Scope<'scope>,
    ) -> Result {
        // Loading frames can mark CIEs as loaded, but processing their relocations also needs
        // `object`, so we take the frames out of `object` while we do so.
        let mut exception_frames = core::mem::take(&mut object.format_specific.exception_frames);
        let result = match &mut exception_frames {
            ExceptionFrames::Rela(entries) => process_section_exception_frames::<C, A, ElfRela<C>>(
                object,
                unloaded.last_frame_index,
                common,
                resources,
                queue,
                scope,
                entries,
            ),
            ExceptionFrames::Crel(entries) => process_section_exception_frames::<C, A, ElfCrel<C>>(
                object,
                unloaded.last_frame_index,
                common,
                resources,
                queue,
                scope,
                entries,
            ),
            ExceptionFrames::Rel(entries) => process_section_exception_frames::<C, A, ElfRel<C>>(
                object,
                unloaded.last_frame_index,
                common,
                resources,
                queue,
                scope,
                entries,
            ),
        };
        object.format_specific.exception_frames = exception_frames;
        result
    }

    fn new_dynamic_layout_state_ext<'data>(
        _file: &crate::resolution::ResolvedDynamic<'data, Self>,
        _args: &Self::Args,
    ) -> Self::DynamicLayoutStateExt<'data> {
        Default::default()
    }

    fn new_epilogue_layout<'data>(
        args: &ElfArgs,
        output_kind: OutputKind,
        dynamic_symbol_definitions: &mut [DynamicSymbolDefinition<'data, Self>],
        group_states: &[layout::GroupState<'data, Self>],
    ) -> EpilogueLayoutExt {
        let gnu_hash_layout = create_gnu_hash_layout(args, output_kind, dynamic_symbol_definitions);

        let build_id_size = match &args.build_id {
            BuildIdOption::None => None,
            BuildIdOption::Fast => Some(size_of::<blake3::Hash>()),
            BuildIdOption::Hex(hex) => Some(hex.len()),
            BuildIdOption::Uuid => Some(size_of::<uuid::Uuid>()),
        };

        let mut sorted_section_relocations = DynamicRelocationSizes::default();

        for group in group_states {
            sorted_section_relocations.add(group.common.format_specific.sorted_section_relocations);
        }

        EpilogueLayoutExt {
            sysv_hash_layout: Default::default(),
            gnu_hash_layout,
            verdefs: Default::default(),
            build_id_size,
            needs_eh_frame_terminator: false,
            sorted_section_relocations,
        }
    }

    fn apply_non_addressable_indexes_epilogue(
        counts: &mut NonAddressableCounts,
        state: &mut EpilogueLayoutExt,
    ) {
        counts.verdef_count += state.verdefs.as_ref().map_or_default(|v| v.len() as u16);
    }

    fn apply_non_addressable_indexes<'data, 'groups>(
        symbol_db: &SymbolDb<'data, Self>,
        counts: &NonAddressableCounts,
        mem_sizes_iter: impl Iterator<Item = &'groups mut OutputSectionPartMap<u64>>,
    ) {
        // If we were going to output symbol versions, but we didn't actually use any, then we drop
        // all versym allocations. This is partly to avoid wasting unnecessary space in the output
        // file, but mostly in order match what GNU ld does.
        if (counts.verneed_count == 0 && counts.verdef_count == 0)
            && symbol_db.output_kind.should_output_symbol_versions()
        {
            for mem_sizes in mem_sizes_iter {
                *mem_sizes.get_mut(part_id::GNU_VERSION) = 0;
            }
        }
    }

    fn finalise_sizes_epilogue<'data>(
        state: &mut EpilogueLayoutExt,
        mem_sizes: &mut OutputSectionPartMap<u64>,
        dynamic_symbol_definitions: &[DynamicSymbolDefinition<'data, Self>],
        properties: &LayoutExt,
        symbol_db: &SymbolDb<'data, Self>,
    ) -> Result<()> {
        state
            .sorted_section_relocations
            .allocate(mem_sizes, symbol_db.args.architecture());

        if symbol_db.output_kind.needs_dynamic() {
            let dynamic_entry_size = C::DYNAMIC_ENTRY_SIZE as usize;
            mem_sizes.increment(
                part_id::DYNAMIC,
                (elf_writer::NUM_EPILOGUE_DYNAMIC_ENTRIES * dynamic_entry_size) as u64,
            );
            if let Some(rpath) = symbol_db.args.rpath.as_ref() {
                mem_sizes.increment(part_id::DYNAMIC, dynamic_entry_size as u64);
                mem_sizes.increment(part_id::DYNSTR, rpath.len() as u64 + 1);
            }
            if let Some(soname) = symbol_db.args.soname.as_ref() {
                mem_sizes.increment(part_id::DYNSTR, soname.len() as u64 + 1);
                mem_sizes.increment(part_id::DYNAMIC, dynamic_entry_size as u64);
            }
            for aux in &symbol_db.args.auxiliary {
                mem_sizes.increment(part_id::DYNSTR, aux.len() as u64 + 1);
                mem_sizes.increment(part_id::DYNAMIC, dynamic_entry_size as u64);
            }

            mem_sizes.increment(
                part_id::DYNSTR,
                dynamic_symbol_definitions
                    .iter()
                    .map(|n| n.name.len() + 1)
                    .sum::<usize>() as u64,
            );
            mem_sizes.increment(
                part_id::DYNSYM,
                dynamic_symbol_definitions.len() as u64 * C::SYMTAB_ENTRY_SIZE,
            );
        }

        if let Some(build_id_sec_size) = state.gnu_build_id_note_section_size::<C>() {
            mem_sizes.increment(part_id::NOTE_GNU_BUILD_ID, build_id_sec_size);
        }

        mem_sizes.increment(
            part_id::NOTE_GNU_PROPERTY,
            gnu_property_notes_section_size::<C>(&properties.gnu_property_notes),
        );

        mem_sizes.increment(
            part_id::RISCV_ATTRIBUTES,
            properties.riscv_attributes.section_size,
        );

        if let Some(gnu_hash_layout) = state.gnu_hash_layout {
            gnu_hash_layout.allocate::<C>(mem_sizes);
        }

        let version_count = symbol_db.version_script.version_count();
        if version_count > 0 {
            // If soname is not provided, allocate space for file name as the base version
            let base_version_name = if symbol_db.args.soname.is_none() {
                let file_name = symbol_db
                    .args
                    .common
                    .output
                    .file_name()
                    .expect("File name should be present at this point")
                    .to_string_lossy()
                    .to_string();
                mem_sizes.increment(part_id::DYNSTR, file_name.len() as u64 + 1);
                file_name
            } else {
                String::new()
            };

            let mut verdefs = Vec::with_capacity(version_count.into());

            // Base version
            verdefs.push(VersionDef {
                name: base_version_name.into_bytes(),
                parent_indices: SmallVec::new(),
            });

            match &symbol_db.version_script {
                VersionScript::Regular(version_script) => {
                    // Take all but the base version
                    for version in version_script.version_iter().skip(1) {
                        verdefs.push(VersionDef {
                            name: version.name.to_vec(),
                            parent_indices: version.parent_indices.clone(),
                        });
                        mem_sizes.increment(part_id::DYNSTR, version.name.len() as u64 + 1);
                    }
                }
                VersionScript::Rust(_) => {}
            }

            mem_sizes.increment(
                part_id::GNU_VERSION_D,
                verdefs.iter().map(VersionDef::byte_size).sum(),
            );
            state.verdefs.replace(verdefs);
        }

        Ok(())
    }

    fn finalise_layout_epilogue<'data>(
        epilogue_state: &mut EpilogueLayoutExt,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        _symbol_db: &SymbolDb<'data, Self>,
        common_state: &LayoutExt,
        dynsym_start_index: u32,
        dynamic_symbol_defs: &[DynamicSymbolDefinition<Self>],
    ) -> Result {
        memory_offsets.increment(
            part_id::DYNSYM,
            dynamic_symbol_defs.len() as u64 * C::SYMTAB_ENTRY_SIZE,
        );

        if epilogue_state.needs_eh_frame_terminator {
            memory_offsets.increment(part_id::EH_FRAME, size_of::<u32>() as u64);
        }

        if let Some(build_id_sec_size) = epilogue_state.gnu_build_id_note_section_size::<C>() {
            memory_offsets.increment(part_id::NOTE_GNU_BUILD_ID, build_id_sec_size);
        }

        if let Some(gnu_hash_layout) = epilogue_state.gnu_hash_layout.as_mut() {
            gnu_hash_layout.symbol_base = dynsym_start_index;
        }

        memory_offsets.increment(
            part_id::NOTE_GNU_PROPERTY,
            crate::elf::gnu_property_notes_section_size::<C>(&common_state.gnu_property_notes),
        );

        memory_offsets.increment(
            part_id::RISCV_ATTRIBUTES,
            common_state.riscv_attributes.section_size,
        );

        if let Some(sysv_hash_layout) = epilogue_state.sysv_hash_layout.as_mut() {
            let additional = dynamic_symbol_defs.len() as u32;
            sysv_hash_layout.chain_count = dynsym_start_index
                .checked_add(additional)
                .context("Too many dynamic symbols for .hash")?;
        }

        if let Some(sysv_hash_layout) = &epilogue_state.sysv_hash_layout {
            memory_offsets.increment(part_id::SYSV_HASH, sysv_hash_layout.byte_size()?);
        }

        if let Some(verdefs) = &epilogue_state.verdefs {
            memory_offsets.increment(
                part_id::GNU_VERSION_D,
                verdefs.iter().map(VersionDef::byte_size).sum(),
            );
        }

        Ok(())
    }

    fn apply_late_size_adjustments_epilogue(
        state: &mut crate::elf::EpilogueLayoutExt,
        current_sizes: &OutputSectionPartMap<u64>,
        extra_sizes: &mut OutputSectionPartMap<u64>,
        _output_sections: &crate::output_section_id::OutputSections<Self>,
        dynamic_symbol_defs: &[DynamicSymbolDefinition<Self>],
        format_specific: &Self::FinaliseSizesExt<'_>,
        args: &ElfArgs,
    ) -> Result {
        if format_specific.has_eh_frame_input || current_sizes.get(part_id::EH_FRAME) != 0 {
            extra_sizes.increment(part_id::EH_FRAME, size_of::<u32>() as u64);
            state.needs_eh_frame_terminator = true;
        }

        if args.hash_style.includes_sysv() {
            allocate_sysv_hash(state, current_sizes, extra_sizes, dynamic_symbol_defs)?;
        }
        if args.is_relr_enabled() {
            let got_relr_size = current_sizes.get(part_id::GOT_RELR);
            let n = got_relr_size / C::GOT_ENTRY_SIZE;
            let relr_entries = got_relr_bitmap_relr_count::<C>(n);
            if relr_entries > 0 {
                extra_sizes.increment(part_id::RELR_DYN, relr_entries * C::RELR_ENTRY_SIZE);
            }
        }
        Ok(())
    }

    fn apply_late_size_adjustments_prelude(
        current_sizes: &OutputSectionPartMap<u64>,
        extra_sizes: &mut OutputSectionPartMap<u64>,
        format_specific: &LayoutExt,
        args: &ElfArgs,
        output_kind: OutputKind,
    ) -> Result {
        let has_got = current_sizes.get(part_id::GOT) > 0
            || current_sizes.get(part_id::RELA_PLT) > 0
            || current_sizes.get(part_id::REL_PLT) > 0
            || current_sizes.get(part_id::GOT_RELR) > 0;
        extra_sizes.increment(
            part_id::GOT,
            C::GOT_ENTRY_SIZE
                * format_specific
                    .num_got_plt_header_entries(output_kind.needs_dynamic() && has_got),
        );

        if args.should_write_eh_frame_hdr && current_sizes.get(part_id::EH_FRAME_HDR) != 0 {
            extra_sizes.increment(part_id::EH_FRAME_HDR, size_of::<EhFrameHdr>() as u64);
        }
        Ok(())
    }

    fn finalise_sizes_all<'data>(
        mem_sizes: &mut OutputSectionPartMap<u64>,
        symbol_db: &SymbolDb<'data, Self>,
    ) {
        finalise_gnu_version_size(mem_sizes, symbol_db);
    }

    fn is_symbol_non_interposable<'data>(
        object: &Self::File<'data>,
        args: &Self::Args,
        sym: &Self::SymtabEntry,
        output_kind: OutputKind,
        export_list: Option<&crate::export_list::ExportList>,
        lib_name: &[u8],
        archive_semantics: bool,
        is_undefined: bool,
    ) -> bool {
        let symbol_is_exported = || {
            if let Some(export_list) = export_list
                && let Ok(symbol_name) = object.symbol_name(sym)
                && !layout::export_list_matches_symbol::<Self>(export_list, symbol_name)
            {
                return false;
            }
            true
        };

        !sym.is_interposable()
            || sym.is_local()
            || output_kind.is_static_executable()
            // Symbols defined in an executable cannot be interposed since the executable is always the
            // first place checked for a symbol by the dynamic loader.
            || (!is_undefined && (
                output_kind.is_executable()
                || (archive_semantics && !args.should_export_dynamic(lib_name))
                || (
                    args.b_symbolic == BSymbolicKind::All
                    // `-Bsymbolic-functions`
                    || (
                        args.b_symbolic == BSymbolicKind::Functions
                        && sym.is_func()
                    )
                    // `-Bsymbolic-non-weak`
                    || (
                        args.b_symbolic == BSymbolicKind::NonWeak
                        && !sym.is_weak()
                    )
                    // `-Bsymbolic-non-weak-functions`
                    || (
                        args.b_symbolic == BSymbolicKind::NonWeakFunctions
                        && (sym.is_func()
                        && !sym.is_weak())
                    )
                )
                // Bsymbolic does not affect symbols that are exported
                && !(export_list.is_some() && symbol_is_exported())
            ))
    }

    fn validate_stack_section(
        input_section: &Self::SectionHeader,
        object: &impl std::fmt::Display,
        args: &Self::Args,
    ) -> Result {
        // If the .note.GNU-stack section has SHF_EXECINSTR, the input file is requesting an
        // executable stack.
        if input_section.is_executable() {
            args.report_object_execstack(object)?;
        }
        Ok(())
    }

    fn finalise_sizes_for_symbol<'data>(
        common: &mut CommonGroupState<'data, Self>,
        symbol_db: &SymbolDb<'data, Self>,
        symbol_id: SymbolId,
        flags: ValueFlags,
    ) -> Result {
        if flags.is_dynamic() && flags.has_resolution() {
            let name = symbol_db.symbol_name(symbol_id)?;
            let name = Self::RawSymbolName::parse(name.bytes()).name();

            let owned_by_dynamic_object = symbol_db
                .file(symbol_db.file_id_for_symbol(symbol_id))
                .is_dynamic();
            match imported_symbol_kind(flags, owned_by_dynamic_object) {
                ImportedSymbolKind::CopyRelocation => {
                    // The epilogue owns the dynamic definition; only the symtab entry goes here.
                    common.allocate(part_id::SYMTAB_GLOBAL, C::SYMTAB_ENTRY_SIZE);
                    common.allocate(part_id::STRTAB, name.len() as u64 + 1);
                }
                ImportedSymbolKind::Undefined => {
                    common.allocate(part_id::DYNSTR, name.len() as u64 + 1);
                    common.allocate(part_id::DYNSYM, C::SYMTAB_ENTRY_SIZE);
                    if owned_by_dynamic_object && symbol_db.args.emit_relocs {
                        common.allocate(part_id::SYMTAB_GLOBAL, C::SYMTAB_ENTRY_SIZE);
                        common.allocate(part_id::STRTAB, name.len() as u64 + 1);
                    }
                }
                ImportedSymbolKind::CanonicalPlt => {
                    if owned_by_dynamic_object && symbol_db.args.emit_relocs {
                        common.allocate(part_id::SYMTAB_GLOBAL, C::SYMTAB_ENTRY_SIZE);
                        common.allocate(part_id::STRTAB, name.len() as u64 + 1);
                    }
                }
            }
        }

        if symbol_db.args.should_emit_got_plt_syms() && flags.needs_got() {
            let name = symbol_db.symbol_name(symbol_id)?;
            let name = Self::RawSymbolName::parse(name.bytes()).name();
            let mut sizes = SymbolTableSizes::default();
            sizes.add_got_plt_symbols(name.len(), flags.needs_plt());
            sizes.allocate(common);
        }

        Ok(())
    }

    fn allocate_resolution<A: Arch<Platform = Self>>(
        flags: ValueFlags,
        mem_sizes: &mut OutputSectionPartMap<u64>,
        output_kind: OutputKind,
        args: &Self::Args,
        is_linker_script_symbol: bool,
    ) {
        let reloc_entry_size = relocation_entry_size::<C, A>();
        if flags.needs_got() && !flags.needs_tls_got() {
            let is_got_relr =
                is_got_relr_eligible(flags, args, output_kind, is_linker_script_symbol);
            if is_got_relr {
                mem_sizes.increment(part_id::GOT_RELR, C::GOT_ENTRY_SIZE);
            } else {
                mem_sizes.increment(part_id::GOT, C::GOT_ENTRY_SIZE);
            }
            if flags.needs_plt() {
                mem_sizes.increment(part_id::PLT_GOT, plt_entry_size(args.architecture()));
            }
            match got_relocation_kind(flags, output_kind, is_linker_script_symbol, args) {
                GotRelocationKind::JumpSlot | GotRelocationKind::Ifunc => {
                    mem_sizes.increment(A::plt_rel_part_id(), reloc_entry_size);
                }
                GotRelocationKind::DynamicSymbol | GotRelocationKind::LinkerScript => {
                    mem_sizes.increment(A::dyn_rel_general_part_id(), reloc_entry_size);
                }
                GotRelocationKind::Relative => {
                    if args.is_relr_enabled() && !is_got_relr {
                        mem_sizes.increment(part_id::RELR_DYN, C::RELR_ENTRY_SIZE);
                    } else if !args.is_relr_enabled() {
                        mem_sizes.increment(A::dyn_rel_relative_part_id(), reloc_entry_size);
                    }
                    // Bitmap-packed GOT relocations are counted by post_compute_sizes.
                }
                GotRelocationKind::None => {}
            }

            if flags.needs_canonical_plt_got_for_address() {
                mem_sizes.increment(part_id::GOT, C::GOT_ENTRY_SIZE);
                mem_sizes.increment(A::dyn_rel_general_part_id(), reloc_entry_size);
            }
        }

        if flags.needs_ifunc_got_for_address() {
            mem_sizes.increment(part_id::GOT, C::GOT_ENTRY_SIZE);
            if output_kind.is_position_independent() {
                if args.is_relr_enabled() {
                    mem_sizes.increment(part_id::RELR_DYN, C::RELR_ENTRY_SIZE);
                } else {
                    mem_sizes.increment(A::dyn_rel_relative_part_id(), reloc_entry_size);
                }
            }
        }

        if flags.needs_got_tls_offset() {
            mem_sizes.increment(part_id::GOT, C::GOT_ENTRY_SIZE);
            if !matches!(
                tls_offset_relocation_kind(flags, output_kind),
                TlsOffsetRelocationKind::None
            ) {
                mem_sizes.increment(A::dyn_rel_general_part_id(), reloc_entry_size);
            }
        }

        if flags.needs_got_tls_module() {
            mem_sizes.increment(part_id::GOT, C::GOT_ENTRY_SIZE * 2);
            if needs_tls_module_relocation(flags, output_kind) {
                mem_sizes.increment(A::dyn_rel_general_part_id(), reloc_entry_size);
            }
            if needs_tls_dynamic_offset_relocation(flags) {
                mem_sizes.increment(A::dyn_rel_general_part_id(), reloc_entry_size);
            }
        }

        if flags.needs_got_tls_descriptor() {
            mem_sizes.increment(part_id::GOT, C::GOT_ENTRY_SIZE * 2);
            mem_sizes.increment(A::dyn_rel_general_part_id(), reloc_entry_size);
        }
    }

    fn allocate_object_symtab_space<'data>(
        state: &ObjectLayoutState<'data, Elf<C>>,
        common: &mut CommonGroupState<'data, Elf<C>>,
        symbol_db: &SymbolDb<'data, Elf<C>>,
        per_symbol_flags: &AtomicPerSymbolFlags,
    ) -> Result {
        let mut sizes = SymbolTableSizes::default();

        for ((sym_index, sym), flags) in state
            .object
            .enumerate_symbols()
            .zip(per_symbol_flags.range(state.symbol_id_range()))
        {
            let symbol_id = state.symbol_id_range.input_to_id(sym_index);
            if let Some(info) = SymbolCopyInfo::new(
                state.object,
                sym_index,
                sym,
                symbol_id,
                symbol_db,
                flags.get(),
                &state.sections,
            ) {
                // If we've decided to emit the symbol even though it's not referenced (because it's
                // in a section we're emitting), then make sure we have a resolution for it.
                flags.fetch_or(ValueFlags::DIRECT);
                sizes.add_symbol(info.name, flags.get().is_symtab_local(sym));
            } else if (symbol_db.args.should_output_partial_object || symbol_db.args.emit_relocs)
                && let Some(info) = SymbolCopyInfo::for_undefined(
                    state.object,
                    sym_index,
                    sym,
                    symbol_id,
                    symbol_db,
                    &state.section_groups,
                )
            {
                sizes.add_symbol(info.name, false);
            }
        }

        sizes.allocate(common);
        Ok(())
    }

    fn allocate_internal_symbol(
        symbol_id: SymbolId,
        def_info: &InternalSymDefInfo<Elf<C>>,
        sizes: &mut OutputSectionPartMap<u64>,
        symbol_db: &SymbolDb<Self>,
    ) -> Result {
        // PROVIDE_HIDDEN symbols are local, others are global
        let symtab_part = if def_info.symbol.is_hidden() {
            part_id::SYMTAB_LOCAL
        } else {
            part_id::SYMTAB_GLOBAL
        };
        sizes.increment(symtab_part, C::SYMTAB_ENTRY_SIZE);
        let symbol_name = symbol_db.symbol_name(symbol_id)?;
        let symbol_name = symtab_name_for_strtab(symbol_name.bytes());
        sizes.increment(part_id::STRTAB, symbol_name.len() as u64 + 1);

        Ok(())
    }

    fn allocate_thunk_symbol_sizes(
        sizes: &mut OutputSectionPartMap<u64>,
        symbols: &[SymbolId],
        symbol_db: &SymbolDb<Self>,
    ) {
        let total_name_bytes: usize = symbols
            .iter()
            .map(|&sym_id| {
                let name_len = symbol_db.symbol_name(sym_id).map_or(0, |n| n.bytes().len());
                THUNK_SYMBOL_PREFIX.len() + name_len + 1
            })
            .sum();
        sizes.increment(
            part_id::SYMTAB_LOCAL,
            symbols.len() as u64 * C::SYMTAB_ENTRY_SIZE,
        );
        sizes.increment(part_id::STRTAB, total_name_bytes as u64);
    }

    fn load_extra_gc_roots<'data, 'scope, A: Arch<Platform = Self>>(
        resources: &'scope layout::GraphResources<'data, '_, Self>,
        queue: &mut layout::LocalWorkQueue<Self>,
        scope: &Scope<'scope>,
    ) {
        // Keep the functions named by -init and -fini alive, like the entry point. As in bfd and
        // lld, this doesn't pull them out of archives.
        let symbol_db = resources.symbol_db;
        for name in [&symbol_db.args.init, &symbol_db.args.fini]
            .into_iter()
            .flatten()
        {
            if let Some(symbol_id) =
                symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name.as_bytes()))
            {
                layout::load_redirect_referenced_symbol::<A>(
                    resources,
                    queue,
                    scope,
                    symbol_db.definition(symbol_id),
                );
            }
        }
    }

    fn allocate_prelude(common: &mut CommonGroupState<Self>, symbol_db: &SymbolDb<Self>) {
        // The first entry in the symbol table must be null. Similarly, the first string in the
        // strings table must be empty.
        if !symbol_db.args.should_strip_all() {
            common.allocate(part_id::SYMTAB_LOCAL, C::SYMTAB_ENTRY_SIZE);
            common.allocate(part_id::STRTAB, 1);
        }

        if symbol_db.output_kind.needs_dynsym() {
            // Allocate space for the null symbol.
            common.allocate(part_id::DYNSTR, 1);
            common.allocate(part_id::DYNSYM, C::SYMTAB_ENTRY_SIZE);
        }
    }

    fn finalise_prelude_layout<'data>(
        prelude: &layout::PreludeLayoutState<Self>,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resources: &layout::FinaliseLayoutResources<'_, 'data, Elf<C>>,
    ) -> Result<Self::PreludeLayoutExt> {
        // Take the null symbol's index.
        if resources.symbol_db.output_kind.needs_dynsym() {
            Self::take_dynsym_index(memory_offsets, resources.section_layouts)?;
        }

        let has_got = resources
            .section_layouts
            .get(output_section_id::GOT)
            .mem_size
            > 0
            || resources
                .section_layouts
                .get(output_section_id::RELA_PLT)
                .mem_size
                > 0
            || resources
                .section_layouts
                .get(output_section_id::REL_PLT)
                .mem_size
                > 0;
        let got_plt_header_entries = resources
            .format_specific
            .num_got_plt_header_entries(resources.symbol_db.output_kind.needs_dynamic() && has_got);
        memory_offsets.increment(part_id::GOT, C::GOT_ENTRY_SIZE * got_plt_header_entries);

        let tlsld_got_entry = prelude.format_specific.needs_tlsld_got_entry.then(|| {
            let address = NonZeroU64::new(memory_offsets.get(part_id::GOT))
                .expect("GOT address must never be zero");
            memory_offsets.increment(part_id::GOT, C::GOT_ENTRY_SIZE * 2);
            address
        });

        Ok(PreludeLayoutExt {
            got_plt_header_entries,
            tlsld_got_entry,
        })
    }

    #[inline(always)]
    fn create_resolution(
        flags: ValueFlags,
        raw_value: u64,
        dynamic_symbol_index: Option<NonZeroU32>,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        args: &<Elf<C> as Platform>::Args,
        output_kind: OutputKind,
        is_linker_script_symbol: bool,
    ) -> Resolution<Elf<C>> {
        let mut resolution = Resolution::<Elf<C>>::new(raw_value, flags);
        resolution.dynamic_symbol_index = dynamic_symbol_index;

        if flags.needs_plt() {
            let plt_address = allocate_plt(memory_offsets, plt_entry_size(args.architecture()));
            resolution.format_specific.plt_address = Some(plt_address);
            if flags.is_dynamic() {
                resolution.raw_value = plt_address.get();
            }
            // For functions with address equality needs, allocate 2 GOT entries
            // - First entry: Used by PLT
            // - Second entry: Used by GOT-relative references
            let num_got_entries = if flags.needs_ifunc_got_for_address()
                || flags.needs_canonical_plt_got_for_address()
            {
                2
            } else {
                1
            };
            let is_got_relr =
                is_got_relr_eligible(flags, args, output_kind, is_linker_script_symbol);
            resolution.format_specific.got_address = if is_got_relr && num_got_entries == 1 {
                Some(allocate_got_relr::<C>(memory_offsets))
            } else {
                Some(allocate_got::<C>(num_got_entries, memory_offsets))
            };
        } else if flags.needs_tls_got() {
            // Handle the TLS GOT addresses where we can combine up to 3 different access methods.
            let mut num_got_slots = 0;
            if flags.needs_got_tls_offset() {
                num_got_slots += 1;
            }
            if flags.needs_got_tls_module() {
                num_got_slots += 2;
            }
            if flags.needs_got_tls_descriptor() {
                num_got_slots += 2;
            }
            debug_assert!(num_got_slots > 0);
            resolution.format_specific.got_address =
                Some(allocate_got::<C>(num_got_slots, memory_offsets));
        } else if flags.needs_got() {
            let is_got_relr =
                is_got_relr_eligible(flags, args, output_kind, is_linker_script_symbol);
            resolution.format_specific.got_address = if is_got_relr {
                Some(allocate_got_relr::<C>(memory_offsets))
            } else {
                Some(allocate_got::<C>(1, memory_offsets))
            };
        }

        resolution
    }

    fn validate_resolution(
        name: &[u8],
        resolution: &crate::layout::Resolution<Elf<C>>,
        got: &SectionHeader<C>,
        got_data: &[u8],
    ) -> Result {
        let flags = resolution.flags;
        if flags.is_ifunc()
            || flags.needs_got_tls_module()
            || flags.needs_got_tls_offset()
            || flags.needs_got_tls_descriptor()
        {
            return Ok(());
        }
        if let Some(got_address) = resolution.format_specific.got_address {
            let start_offset =
                (got_address.get() - Into::<u64>::into(got.sh_addr(LittleEndian))) as usize;
            let end_offset = start_offset + C::GOT_ENTRY_SIZE as usize;
            if end_offset > got_data.len() {
                bail!("GOT offset beyond end of GOT 0x{end_offset}");
            }
            if resolution.flags.is_dynamic() || resolution.flags.is_ifunc() {
                return Ok(());
            }
            let expected = resolution.raw_value;
            let address = Word::<C>::from_le_bytes(&got_data[start_offset..end_offset]).into();
            if expected != address {
                let name = String::from_utf8_lossy(name);
                bail!(
                    "flags={flags:?} `{name}` has address 0x{expected:x}, but GOT \
                 (at 0x{got_address:x}) points to 0x{address:x}"
                );
            }
        }
        Ok(())
    }

    fn raw_symbol_name<'data>(
        name_bytes: &'data [u8],
        verneed_table: &Self::VerneedTable<'data>,
        symbol_index: object::SymbolIndex,
    ) -> Self::RawSymbolName<'data> {
        if let Some(version_name) = verneed_table.version_name(symbol_index) {
            RawSymbolName {
                name: name_bytes,
                version_name: Some(version_name),
                is_default: false,
            }
        } else {
            RawSymbolName::parse(name_bytes)
        }
    }

    fn default_layout_rules(args: &Self::Args) -> Vec<SectionRule<'static>> {
        Self::default_layout_rules_with_overrides(args, Vec::new())
    }

    fn default_layout_rules_with_overrides<'data>(
        args: &Self::Args,
        overrides: Vec<SectionRule<'data>>,
    ) -> Vec<SectionRule<'data>> {
        let sframe_outcome = if args.discard_sframe {
            SectionRuleOutcome::Discard
        } else {
            SectionRuleOutcome::Section(crate::layout_rules::SectionOutputInfo::keep(
                output_section_id::SFRAME,
            ))
        };

        let mut rules = Vec::with_capacity(
            LINKER_REPLACED_SECTION_RULES.len()
                + overrides.len()
                + DEFAULT_SECTION_PLACEMENT_RULES.len()
                + LINKER_MANAGED_SECTION_RULES.len()
                + 1,
        );

        rules.extend(LINKER_REPLACED_SECTION_RULES.iter().cloned());
        rules.extend(overrides);

        // Like GNU ld's default linker script, keep the C runtime's .ctors/.dtors marker words
        // (the -1 and 0 that start and end the lists) out of .init_array/.fini_array, where they'd
        // be called as functions. They stay in .ctors/.dtors, and like KEEP in GNU ld's script,
        // they're kept even if nothing references them, since the C runtime walks from one marker
        // to the other. These rules must come before the general .ctors/.dtors rules in
        // DEFAULT_SECTION_PLACEMENT_RULES.
        for section in [secnames::CTORS_SECTION_NAME, secnames::DTORS_SECTION_NAME] {
            for file in [
                b"*crtbegin.o".as_slice(),
                b"*crtbeginS.o",
                b"*crtbeginT.o",
                b"*crtend.o",
                b"*crtendS.o",
            ] {
                rules.push(
                    SectionRule::new_built_in(section, file, SectionRuleOutcome::CustomKeep)
                        .expect("Built-in file patterns are valid"),
                );
            }
        }

        if args.gdb_index {
            rules.push(SectionRule::exact(
                secnames::DEBUG_GNU_PUBNAMES,
                SectionRuleOutcome::DebugIndex,
            ));
            rules.push(SectionRule::exact(
                secnames::DEBUG_GNU_PUBTYPES,
                SectionRuleOutcome::DebugIndex,
            ));
        }

        rules.extend(DEFAULT_SECTION_PLACEMENT_RULES.iter().cloned());
        rules.extend(LINKER_MANAGED_SECTION_RULES.iter().cloned());

        rules.push(SectionRule::exact(
            secnames::SFRAME_SECTION_NAME,
            sframe_outcome,
        ));

        rules
    }

    fn linker_script_rules_pre_build(rule_builder: &mut crate::layout_rules::LayoutRulesBuilder) {
        // Even when we have a linker script, we still need to map .comment to .comment. It's a
        // special section because both input objects and the linker write to it. At least for
        // linkers that put their version in the .comment section. GNU ld doesn't, but LLD does and
        // still does so even when a linker script supposedly suppresses built-in rules.
        rule_builder.add_section_rule(SectionRule::exact_section_keep(
            secnames::COMMENT_SECTION_NAME,
            output_section_id::COMMENT,
        ));
        for rule in LINKER_MANAGED_SECTION_RULES {
            rule_builder.add_section_rule(rule.clone());
        }
        rule_builder.prepend_section_rules(LINKER_REPLACED_SECTION_RULES);
    }

    fn init_section_priority(name: &[u8]) -> Option<u32> {
        init_fini_priority(name).map(|priority| priority.into())
    }

    fn validate_input_symbols(symbol_db: &SymbolDb<Self>) -> Result {
        // If __gnu_lto_slim ends up being defined, then that means that an input wasn't claimed by
        // the linker plugin, likely because we don't have a linker plugin.
        if let Some(symbol_id) =
            symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(b"__gnu_lto_slim"))
        {
            let input = symbol_db.file(symbol_db.file_id_for_symbol(symbol_id));

            if crate::linker_plugins::ENABLED {
                bail!("GCC slim LTO input {input} was not processed by a linker plugin");
            }

            return Err(crate::symbol_db::linker_plugin_disabled_error())
                .with_context(|| format!("Input file {input}"));
        }
        Ok(())
    }

    fn allocate_header_sizes<'data>(
        prelude: &mut layout::PreludeLayoutState<'data, Self>,
        sizes: &mut OutputSectionPartMap<u64>,
        header_info: &layout::HeaderInfo,
        _program_segments: &ProgramSegments<Self::ProgramSegmentDef>,
        output_sections: &OutputSections<Self>,
        _resources: &layout::FinaliseSizesResources<'data, '_, Self>,
        _args: &Self::Args,
    ) {
        sizes.increment(crate::part_id::FILE_HEADER, u64::from(C::FILE_HEADER_SIZE));

        sizes.increment(
            part_id::PROGRAM_HEADERS,
            program_headers_size::<C>(header_info),
        );

        sizes.increment(
            part_id::SECTION_HEADERS,
            section_headers_size::<C>(header_info),
        );

        let regular_strtab_size = output_sections
            .ids_with_info()
            .filter(|(id, _info)| output_sections.output_index_of_section(*id).is_some())
            .map(|(_id, info)| {
                if let SectionKind::Primary(identity) = info.kind {
                    identity.section_name().len() as u64 + 1
                } else {
                    0
                }
            })
            .sum::<u64>();

        prelude.format_specific.shstrtab_size =
            regular_strtab_size + header_info.partial_link_section_name_bytes;

        sizes.increment(part_id::SHSTRTAB, prelude.format_specific.shstrtab_size);
    }

    fn copy_relocate_symbol<'scope, 'data>(
        state: &mut layout::DynamicLayoutState<Elf<C>>,
        symbol_id: SymbolId,
        resources: &layout::GraphResources<'data, 'scope, Elf<C>>,
    ) -> Result {
        let symbol = state
            .object
            .symbol(state.symbol_id_range().id_to_input(symbol_id))?;

        if symbol.visibility() == Visibility::Protected {
            bail!(
                "Cannot create copy relocation for protected symbol: {}",
                resources.symbol_debug(symbol_id)
            );
        }

        // Note, we're a shared object, so this is the address relative to the load address of the
        // shared object, not an offset within a section like with regular input objects. That means
        // that we don't need to take the section into account.
        let address = symbol.value();

        let info = state
            .format_specific
            .copy_relocations
            .entry(address)
            .or_insert_with(|| CopyRelocationInfo::new(symbol_id, symbol.is_weak(), symbol.size()));

        info.add_symbol(symbol_id, symbol.is_weak(), symbol.size(), resources);

        Ok(())
    }

    fn finalise_copy_relocations<'data>(
        group_states: &mut [layout::GroupState<'data, Self>],
        symbol_db: &SymbolDb<'data, Self>,
        symbol_flags: &AtomicPerSymbolFlags,
    ) -> Result {
        finalise_copy_relocations(group_states, symbol_db, symbol_flags)
    }

    fn take_dynsym_index(
        memory_offsets: &mut OutputSectionPartMap<u64>,
        section_layouts: &OutputSectionMap<OutputRecordLayout>,
    ) -> Result<u32> {
        let index = u32::try_from(
            (memory_offsets.get(part_id::DYNSYM)
                - section_layouts.get(output_section_id::DYNSYM).mem_offset)
                / C::SYMTAB_ENTRY_SIZE,
        )
        .context("Too many dynamic symbols")?;
        memory_offsets.increment(part_id::DYNSYM, C::SYMTAB_ENTRY_SIZE);
        Ok(index)
    }

    fn build_output_order_and_program_segments<'data>(
        custom: &CustomSectionIds,
        output_kind: OutputKind,
        output_sections: &OutputSections<'data, Self>,
        secondary: &OutputSectionMap<Vec<OutputSectionId>>,
        location_counters: &[crate::layout_rules::LocationCounter<'data>],
    ) -> (OutputOrder<'data>, ProgramSegments<Self::ProgramSegmentDef>) {
        let mut builder = OutputOrderBuilder::<Self>::new(
            Self::program_segment_defs().to_vec(),
            output_kind,
            output_sections,
            secondary,
            false,
            location_counters,
        );
        for id in default_output_order(custom) {
            builder.add_section(id);
        }
        builder.build()
    }

    fn build_output_order_with_inserts<'data>(
        custom: &CustomSectionIds,
        output_kind: OutputKind,
        output_sections: &OutputSections<'data, Self>,
        secondary: &OutputSectionMap<Vec<OutputSectionId>>,
        location_counters: &[crate::layout_rules::LocationCounter<'data>],
        linker_scripts: &[&SequencedLinkerScript<'data, Self>],
        keep_sections: &OutputSectionMap<bool>,
        args: &Self::Args,
    ) -> Result<(OutputOrder<'data>, ProgramSegments<Self::ProgramSegmentDef>)> {
        let mut order: Vec<_> = default_output_order(custom).collect();
        let mut moved = Vec::new();
        let mut inserted_sections = HashSet::default();
        let arch = args.architecture();
        for ins in linker_scripts
            .iter()
            .flat_map(|s| &s.parsed.insert_sections)
        {
            // As in LLD, look up the first match in the current order. An
            // earlier INSERT may have moved another section with the same name.
            for &section in &ins.sections {
                let name = output_sections.name(section);
                if let Some(pos) = order
                    .iter()
                    .position(|&id| output_sections.name(id) == name)
                {
                    let id = order.remove(pos);
                    inserted_sections.insert(id);
                    moved.push(id);
                }
            }
            let target = SectionName(ins.directive.section);
            let pos = order
                .iter()
                .position(|&id| {
                    output_sections.name(id) == Some(target)
                        && (is_synthetic_insert_target(id, arch)
                            || *keep_sections.get(id)
                            || output_sections
                                .output_info(id)
                                .location_info
                                .as_ref()
                                .is_some_and(|l| l.from_script))
                })
                .with_context(|| format!("INSERT target section `{target}` not found"))?;
            let index =
                pos + usize::from(ins.directive.position == linker_script::InsertPosition::After);
            order.splice(index..index, moved.drain(..));
        }

        // Keep synthetic RELRO_PADDING attached to the end of the last kept
        // real RELRO section so `INSERT AFTER .got` does not orphan it into a
        // second PT_GNU_RELRO segment.
        let relro_def = ProgramSegmentDef {
            segment_type: pt::GNU_RELRO,
            segment_flags: pf::READABLE,
        };
        let is_real_relro = |id: OutputSectionId| {
            id != output_section_id::RELRO_PADDING
                && *keep_sections.get(id)
                && !output_sections
                    .output_info(id)
                    .section_attributes
                    .occupies_only_tls_address_space()
                && output_sections.should_include_in_segment(id, relro_def)
        };
        if args.relro
            && order.iter().copied().any(is_real_relro)
            && let Some(pad_pos) = order
                .iter()
                .position(|&id| id == output_section_id::RELRO_PADDING)
        {
            let pad = order.remove(pad_pos);
            let mut insert_pos = order
                .iter()
                .copied()
                .rposition(is_real_relro)
                .expect("checked above")
                + 1;
            // Move past trailing TLS-only sections in RELRO (e.g. .tbss) so
            // RELRO_PADDING is placed after them instead of splitting PT_TLS.
            for (idx, &id) in order.iter().enumerate().skip(insert_pos) {
                let attrs = output_sections.output_info(id).section_attributes;
                if !*keep_sections.get(id) || !attrs.is_alloc() {
                    continue;
                }
                if attrs.occupies_only_tls_address_space() {
                    insert_pos = idx + 1;
                } else {
                    break;
                }
            }
            order.insert(insert_pos, pad);
        }

        let segment_defs: Vec<_> = Self::program_segment_defs()
            .iter()
            .copied()
            .filter(|def| args.relro || def.segment_type != pt::GNU_RELRO)
            .collect();
        let mut builder = OutputOrderBuilder::<Self>::new(
            segment_defs,
            output_kind,
            output_sections,
            secondary,
            false,
            location_counters,
        );
        for id in order {
            let attrs = output_sections.output_info(id).section_attributes;
            let kept = *keep_sections.get(id);
            let is_custom_or_moved = id.is_custom::<Self>() || inserted_sections.contains(&id);
            let unmapped_nonalloc = is_custom_or_moved
                && !attrs.is_alloc()
                && id != output_section_id::RISCV_ATTRIBUTES;

            if (!id.is_header::<Self>() && !kept) || unmapped_nonalloc {
                builder.add_unmapped_section(id);
                continue;
            }

            let is_load_section =
                kept && attrs.is_alloc() && !attrs.occupies_only_tls_address_space();
            if is_load_section && !attrs.is_no_bits() {
                builder.end_nobits_load_segments_for(id);
            }
            builder.add_section(id);
            if is_load_section && attrs.is_no_bits() {
                builder.mark_load_segments_nobits();
            }
        }
        Ok(builder.build())
    }

    fn build_output_order_with_phdrs_table<'data>(
        custom: &CustomSectionIds,
        output_kind: OutputKind,
        output_sections: &OutputSections<'data, Self>,
        secondary: &OutputSectionMap<Vec<OutputSectionId>>,
        linker_scripts: &[&SequencedLinkerScript<'data, Self>],
        location_counters: &[crate::layout_rules::LocationCounter<'data>],
    ) -> Result<(OutputOrder<'data>, ProgramSegments<Self::ProgramSegmentDef>)> {
        let mut builder = OutputOrderBuilder::<Self>::new(
            Self::program_segment_defs().to_vec(),
            output_kind,
            output_sections,
            secondary,
            true,
            location_counters,
        );

        let mut segments_map = HashMap::new();
        let mut ordered_sections = Vec::new();
        let mut segment_entries = Vec::new();

        let mut num_phdrs = 0;
        let mut has_filehdr = false;
        let mut load_without_hdrs = false;
        let mut has_headers = false;

        for script in linker_scripts {
            num_phdrs += script.parsed.program_headers.len();
            for phdr in &script.parsed.program_headers {
                has_headers = has_headers || phdr.has_filehdr || phdr.has_phdrs;
                let ptype = expression_eval::evaluate_const(&phdr.ptype)? as u32;
                if ptype == pt::LOAD.0 {
                    if phdr.has_filehdr || phdr.has_phdrs {
                        if load_without_hdrs {
                            bail!(
                                "PHDRS and FILEHDR are not supported when prior PT_LOAD headers lack them"
                            );
                        }
                    } else {
                        load_without_hdrs = true;
                    }
                }
                let flags = phdr
                    .flags
                    .as_ref()
                    .map(|f| expression_eval::evaluate_const(f).map(|c| c as u32))
                    .transpose()?
                    .unwrap_or({
                        if phdr.has_filehdr || phdr.has_phdrs {
                            pf::READABLE.0
                        } else {
                            0
                        }
                    });

                let id = builder.add_custom_segment(
                    <ProgramSegmentDef as platform::ProgramSegmentDef>::from_linker_script(
                        ptype, flags,
                    ),
                );
                has_filehdr = has_filehdr || phdr.has_filehdr;
                segment_entries.push(SegmentEntry {
                    id,
                    ptype,
                    flags,
                    is_emitted: phdr.has_filehdr || phdr.has_phdrs,
                    has_explicit_flags: phdr.flags.is_some(),
                    has_filehdr: phdr.has_filehdr,
                    has_phdrs: phdr.has_phdrs,
                });
                segments_map.insert(phdr.name, id);
            }

            let mut prev_phdrs: &[&[u8]] = &[];
            for id in &script.parsed.ordered_sections {
                let info = output_sections.section_infos.get(*id);
                if !info.phdrs.is_empty() {
                    prev_phdrs = &info.phdrs;
                }
                let phdrs = if !info.phdrs.is_empty() {
                    info.phdrs.as_slice()
                } else if info.section_attributes.is_alloc() {
                    prev_phdrs
                } else {
                    &[]
                };
                for phdr in phdrs {
                    if *phdr == b"NONE" {
                        continue;
                    }
                    let segment = segments_map.get(*phdr).with_context(|| {
                        format!(
                            "Section {} assigned to non-existent phdr `{}`",
                            output_sections.display_name(*id),
                            String::from_utf8_lossy(phdr)
                        )
                    })?;
                    let entry = &mut segment_entries[segment.as_usize()];
                    if !info.section_attributes.is_alloc() {
                        continue;
                    }
                    entry.is_emitted = true;
                    if !matches!(SegmentType(entry.ptype), pt::LOAD | pt::PHDR)
                        && (entry.has_filehdr || entry.has_phdrs)
                    {
                        bail!(
                            "Non-load segment {} includes file header and/or program header",
                            segment.as_usize()
                        );
                    }
                    if entry.has_explicit_flags {
                        continue;
                    }
                    entry.flags |=
                        Self::get_segment_flags_for_section(&info.section_attributes.flags);
                    builder.get_segment_mut(*segment).segment_flags |= SegmentFlags(entry.flags);
                }
                ordered_sections.push((*id, phdrs));
            }
        }

        let mut first_load = None;
        let mut starts = vec![None; num_phdrs];
        let mut ends = vec![None; num_phdrs];
        let mut first_exec: Option<ProgramSegmentId> = None;
        let mut first_rw: Option<ProgramSegmentId> = None;
        let mut first_ro: Option<ProgramSegmentId> = None;

        for (pos, &(id, phdrs)) in ordered_sections.iter().enumerate() {
            let info = output_sections.section_infos.get(id);
            for &phdr_name in phdrs {
                let Some(id) = segments_map.get(phdr_name) else {
                    continue;
                };
                let seg_idx = id.as_usize();
                let entry = segment_entries[seg_idx];
                if !info.section_attributes.is_alloc() {
                    continue;
                }
                if entry.ptype == pt::LOAD.0 && first_load.is_none() {
                    first_load = Some(*id);
                }
                if starts[seg_idx].is_none() {
                    starts[seg_idx] = Some(pos);
                }
                ends[seg_idx] = Some(pos);
                if entry.ptype == pt::LOAD.0 {
                    if (entry.flags & pf::EXECUTABLE.0) != 0
                        && first_exec.is_none_or(|e| {
                            segment_entries[e.as_usize()].flags & pf::WRITABLE.0 != 0
                        })
                    {
                        first_exec = Some(*id);
                    }
                    if (entry.flags & pf::WRITABLE.0) != 0
                        && first_rw.is_none_or(|e| {
                            segment_entries[e.as_usize()].flags & pf::EXECUTABLE.0 != 0
                        })
                    {
                        first_rw = Some(*id);
                    }
                    if (entry.flags & pf::WRITABLE.0) == 0
                        && (entry.flags & pf::EXECUTABLE.0) == 0
                        && first_ro.is_none()
                    {
                        first_ro = Some(*id);
                    }
                }
            }
        }

        if first_load.is_none() {
            bail!("Missing LOAD PHDR in linker script");
        }

        let update_flags = |builder: &mut OutputOrderBuilder<Self>,
                            sections: &[OutputSectionId],
                            segment: ProgramSegmentId| {
            if segment_entries[segment.as_usize()].has_explicit_flags {
                return;
            }
            for &section_id in sections {
                let info = output_sections.section_infos.get(section_id);
                let flags = Self::get_segment_flags_for_section(&info.section_attributes.flags);
                builder.get_segment_mut(segment).segment_flags |= SegmentFlags(flags);
            }
        };

        builder.set_custom_phdrs_include_headers(has_headers);

        for (pos, &(section_id, _)) in ordered_sections.iter().enumerate() {
            if pos == 0 {
                let mut header_events = Vec::new();

                for (seg_idx, segment) in starts.iter().enumerate().take(num_phdrs) {
                    let entry = segment_entries[seg_idx];
                    let seg_id = ProgramSegmentId::new(seg_idx);
                    if entry.has_filehdr {
                        header_events.push((0, seg_id));
                        if ends[seg_idx].is_none() && !entry.has_phdrs {
                            header_events.push((1, seg_id));
                        }
                    } else if entry.has_phdrs {
                        header_events.push((2, seg_id));
                    } else if *segment == Some(pos) {
                        header_events.push((4, seg_id));
                    }
                    if ends[seg_idx].is_none() && entry.has_phdrs {
                        header_events.push((3, seg_id));
                    }
                }

                header_events.sort_by_key(|&(cat, _)| cat);
                let mut it = header_events.into_iter().peekable();

                while let Some((_, seg_id)) = it.next_if(|&(cat, _)| cat == 0) {
                    builder.push_event(OrderEvent::SegmentStart(seg_id));
                }
                builder.push_event(OrderEvent::Section(crate::output_section_id::FILE_HEADER));
                while let Some((_, seg_id)) = it.next_if(|&(cat, _)| cat == 1) {
                    builder.push_event(OrderEvent::SegmentEnd(seg_id));
                }
                while let Some((_, seg_id)) = it.next_if(|&(cat, _)| cat == 2) {
                    builder.push_event(OrderEvent::SegmentStart(seg_id));
                }
                builder.push_event(OrderEvent::Section(output_section_id::PROGRAM_HEADERS));
                while let Some((_, seg_id)) = it.next_if(|&(cat, _)| cat == 3) {
                    builder.push_event(OrderEvent::SegmentEnd(seg_id));
                }
                let sec_info = output_sections.output_info(section_id);
                if let Some(ref loc_info) = sec_info.location_info {
                    let (_, lc_stop) = loc_info.location_counters;
                    builder.emit_location_counters_up_to(lc_stop);
                }
                for (_, seg_id) in it {
                    builder.push_event(OrderEvent::SegmentStart(seg_id));
                }
            } else {
                let sec_info = output_sections.output_info(section_id);
                if let Some(ref loc_info) = sec_info.location_info {
                    let (_, lc_stop) = loc_info.location_counters;
                    builder.emit_location_counters_up_to(lc_stop);
                }
                for (seg_idx, segment) in starts.iter().enumerate().take(num_phdrs) {
                    let entry = segment_entries[seg_idx];
                    if *segment == Some(pos) && !entry.has_filehdr && !entry.has_phdrs {
                        builder
                            .push_event(OrderEvent::SegmentStart(ProgramSegmentId::new(seg_idx)));
                    }
                }
            }

            builder.add_section(section_id);

            for (seg_idx, segment) in ends.iter().enumerate().take(num_phdrs) {
                if *segment == Some(pos) {
                    let seg_id = ProgramSegmentId::new(seg_idx);
                    if Some(seg_id) == first_exec.or(first_load) {
                        update_flags(&mut builder, &custom.exec, seg_id);
                        builder.add_sections(&custom.exec);
                    }
                    if Some(seg_id) == first_rw.or(first_load) {
                        update_flags(&mut builder, &custom.tdata, seg_id);
                        update_flags(&mut builder, &custom.tbss, seg_id);
                        update_flags(&mut builder, &custom.data, seg_id);
                        update_flags(&mut builder, &custom.bss, seg_id);
                        builder.add_sections(&custom.tdata);
                        builder.add_sections(&custom.tbss);
                        builder.add_sections(&custom.data);
                        builder.add_sections(&custom.bss);
                    }
                    if Some(seg_id) == first_ro.or(first_load) {
                        update_flags(&mut builder, &custom.ro, seg_id);
                        builder.add_sections(&custom.ro);
                    }
                    builder.push_event(OrderEvent::SegmentEnd(seg_id));
                }
            }
        }

        for &id in &custom.nonalloc {
            if id != output_section_id::RISCV_ATTRIBUTES {
                builder.add_section(id);
            }
        }

        for segment in segment_entries {
            if !segment.is_emitted {
                builder.push_event(OrderEvent::SegmentStart(segment.id));
                builder.push_event(OrderEvent::SegmentEnd(segment.id));
            }
        }

        let riscv_segment = builder.add_custom_segment(
            <ProgramSegmentDef as platform::ProgramSegmentDef>::from_linker_script(
                pt::RISCV_ATTRIBUTES.0,
                pf::READABLE.0,
            ),
        );
        builder.push_event(OrderEvent::SegmentStart(riscv_segment));
        builder.add_section(output_section_id::RISCV_ATTRIBUTES);
        builder.push_event(OrderEvent::SegmentEnd(riscv_segment));

        builder.add_section(output_section_id::SECTION_HEADERS);

        Ok(builder.build())
    }

    fn build_output_order_with_section_table<'data>(
        custom: &CustomSectionIds,
        output_kind: OutputKind,
        output_sections: &OutputSections<'data, Self>,
        secondary: &OutputSectionMap<Vec<OutputSectionId>>,
        linker_scripts: &[&SequencedLinkerScript<'data, Self>],
        location_counters: &[crate::layout_rules::LocationCounter<'data>],
    ) -> Result<(OutputOrder<'data>, ProgramSegments<Self::ProgramSegmentDef>)> {
        let mut builder = OutputOrderBuilder::<Self>::new(
            Self::program_segment_defs().to_vec(),
            output_kind,
            output_sections,
            secondary,
            false,
            location_counters,
        );
        builder.set_has_custom_layout(true);

        let mut ordered_sections = Vec::new();
        let mut first_alloc = None;
        let mut last_ro = None;
        let mut last_exec = None;
        let mut last_rw = None;
        let mut first_rw = None;
        let mut first_rw_after_exec = None;
        let mut last_tdata = None;
        let mut first_tbss = None;
        let mut last_tbss = None;
        let mut last_data = None;
        let mut first_bss = None;
        let mut last_bss = None;
        let mut has_riscv_attributes = false;

        for script in linker_scripts {
            for &id in &script.parsed.ordered_sections {
                if id == output_section_id::RISCV_ATTRIBUTES {
                    has_riscv_attributes = true;
                }
                let pos = ordered_sections.len();
                let attr = output_sections.section_infos.get(id).section_attributes;
                if attr.is_alloc() {
                    first_alloc.get_or_insert(id);
                }
                if attr.is_alloc() && !attr.is_writable() && !attr.is_executable() {
                    last_ro = Some(pos);
                }
                if attr.is_executable() {
                    last_exec = Some(pos);
                    first_rw_after_exec = None;
                }
                if attr.is_writable() {
                    last_rw = Some(pos);
                }

                if attr.is_tls() {
                    if attr.is_no_bits() {
                        first_tbss.get_or_insert(pos);
                        last_tbss = Some(pos);
                    } else {
                        last_tdata = Some(pos);
                    }
                } else if attr.is_writable() {
                    first_rw.get_or_insert(pos);
                    if last_exec.is_some() && !attr.is_executable() {
                        first_rw_after_exec.get_or_insert(pos);
                    }
                    if attr.is_no_bits() {
                        first_bss.get_or_insert(pos);
                        last_bss = Some(pos);
                    } else {
                        last_data = Some(pos);
                    }
                }
                ordered_sections.push(id);
            }
        }

        #[derive(Copy, Clone, PartialEq, Eq)]
        enum Placement {
            BeforeStart,
            Before(usize),
            After(usize),
            AfterEnd,
        }

        let first_rw_pos = first_rw_after_exec.or(first_rw);
        let has_tls_in_script = last_tdata.is_some() || first_tbss.is_some();
        let has_data_in_script = last_data.is_some() || first_bss.is_some();
        let rw_fallback = last_rw.map_or(Placement::AfterEnd, Placement::After);
        let ro_placement = last_ro
            .or(last_exec)
            .map_or(Placement::BeforeStart, Placement::After);
        let exec_placement = last_exec
            .or(last_ro)
            .map_or(Placement::BeforeStart, Placement::After);

        let (relro_data, non_relro_data): (Vec<_>, Vec<_>) =
            custom.data.iter().copied().partition(|&id| {
                id.opt_built_in_details::<Self>()
                    .is_some_and(|details| details.is_relro)
            });
        let (relro_bss, non_relro_bss): (Vec<_>, Vec<_>) =
            custom.bss.iter().copied().partition(|&id| {
                id.opt_built_in_details::<Self>()
                    .is_some_and(|details| details.is_relro)
            });

        // Each orphan group has one placement. Groups sharing a placement are emitted in the order
        // recorded here: TLS before RELRO, then ordinary data and BSS.
        let mut orphan_groups: Vec<(Placement, &[OutputSectionId])> = Vec::with_capacity(8);
        if let Some(pos) = last_tbss.or(last_tdata) {
            let tdata_placement = first_tbss.map_or(Placement::After(pos), Placement::Before);
            orphan_groups.push((tdata_placement, &custom.tdata));
            orphan_groups.push((Placement::After(pos), &custom.tbss));
        }

        if let Some(pos) = first_rw_pos {
            let placement = Placement::Before(pos);
            if !has_tls_in_script {
                orphan_groups.push((placement, &custom.tdata));
                orphan_groups.push((placement, &custom.tbss));
            }
            orphan_groups.push((placement, &relro_data));
            orphan_groups.push((placement, &relro_bss));
        }

        if let Some(placement) = last_data
            .map(Placement::After)
            .or_else(|| first_bss.map(Placement::Before))
        {
            orphan_groups.push((placement, &non_relro_data));
        }
        if let Some(pos) = last_data.max(last_bss) {
            orphan_groups.push((Placement::After(pos), &non_relro_bss));
        }

        // When one class is absent, its orphans follow the other class's orphans.
        if last_ro.is_none() && last_exec.is_some() {
            orphan_groups.push((exec_placement, &custom.exec));
            orphan_groups.push((ro_placement, &custom.ro));
        } else {
            orphan_groups.push((ro_placement, &custom.ro));
            orphan_groups.push((exec_placement, &custom.exec));
        }

        if first_rw_pos.is_none() {
            if !has_tls_in_script {
                orphan_groups.push((rw_fallback, &custom.tdata));
                orphan_groups.push((rw_fallback, &custom.tbss));
            }
            orphan_groups.push((rw_fallback, &relro_data));
            orphan_groups.push((rw_fallback, &relro_bss));
        }
        if !has_data_in_script {
            orphan_groups.push((rw_fallback, &non_relro_data));
            orphan_groups.push((rw_fallback, &non_relro_bss));
        }

        let emit_orphans = |builder: &mut OutputOrderBuilder<Self>, placement| {
            for &(group_placement, sections) in &orphan_groups {
                if group_placement == placement {
                    builder.add_sections(sections);
                }
            }
        };

        if Self::should_map_file_header(linker_scripts.iter().map(|script| &script.parsed)) {
            builder.add_section(crate::output_section_id::FILE_HEADER);
            builder.add_section(output_section_id::PROGRAM_HEADERS);
        } else {
            // Add header sections without creating a LOAD segment, otherwise we'll end up putting
            // them at the default base address which might cause them to overlap with other
            // content.
            builder.push_event(OrderEvent::Section(crate::output_section_id::FILE_HEADER));
            builder.push_event(OrderEvent::Section(output_section_id::PROGRAM_HEADERS));
        }

        if let Some(first_alloc_id) = first_alloc {
            let sec_info = output_sections.output_info(first_alloc_id);
            if let Some(ref loc_info) = sec_info.location_info {
                let (_, lc_stop) = loc_info.location_counters;
                builder.emit_location_counters_up_to(lc_stop);
            }
        } else if output_sections.has_section_table {
            builder.emit_location_counters_up_to(builder.num_location_counters());
        }
        emit_orphans(&mut builder, Placement::BeforeStart);

        for (pos, &section_id) in ordered_sections.iter().enumerate() {
            emit_orphans(&mut builder, Placement::Before(pos));

            let sec_info = output_sections.output_info(section_id);
            if let Some(ref loc_info) = sec_info.location_info {
                let (_, lc_stop) = loc_info.location_counters;
                builder.emit_location_counters_up_to(lc_stop);
            }
            builder.add_section(section_id);

            emit_orphans(&mut builder, Placement::After(pos));
        }
        emit_orphans(&mut builder, Placement::AfterEnd);

        builder.emit_location_counters_up_to(builder.num_location_counters());

        for &id in &custom.nonalloc {
            if id != output_section_id::RISCV_ATTRIBUTES {
                builder.add_section(id);
            }
        }

        if !has_riscv_attributes {
            builder.add_section(output_section_id::RISCV_ATTRIBUTES);
        }
        builder.add_section(output_section_id::SECTION_HEADERS);

        Ok(builder.build())
    }

    fn will_emit_section_symbol_for_partial_objects(
        output_sections: &OutputSections<Self>,
        section_id: OutputSectionId,
    ) -> bool {
        if !output_sections.will_emit_section(section_id) {
            return false;
        }

        if matches!(
            section_id,
            crate::output_section_id::FILE_HEADER
                | output_section_id::PROGRAM_HEADERS
                | output_section_id::SECTION_HEADERS
        ) {
            return false;
        }

        let section_attr = output_sections.output_info(section_id).section_attributes;
        let segment_type = section_id
            .opt_built_in_details::<Elf<C>>()
            .and_then(|d| d.target_segment_type)
            .unwrap_or(linker_utils::elf::pt::LOAD);
        if section_attr.is_null() {
            false
        } else {
            let type_id = section_attr.ty();
            !type_id.is_rela()
                && !type_id.is_rel()
                && !type_id.is_symtab()
                && !type_id.is_strtab()
                && segment_type == linker_utils::elf::pt::LOAD
        }
    }

    fn lookup_for_partial_link(
        section_name: &[u8],
        section: &Self::SectionHeader,
        args: &Self::Args,
    ) -> SectionRuleOutcome {
        if section.is_group() || section.is_group_header() {
            return SectionRuleOutcome::Section(crate::layout_rules::SectionOutputInfo::regular(
                output_section_id::PARTIAL_LINKING_SINGLETONS,
            ));
        }

        if section_name.is_empty() {
            if section.should_exclude() {
                return SectionRuleOutcome::Discard;
            }
            return crate::layout_rules::unnamed_section_output::<Elf<C>>(section);
        }

        match section_name {
            secnames::STRTAB_SECTION_NAME
            | secnames::SYMTAB_SECTION_NAME
            | secnames::SHSTRTAB_SECTION_NAME
            | secnames::SYMTAB_SHNDX_SECTION_NAME
            | secnames::GROUP_SECTION_NAME => {
                return SectionRuleOutcome::Discard;
            }
            secnames::RISCV_ATTRIBUTES_SECTION_NAME => return SectionRuleOutcome::RiscVAttribute,
            secnames::ARM_ATTRIBUTES_SECTION_NAME
                if args.architecture() == Architecture::AArch64 =>
            {
                return SectionRuleOutcome::AArch64Attribute;
            }
            secnames::NOTE_GNU_PROPERTY_SECTION_NAME => return SectionRuleOutcome::NoteGnuProperty,
            secnames::NOTE_ABI_TAG_SECTION_NAME => {
                return SectionRuleOutcome::Section(crate::layout_rules::SectionOutputInfo::keep(
                    output_section_id::NOTE_ABI_TAG,
                ));
            }
            secnames::COMMENT_SECTION_NAME => {
                return SectionRuleOutcome::Section(crate::layout_rules::SectionOutputInfo::keep(
                    output_section_id::COMMENT,
                ));
            }
            secnames::DEBUG_GNU_PUBNAMES | secnames::DEBUG_GNU_PUBTYPES if args.gdb_index => {
                return SectionRuleOutcome::DebugIndex;
            }
            _ => {}
        }

        SectionRuleOutcome::Custom
    }

    fn requires_symtab_shndx(num_sections: usize) -> bool {
        num_sections >= object::elf::SHN_LORESERVE as usize
    }

    fn compute_symtab_shndx_section_size(
        group_sizes: &mut OutputSectionPartMap<u64>,
        total_sizes: &mut OutputSectionPartMap<u64>,
    ) {
        let locals = group_sizes.get(part_id::SYMTAB_LOCAL) / C::SYMTAB_ENTRY_SIZE;
        let globals = group_sizes.get(part_id::SYMTAB_GLOBAL) / C::SYMTAB_ENTRY_SIZE;

        let mut extra_sizes = group_sizes.new_empty_like();
        extra_sizes.increment(
            part_id::SYMTAB_SHNDX_LOCAL,
            locals * SYMTAB_SHNDX_ENTRY_SIZE,
        );
        extra_sizes.increment(
            part_id::SYMTAB_SHNDX_GLOBAL,
            globals * SYMTAB_SHNDX_ENTRY_SIZE,
        );

        group_sizes.merge(&extra_sizes);
        total_sizes.merge(&extra_sizes);
    }

    type GdbIndexScanResult<'data> = crate::gdb_index::GdbIndexScanResult<'data>;

    fn compute_gdb_index_size<'data>(
        groups: &[crate::layout::GroupState<'data, Self>],
    ) -> crate::error::Result<(u64, Option<Self::GdbIndexScanResult<'data>>)> {
        crate::gdb_index::compute_gdb_index_size(groups)
    }

    fn align_load_segment_start(
        _segment_def: Self::ProgramSegmentDef,
        segment_alignment: Alignment,
        file_offset: &mut usize,
        mem_offset: &mut u64,
    ) {
        *mem_offset = segment_alignment.align_modulo(*file_offset as u64, *mem_offset);
    }

    fn default_symtab_entry() -> Self::SymtabEntry {
        Default::default()
    }

    fn get_sizeof_headers(header_info: &layout::HeaderInfo) -> u64 {
        u64::from(C::FILE_HEADER_SIZE) + program_headers_size::<C>(header_info)
    }

    fn handle_debug_index_section<'data>(
        obj: &mut crate::resolution::ResolvedObject<'data, Self>,
        section_index: object::SectionIndex,
        input_section: &'data Self::SectionHeader,
        member: &bumpalo_herd::Member<'data>,
        loaded_metrics: &LoadedMetrics,
    ) -> Result {
        let data = obj
            .common
            .object
            .section_data(input_section, member, loaded_metrics)?;

        obj.format_specific
            .debug_index_sections
            .push(InputDebugIndexSection {
                contents: data,
                section_index,
            });

        Ok(())
    }

    fn new_object_layout_state_ext<'data>(
        input: Self::ResolvedObjectExt<'data>,
    ) -> Self::ObjectLayoutStateExt<'data> {
        ObjectLayoutStateExt {
            debug_index_sections: input.debug_index_sections,
            erratum_sections: input.erratum_sections,
            ..Default::default()
        }
    }

    fn is_allowed_in_archive(kind: crate::file_kind::FileKind) -> bool {
        kind == FileKind::ElfObject
    }

    fn section_identity<'data>(
        file: &Self::File<'data>,
        name: SectionName<'data>,
        section: &Self::SectionHeader,
    ) -> SectionIdentity<'data, Self> {
        let mut identity = ElfSectionIdentity::from_exclude_flag(section.should_exclude());
        let section_type = section.sh_type(LittleEndian);
        if section_type == sht::REL || section_type == sht::RELA {
            let target_index = object::SectionIndex(section.sh_info(LittleEndian) as usize);
            if let Ok(target) = file.section(target_index) {
                identity = identity
                    .with_relocation_target(target.sh_flags(LittleEndian).contains(shf::EXCLUDE));
            }
        }
        SectionIdentity::new(name, identity)
    }

    fn section_identity_from_name<'data>(
        name: SectionName<'data>,
    ) -> Option<SectionIdentity<'data, Self>> {
        Some(SectionIdentity::new(name, ElfSectionIdentity::NONE))
    }

    fn relocation_section(
        relocations: &Self::RelocationSections,
        target_section: object::SectionIndex,
    ) -> Option<object::SectionIndex> {
        relocations.get(target_section)
    }

    fn apply_linker_script_attributes(
        linker_script_attributes: &linker_script::SectionAttributes,
        mut output_attributes: Self::SectionAttributes,
    ) -> Self::SectionAttributes {
        match linker_script_attributes {
            linker_script::SectionAttributes::Noload => {
                output_attributes.ty = sht::NOBITS;
                output_attributes.overrides.has_fixed_type = true;
            }
            linker_script::SectionAttributes::Readonly => {
                output_attributes.overrides.avoid_propagation = shf::WRITE;
            }
            linker_script::SectionAttributes::Dsect
            | linker_script::SectionAttributes::Copy
            | linker_script::SectionAttributes::Info
            | linker_script::SectionAttributes::Overlay => {
                output_attributes.overrides.avoid_propagation = shf::ALLOC;
            }
        }
        output_attributes
    }

    fn adjust_empty_linker_script_section_flags<'data>(
        linker_scripts: &[&SequencedLinkerScript<'data, Self>],
        output_sections: &mut OutputSections<'data, Self>,
        must_keep_sections: &OutputSectionMap<bool>,
    ) {
        let mut effective_flags = OutputSectionMap::from_values(
            output_sections
                .section_infos
                .iter()
                .map(|(_, info)| info.section_attributes.flags)
                .collect(),
        );

        let propagate = |output_sections: &mut OutputSections<'data, Self>,
                         effective_flags: &mut OutputSectionMap<SectionFlags>,
                         ids: &[OutputSectionId],
                         mut flags: SectionFlags,
                         changed: &mut bool| {
            for &id in ids {
                let attrs = &mut output_sections.section_infos.get_mut(id).section_attributes;
                if !id.is_custom::<Self>() || attrs.has_input_sections {
                    flags = attrs.flags;
                } else {
                    let new_flags = flags
                        & (shf::ALLOC | shf::WRITE).without(attrs.overrides.avoid_propagation);
                    if *effective_flags.get(id) != new_flags {
                        *effective_flags.get_mut(id) = new_flags;
                        *changed = true;
                    }
                    if *must_keep_sections.get(id) {
                        attrs.flags = new_flags;
                        if attrs.ty == sht::NULL {
                            attrs.ty = sht::PROGBITS;
                        }
                    }
                }
            }
            flags
        };

        let mut flags = shf::ALLOC;
        let mut ignored = false;
        for script in linker_scripts {
            flags = propagate(
                output_sections,
                &mut effective_flags,
                &script.parsed.ordered_sections,
                flags,
                &mut ignored,
            );
        }

        // Propagate empty INSERT section flags to a fixpoint so forward-chained
        // empty targets (even unkept ones) inherit their resolved anchor's flags.
        let total_inserts: usize = linker_scripts
            .iter()
            .map(|s| s.parsed.insert_sections.len())
            .sum();
        for _ in 0..=total_inserts {
            let mut changed = false;
            for insert in linker_scripts
                .iter()
                .flat_map(|s| &s.parsed.insert_sections)
            {
                let target = SectionName(insert.directive.section);
                if let Some(target_id) = output_sections.section_id_by_name(target) {
                    let target_flags = *effective_flags.get(target_id);
                    propagate(
                        output_sections,
                        &mut effective_flags,
                        &insert.sections,
                        target_flags,
                        &mut changed,
                    );
                }
            }
            if !changed {
                break;
            }
        }
    }
}

// Some synthetic sections are valid anchors before they acquire any content.
fn is_synthetic_insert_target(id: OutputSectionId, arch: Architecture) -> bool {
    match id {
        output_section_id::BSS | output_section_id::GOT | output_section_id::EH_FRAME => true,
        output_section_id::REL_PLT | output_section_id::REL_DYN_RELATIVE => {
            arch == Architecture::I386
        }
        output_section_id::RELA_PLT | output_section_id::RELA_DYN_RELATIVE => {
            arch != Architecture::I386
        }
        _ => false,
    }
}

fn default_output_order(custom: &CustomSectionIds) -> impl Iterator<Item = OutputSectionId> + '_ {
    [
        &[
            crate::output_section_id::FILE_HEADER,
            output_section_id::PROGRAM_HEADERS,
            output_section_id::NOTE_GNU_PROPERTY,
            output_section_id::NOTE_GNU_BUILD_ID,
            output_section_id::INTERP,
            output_section_id::NOTE_ABI_TAG,
            output_section_id::HASH,
            output_section_id::GNU_HASH,
            output_section_id::DYNSYM,
            output_section_id::DYNSTR,
            output_section_id::GNU_VERSION,
            output_section_id::GNU_VERSION_D,
            output_section_id::GNU_VERSION_R,
            output_section_id::RELA_DYN_RELATIVE,
            output_section_id::REL_DYN_RELATIVE,
            output_section_id::RELR_DYN,
            output_section_id::RELA_PLT,
            output_section_id::REL_PLT,
            output_section_id::RODATA,
            output_section_id::EH_FRAME_HDR,
            output_section_id::EH_FRAME,
            output_section_id::SFRAME,
            output_section_id::GCC_EXCEPT_TABLE,
        ][..],
        &custom.ro,
        &[
            output_section_id::PLT_GOT,
            output_section_id::INIT,
            output_section_id::FINI,
        ][..],
        &custom.exec,
        // We want ThunkConfig::primary_function_part_id to be more or less last, since we only
        // support generating thunks before the primary_function_part, not after.
        &[output_section_id::TEXT, output_section_id::TDATA],
        &custom.tdata,
        &[output_section_id::TBSS],
        &custom.tbss,
        &[
            output_section_id::INIT_ARRAY,
            output_section_id::FINI_ARRAY,
            output_section_id::PREINIT_ARRAY,
            output_section_id::DATA_REL_RO,
            output_section_id::DYNAMIC,
            output_section_id::GOT,
            output_section_id::TOC,
            output_section_id::RELRO_PADDING,
            output_section_id::DATA,
        ][..],
        &custom.data,
        &[
            output_section_id::SDATA,
            output_section_id::SBSS,
            output_section_id::BSS,
        ],
        &custom.bss,
        &custom.nonalloc,
        &[
            output_section_id::GDB_INDEX,
            output_section_id::COMMENT,
            output_section_id::RISCV_ATTRIBUTES,
            output_section_id::SHSTRTAB,
            output_section_id::SYMTAB_LOCAL,
            output_section_id::SYMTAB_SHNDX_LOCAL,
            output_section_id::STRTAB,
            output_section_id::PARTIAL_LINKING_SINGLETONS,
            output_section_id::SECTION_HEADERS,
        ][..],
    ]
    .into_iter()
    .flatten()
    .copied()
}

fn validate_tls_layout<C: ElfClass>(layout: &layout::Layout<Elf<C>>) -> Result {
    // compute_segment_layout retains only the last PT_TLS, even if it is empty.
    // Symbols in earlier segments would be relative to the wrong TLS base.
    let tls_segments = layout
        .segment_layouts
        .segments
        .iter()
        .filter(|segment| layout.program_segments.is_tls_segment(segment.id))
        .count();
    if tls_segments > 1 {
        bail!("Multiple PT_TLS segments are not supported");
    }
    Ok(())
}

fn validate_relro_layout<C: ElfClass>(layout: &layout::Layout<Elf<C>>) -> Result {
    let relro_segments = layout
        .segment_layouts
        .segments
        .iter()
        .filter(|segment| {
            layout.program_segments.segment_def(segment.id).segment_type == pt::GNU_RELRO
        })
        .count();
    if relro_segments > 1 {
        bail!("Multiple PT_GNU_RELRO segments are not supported");
    }
    Ok(())
}

fn check_segment_permissions<C: ElfClass>(layout: &layout::Layout<Elf<C>>) -> Result {
    verbose_timing_phase!("Check segment permissions");

    let args = layout.args();

    if args.rwx_segment_report == RwxSegmentReport::Off || args.should_output_partial_object() {
        return Ok(());
    }

    let mut errors = MultiErrorBuilder::new();
    for segment_layout in &layout.segment_layouts.segments {
        if segment_layout.sizes.mem_size == 0 {
            continue;
        }

        let segment = layout.program_segments.segment_def(segment_layout.id);
        let description = match segment.segment_type {
            pt::LOAD
                if segment
                    .segment_flags
                    .contains(pf::READABLE | pf::WRITABLE | pf::EXECUTABLE) =>
            {
                "a LOAD segment with RWX permissions"
            }
            pt::TLS if segment.segment_flags.contains(pf::EXECUTABLE) => {
                "a TLS segment with execute permission"
            }
            _ => continue,
        };

        let message = format!("{} has {description}", args.output().display());
        if args.rwx_segment_report == RwxSegmentReport::Error {
            errors.add_error(error!("{message}"));
        } else {
            args.warning(message);
        }
    }

    errors.emit_errors_if_any()
}

/// Marks the symbol version associated with the dynamic symbol `GLIBC_ABI_DT_RELR` as needed.
/// Referencing the version will cause the binary to error if it's loaded with a glibc that doesn't
/// support relr. glibc will error at startup if we use relr and don't reference the version. If
/// we're not linking against glibc, then the symbol (and version) will be absent. This is not an
/// error and the binary will work fine provided the dynamic loader supports relr.
fn load_glibc_abi_dt_relr_version<C: ElfClass>(
    groups: &mut [layout::GroupState<'_, Elf<C>>],
    symbol_db: &SymbolDb<Elf<C>>,
) -> Result {
    mark_dynamic_symbol_version_as_needed(groups, symbol_db, b"GLIBC_ABI_DT_RELR")?;
    Ok(())
}

fn add_glibc_mark_plt_version_requirement<C: ElfClass>(
    groups: &mut [layout::GroupState<'_, Elf<C>>],
    symbol_db: &SymbolDb<Elf<C>>,
) -> Result {
    // Glibc loaders prior to 2.36 add JUMP_SLOT's addend to the resolved address instead of
    // ignoring it, so we require that, but only if we're linking against glibc.
    if !mark_dynamic_symbol_version_as_needed(groups, symbol_db, b"GLIBC_ABI_DT_X86_64_PLT")?
        && !mark_dynamic_symbol_version_as_needed(groups, symbol_db, b"GLIBC_2.36")?
        && is_linking_against_glibc(groups, symbol_db)
    {
        bail!("-z mark-plt requires libc.so.6 to define GLIBC_ABI_DT_X86_64_PLT or GLIBC_2.36");
    }
    Ok(())
}

/// Returns false if the symbol has no version or doesn't belong to a retained dynamic input.
fn mark_dynamic_symbol_version_as_needed<C: ElfClass>(
    groups: &mut [layout::GroupState<'_, Elf<C>>],
    symbol_db: &SymbolDb<Elf<C>>,
    name: &[u8],
) -> Result<bool> {
    let Some(symbol_id) = symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name)) else {
        return Ok(false);
    };

    let symbol_id = symbol_db.definition(symbol_id);
    let file_id = symbol_db.file_id_for_symbol(symbol_id);

    let layout::FileLayoutState::Dynamic(state) =
        &mut groups[file_id.group()].files[file_id.file()]
    else {
        return Ok(false);
    };

    let symbol_index = state.symbol_id_range.id_to_offset(symbol_id);
    let Some(&version) = state.object.versym.get(symbol_index) else {
        return Ok(false);
    };

    if version.0.get(LittleEndian).index().is_special() {
        return Ok(false);
    }

    state.format_specific.mark_version_as_needed(version)?;

    Ok(true)
}

fn is_linking_against_glibc<C: ElfClass>(
    groups: &[layout::GroupState<'_, Elf<C>>],
    symbol_db: &SymbolDb<Elf<C>>,
) -> bool {
    let Some(symbol_id) =
        symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(b"GLIBC_2.2.5"))
    else {
        return false;
    };

    let symbol_id = symbol_db.definition(symbol_id);
    let file_id = symbol_db.file_id_for_symbol(symbol_id);
    matches!(
        &groups[file_id.group()].files[file_id.file()],
        layout::FileLayoutState::Dynamic(_)
    )
}

impl<'data, C: ElfClass> File<'data, C> {
    fn parse_elf_bytes(data: &'data [u8], is_dynamic: bool) -> Result<Self> {
        let header = C::FileHeader::parse(data)?;
        let endian = header.endian()?;
        let machine = header.e_machine(endian);
        let architecture = crate::arch::Architecture::new::<C>(machine)?;
        let sections = header.sections(endian, data)?;
        let eflags = header.e_flags(endian);

        let mut group_sections = 0..0;
        let mut symbols = SymbolTable::<C>::default();
        let mut versym: &[Versym] = &[];
        let mut verdef = None;
        let mut verdefnum = 0;
        let mut verneed = None;

        // Find all the sections that we're interested in a single scan of the section table so
        // as to avoid multiple scans.
        for (section_index, section) in sections.enumerate() {
            match section.sh_type(endian) {
                sht::GROUP if !is_dynamic => {
                    if group_sections.is_empty() {
                        group_sections.start = section_index.0;
                    }
                    group_sections.end = section_index.0 + 1;
                }
                sht::DYNSYM if is_dynamic => {
                    symbols =
                        SymbolTable::<C>::parse(endian, data, &sections, section_index, section)?;
                }
                sht::SYMTAB if !is_dynamic => {
                    symbols =
                        SymbolTable::<C>::parse(endian, data, &sections, section_index, section)?;
                }
                sht::GNU_VERSYM => {
                    versym = section.data_as_array(endian, data)?;
                }
                sht::GNU_VERDEF => {
                    verdef = section.gnu_verdef(endian, data)?;
                    verdefnum = section.sh_info(endian);
                }
                sht::GNU_VERNEED => {
                    verneed = section.gnu_verneed(endian, data)?;
                }
                _ => {}
            }
        }

        let dynamic_tag_values =
            is_dynamic.then(|| DynamicTagValues::read::<C>(&sections, data, &symbols));

        Ok(Self {
            group_sections,
            arch: architecture,
            data,
            sections,
            symbols,
            versym,
            verdef,
            verdefnum,
            verneed,
            eflags,
            dynamic_tag_values,
        })
    }
}

fn normalize_note_alignment(
    data: &[u8],
    source_alignment: u64,
    target_alignment: u64,
) -> Result<Option<Vec<u8>>> {
    if source_alignment <= target_alignment {
        return Ok(None);
    }

    let source_alignment = crate::alignment::Alignment::new(source_alignment)?;
    let target_alignment = crate::alignment::Alignment::new(target_alignment)?;

    let mut output = Vec::with_capacity(data.len());
    let mut offset = 0;

    while offset < data.len() {
        ensure!(
            data.len() - offset >= 3 * size_of::<u32>(),
            "ELF note is too short"
        );

        let namesz = u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap()) as usize;
        let descsz = u32::from_le_bytes(data[offset + 4..offset + 8].try_into().unwrap()) as usize;

        let name_start = offset + 3 * size_of::<u32>();
        let name_end = name_start
            .checked_add(namesz)
            .ok_or(crate::error!("Invalid ELF note namesz"))?;

        ensure!(name_end <= data.len(), "Invalid ELF note namesz");

        let desc_start = source_alignment.align_up_usize(name_end);
        let desc_end = desc_start
            .checked_add(descsz)
            .ok_or(crate::error!("Invalid ELF note descsz"))?;

        ensure!(desc_end <= data.len(), "Invalid ELF note descsz");

        output.extend_from_slice(&data[offset..name_end]);

        output.resize(target_alignment.align_up_usize(output.len()), 0);
        output.extend_from_slice(&data[desc_start..desc_end]);

        let next_offset = source_alignment.align_up_usize(desc_end);
        if next_offset >= data.len() {
            break;
        }

        output.resize(target_alignment.align_up_usize(output.len()), 0);
        offset = next_offset;
    }

    Ok(Some(output))
}

impl<'data, C: ElfClass> platform::ObjectFile<'data> for File<'data, C> {
    type Platform = Elf<C>;

    fn section_groups(&self) -> Result<Vec<crate::comdat::SectionGroup<'data>>> {
        self.group_sections
            .clone()
            .filter_map(|index| {
                let index = object::SectionIndex(index);
                let header = self
                    .sections
                    .section(index)
                    .expect("Invalid group section index");
                (header.sh_type(LittleEndian) == sht::GROUP).then_some((index, header))
            })
            .map(|(index, header)| {
                if header.sh_link(LittleEndian) as usize != self.symbols.section().0 {
                    bail!("Group {} links to an unsupported symbol table", index.0);
                }

                let symbol = self
                    .symbols
                    .symbol(object::SymbolIndex(header.sh_info(LittleEndian) as usize))?;

                object::read::elf::Sym::name(symbol, LittleEndian, self.symbols.strings())?;

                let words: &[object::endian::U32<LittleEndian>] =
                    header.data_as_array(LittleEndian, self.data)?;

                let Some((flags, members)) = words.split_first() else {
                    bail!("Empty section group {}", index.0)
                };

                let flags = flags.get(LittleEndian);
                if flags & !object::elf::GRP_COMDAT.0 != 0 {
                    bail!("Unsupported section group flags {flags:#x}");
                }

                members.iter().try_for_each(|word| {
                    let member = object::SectionIndex(word.get(LittleEndian) as usize);
                    let section = self.sections.section(member)?;
                    if member.0 == 0
                        || member == index
                        || section.sh_type(LittleEndian) == object::elf::SHT_GROUP
                    {
                        bail!("Invalid member {} of section group {}", member.0, index.0);
                    }
                    if !section.sh_flags(LittleEndian).contains(shf::GROUP) {
                        bail!("Section {} in group {} lacks SHF_GROUP", member.0, index.0);
                    }
                    Ok(())
                })?;

                Ok(crate::comdat::SectionGroup {
                    index: index.into(),
                    signature_symbol: object::SymbolIndex(header.sh_info(LittleEndian) as usize),
                    is_comdat: flags & object::elf::GRP_COMDAT.0 != 0,
                    member_data: members,
                })
            })
            .collect()
    }

    fn parse(input: &InputBytes<'data>, args: &ElfArgs) -> Result<Self> {
        let is_dynamic = input.kind == FileKind::ElfDynamic;

        if let Some(&class) = input.data.get(4) {
            let file_class = object::elf::FileClass(class);
            if file_class != C::FileHeader::CLASS {
                bail!(
                    "`{}` has incompatible ELF class: {file_class:?}, expecting {:?}",
                    input,
                    C::FileHeader::CLASS,
                );
            }
        }

        let file = Self::parse_bytes(input.data, is_dynamic)?;

        if file.arch != args.architecture() {
            bail!(
                "`{}` has incompatible architecture: {}, expecting {}",
                input,
                file.arch,
                args.architecture(),
            )
        }

        Ok(file)
    }

    fn parse_bytes(data: &'data [u8], is_dynamic: bool) -> Result<Self> {
        Self::parse_elf_bytes(data, is_dynamic)
    }

    fn section(&self, index: object::SectionIndex) -> Result<&SectionHeader<C>> {
        Ok(self.sections.section(index)?)
    }

    fn section_by_name(&self, name: &str) -> Option<(object::SectionIndex, &SectionHeader<C>)> {
        self.sections.section_by_name(LittleEndian, name.as_bytes())
    }

    fn section_name(&self, index: object::SectionIndex) -> Result<&'data [u8]> {
        let section = self.sections.section(index)?;
        Ok(self.sections.section_name(LittleEndian, section)?)
    }

    fn section_display_name(&self, index: object::SectionIndex) -> Cow<'data, str> {
        self.section_name(index).map_or_else(
            |_| format!("<index {}>", index.0).into(),
            String::from_utf8_lossy,
        )
    }

    fn raw_section_data(&self, section: &SectionHeader<C>) -> Result<&'data [u8]> {
        Ok(section.data(LittleEndian, self.data)?)
    }

    fn section_data(
        &self,
        section: &SectionHeader<C>,
        member: &bumpalo_herd::Member<'data>,
        loaded_metrics: &LoadedMetrics,
    ) -> Result<&'data [u8]> {
        let data = section.data(LittleEndian, self.data)?;
        loaded_metrics
            .loaded_bytes
            .fetch_add(data.len(), Ordering::Relaxed);

        if let Some((compression, _, _)) = section.compression(LittleEndian, self.data)? {
            loaded_metrics
                .loaded_compressed_bytes
                .fetch_add(data.len(), Ordering::Relaxed);
            let len = self.section_size(section)?;
            let decompressed = member.alloc_slice_fill_default(len as usize);
            decompress_into(
                compression,
                &data[size_of::<CompressionHeaderEntry<C>>()..],
                decompressed,
            )?;
            loaded_metrics
                .decompressed_bytes
                .fetch_add(decompressed.len(), Ordering::Relaxed);
            Ok(decompressed)
        } else {
            Ok(data)
        }
    }

    fn copy_section_data(&self, section: &SectionHeader<C>, out: &mut [u8]) -> Result {
        let data = section.data(LittleEndian, self.data)?;

        if let Some((compression, _, _)) = section.compression(LittleEndian, self.data)? {
            decompress_into(
                compression,
                &data[size_of::<CompressionHeaderEntry<C>>()..],
                out,
            )?;
        } else {
            copy_section_data(data, out);
        }
        Ok(())
    }

    fn section_data_cow(&self, section: &SectionHeader<C>) -> Result<Cow<'data, [u8]>> {
        let data = section.data(LittleEndian, self.data)?;

        if let Some((compression, _, _)) = section.compression(LittleEndian, self.data)? {
            let len = self.section_size(section)?;
            let mut decompressed = vec![0; len as usize];
            decompress_into(
                compression,
                &data[size_of::<CompressionHeaderEntry<C>>()..],
                &mut decompressed,
            )?;
            Ok(Cow::Owned(decompressed))
        } else {
            Ok(Cow::Borrowed(data))
        }
    }

    fn section_size(&self, section: &SectionHeader<C>) -> Result<u64> {
        Ok(section.compression(LittleEndian, self.data)?.map_or_else(
            || section.sh_size(LittleEndian).into(),
            |compression| compression.0.ch_size(LittleEndian).into(),
        ))
    }

    fn section_alignment(&self, section: &SectionHeader<C>) -> Result<u64> {
        Ok(section.compression(LittleEndian, self.data)?.map_or_else(
            || section.sh_addralign(LittleEndian).into(),
            |compression| compression.0.ch_addralign(LittleEndian).into(),
        ))
    }

    fn relocations(
        &self,
        index: object::SectionIndex,
        relocations: &RelocationSections,
    ) -> Result<RelocationList<'data, C>> {
        let Some(section_index) = relocations.get(index) else {
            return Ok(RelocationList::Rela(&[]));
        };
        let section = self.sections.section(section_index)?;
        Ok(
            if let Some((rela, _)) = section.rela(LittleEndian, self.data)? {
                RelocationList::Rela(rela)
            } else if let Some((crel, _)) = section.crel(LittleEndian, self.data)? {
                RelocationList::Crel(crel)
            } else if let Some((rel, _)) = section.rel(LittleEndian, self.data)? {
                RelocationList::Rel(rel)
            } else {
                RelocationList::Rela(&[])
            },
        )
    }

    fn symbol(&self, index: object::SymbolIndex) -> Result<&SymtabEntry<C>> {
        Ok(self.symbols.symbol(index)?)
    }

    fn symbol_name(&self, symbol: &SymtabEntry<C>) -> Result<&'data [u8]> {
        Ok(self.symbols.symbol_name(LittleEndian, symbol)?)
    }

    fn symbol_section(
        &self,
        symbol: &SymtabEntry<C>,
        index: object::SymbolIndex,
    ) -> Result<Option<object::SectionIndex>> {
        let section_index = self.symbols.symbol_section(LittleEndian, symbol, index)?;
        if let Some(section_index) = section_index {
            ensure!(
                section_index.0 < self.sections.len(),
                "Symbol {} has out-of-range section index {}",
                index.0,
                section_index.0
            );
        }
        Ok(section_index)
    }

    fn dynamic_tags(&self) -> Result<&'data [DynamicEntry<C>]> {
        dynamic_tags::<C>(&self.sections, self.data)
    }

    fn parse_relocations(&self) -> Result<RelocationSections> {
        Ok(self
            .sections
            .relocation_sections(LittleEndian, self.symbols.section())?)
    }

    fn num_symbols(&self) -> usize {
        self.symbols.len()
    }

    fn is_dynamic(&self) -> bool {
        self.dynamic_tag_values.is_some()
    }

    fn needed_libraries(&self) -> impl Iterator<Item = Option<&'data [u8]>> {
        self.dynamic_tags()
            .unwrap_or_default()
            .iter()
            .filter(|entry| entry.d_tag(LittleEndian) == object::elf::DT_NEEDED)
            .map(|entry| {
                let offset: u64 = entry.d_val(LittleEndian).into();
                self.symbols.strings().get(offset.try_into().ok()?).ok()
            })
    }

    fn dynamic_tag_values(&self) -> Option<DynamicTagValues<'data>> {
        self.dynamic_tag_values
    }

    fn symbol_version_debug(&self, symbol_index: object::SymbolIndex) -> Option<String> {
        let endian = LittleEndian;
        let versym = self.versym.get(symbol_index.0)?;
        let versym = versym.0.get(endian);
        let is_default = !versym.is_hidden();
        let symbol_version_index = versym.index();
        if let Some((verdefs, string_table_index)) = self.verdef.clone() {
            let strings = self
                .sections
                .strings(endian, self.data, string_table_index)
                .ok()?;
            for r in verdefs {
                let (verdef, aux_iterator) = r.ok()?;
                for aux in aux_iterator {
                    let aux = aux.ok()?;
                    let version_index = verdef.vd_ndx.get(endian);
                    if version_index == symbol_version_index {
                        return Some(format!(
                            "{}{}",
                            if is_default { "@@" } else { "@" },
                            String::from_utf8_lossy(aux.name(endian, strings).ok()?)
                        ));
                    }
                }
            }
        }
        if let Some((verneeds, string_table_index)) = self.verneed.clone() {
            let strings = self
                .sections
                .strings(endian, self.data, string_table_index)
                .ok()?;
            for r in verneeds {
                let (_verneed, aux_iterator) = r.ok()?;
                for aux in aux_iterator {
                    let aux = aux.ok()?;
                    let version_index = aux.vna_other.get(endian);
                    if version_index == symbol_version_index {
                        return Some(format!(
                            "{}{}",
                            if is_default { "@@" } else { "@" },
                            String::from_utf8_lossy(aux.name(endian, strings).ok()?)
                        ));
                    }
                }
            }
        }
        None
    }

    fn section_iter<'a>(&'a self) -> core::slice::Iter<'a, SectionHeader<C>> {
        self.sections.iter()
    }

    fn enumerate_sections(
        &self,
    ) -> impl Iterator<Item = (object::SectionIndex, &SectionHeader<C>)> {
        self.sections.enumerate()
    }

    fn get_version_names(&self) -> Result<VersionNames<'data>> {
        let endian = LittleEndian;

        let mut version_names = vec![None; self.verdefnum as usize + 1];

        // See https://refspecs.linuxfoundation.org/LSB_3.0.0/LSB-PDA/LSB-PDA.junk/symversion.html
        // for information about symbol versioning.

        if let Some((verdefs, string_table_index)) = &self.verdef {
            let strings = self
                .sections
                .strings(endian, self.data, *string_table_index)?;

            for r in verdefs.clone() {
                let (verdef, mut aux_iterator) = r?;
                // Every VERDEF entry should have at least one AUX entry. We currently only care
                // about the first one.
                let aux = aux_iterator.next()?.context("VERDEF with no AUX entry")?;
                let version_index = verdef.vd_ndx.get(endian);
                let name = aux.name(endian, strings)?;

                *version_names
                    .get_mut(usize::from(version_index))
                    .with_context(|| format!("Invalid version index {version_index}"))? =
                    Some(name);
            }
        }

        Ok(VersionNames {
            names: version_names,
        })
    }

    fn get_symbol_name_and_version(
        &self,
        symbol: &SymtabEntry<C>,
        local_index: usize,
        version_names: &VersionNames<'data>,
    ) -> Result<RawSymbolName<'data>> {
        let name_bytes = self.symbol_name(symbol)?;

        let is_default;
        let version_name;

        if let Some(versym) = self.versym.get(local_index) {
            let versym = versym.0.get(LittleEndian);
            is_default = !versym.is_hidden();
            let version_index = versym.index();
            version_name = version_names
                .names
                .get(usize::from(version_index))
                .copied()
                .flatten();
        } else {
            is_default = true;
            version_name = None;
        }

        Ok(RawSymbolName {
            name: name_bytes,
            version_name,
            is_default,
        })
    }

    fn symbols_iter(&self) -> impl Iterator<Item = &SymtabEntry<C>> {
        self.symbols.iter()
    }

    fn verneed_table(&self) -> Result<VerneedTable<'data>> {
        VerneedTable::new(self)
    }

    fn num_sections(&self) -> usize {
        self.sections.len()
    }

    fn process_gnu_note_section(
        &self,
        state: &mut ObjectLayoutStateExt<'data, C>,
        section_index: object::SectionIndex,
    ) -> Result {
        let section = self.section(section_index)?;
        let e = LittleEndian;

        if section.sh_type(e) != object::elf::SHT_NOTE {
            return Ok(());
        }

        let section_data = section.data(e, self.data)?;
        let section_alignment: u64 = section.sh_addralign(e).into();

        let normalized_data =
            normalize_note_alignment(section_data, section_alignment, C::ADDRESS_SIZE)?;

        let note_data = normalized_data.as_deref().unwrap_or(section_data);

        let note_alignment = section_alignment.clamp(4, C::ADDRESS_SIZE);

        let note_alignment =
            <<C::FileHeader as object::read::elf::FileHeader>::Word as ElfWord>::from_u64(
                note_alignment,
            )?;

        let notes =
            object::read::elf::NoteIterator::<C::FileHeader>::new(e, note_alignment, note_data)?;

        for note in notes {
            for gnu_property in note?
                .gnu_properties(e)
                .context("Invalid type of .note.gnu.property")?
            {
                let gnu_property = gnu_property?;

                let ptype = gnu_property.pr_type();
                let data = gnu_property.pr_data();

                if ptype == object::elf::GNU_PROPERTY_AARCH64_FEATURE_PAUTH {
                    ensure!(
                        data.len() == 2 * size_of::<u64>(),
                        "Invalid AArch64 PAuth GNU property size"
                    );

                    let platform = u64::from_le_bytes(data[..8].try_into().unwrap());
                    let version = u64::from_le_bytes(data[8..16].try_into().unwrap());

                    state.gnu_property_notes.push(crate::elf::GnuProperty {
                        ptype,
                        data: GnuPropertyData::AArch64PAuth(AArch64PAuth { platform, version }),
                    });
                    continue;
                }

                // Other supported GNU properties currently have 4-byte payloads.
                if data.len() != size_of::<u32>() {
                    continue;
                }

                state.gnu_property_notes.push(crate::elf::GnuProperty {
                    ptype,
                    data: GnuPropertyData::U32(gnu_property.data_u32(e)?),
                });
            }
        }

        Ok(())
    }

    fn symbol_versions(&self) -> &[Versym] {
        self.versym
    }

    fn dynamic_symbol_used(
        &self,
        symbol_index: object::SymbolIndex,
        file: &mut layout::DynamicLayoutState<'data, Elf<C>>,
    ) -> Result {
        if let Some(version_index) = self.versym.get(symbol_index.0) {
            file.format_specific
                .mark_version_as_needed(*version_index)?;
        }

        Ok(())
    }

    fn finalise_sizes_dynamic(
        &self,
        lib_name: &[u8],
        state: &mut DynamicLayoutStateExt<'data, C>,
        mem_sizes: &mut OutputSectionPartMap<u64>,
    ) -> Result {
        let e = LittleEndian;
        let mut version_count = 0;

        if let Some((mut verdef_iterator, link)) = self.verdef.clone() {
            let defs = verdef_iterator.clone();

            let strings = self.sections.strings(e, self.data, link)?;
            let mut base_size = 0;
            while let Some((verdef, mut aux_iterator)) = verdef_iterator.next()? {
                let version_index = verdef.vd_ndx.get(e);

                if version_index == object::elf::VER_NDX_LOCAL {
                    bail!("Invalid version index");
                }

                let flags = verdef.vd_flags.get(e);
                let is_base = flags.contains(object::elf::VER_FLG_BASE);

                // Keep the base version and any versions that are referenced.
                let needed = is_base
                    || *state
                        .symbol_versions_needed
                        .get(usize::from(version_index - object::elf::VER_NDX_GLOBAL))
                        .context("Invalid version index")?;

                if needed {
                    // For the base version, we use the lib_name rather than the version name from
                    // the input file. This matches what GNU ld appears to do. Also, if we don't do
                    // this, then the C runtime hits an assertion failure, because it expects to be
                    // able to find a DT_NEEDED entry that matches the base name of a version.
                    let name = if is_base {
                        lib_name
                    } else {
                        // Every VERDEF entry should have at least one AUX entry.
                        let aux = aux_iterator.next()?.context("VERDEF with no AUX entry")?;
                        aux.name(e, strings)?
                    };

                    let name_size = name.len() as u64 + 1;

                    if is_base {
                        // The base version doesn't count as a version, so we don't increment
                        // version_count here. We emit it as a Verneed, whereas the actual versions
                        // are emitted as Vernaux.
                        base_size = name_size;
                    } else {
                        mem_sizes.increment(part_id::DYNSTR, name_size);
                        version_count += 1;
                    }
                }
            }

            if version_count > 0 {
                mem_sizes.increment(part_id::DYNSTR, base_size);
                mem_sizes.increment(part_id::GNU_VERSION_R, version_need_size(version_count));

                state.verneed_info = Some(VerneedInfo {
                    defs,
                    string_table_index: link,
                    version_count,
                });
            }
        }

        Ok(())
    }

    fn apply_non_addressable_indexes_dynamic(
        &self,
        indexes: &mut NonAddressableIndexes,
        counts: &mut NonAddressableCounts,
        state: &mut DynamicLayoutStateExt<'_, C>,
    ) -> Result {
        state.non_addressable_indexes = *indexes;
        if let Some(info) = state.verneed_info.as_ref()
            && info.version_count > 0
        {
            counts.verneed_count += 1;
            indexes.next_gnu_version_r_index = indexes
                .next_gnu_version_r_index
                .checked_offset(info.version_count)
                .context("Symbol versions overflowed 2**16")?;
        }
        Ok(())
    }

    fn should_enforce_undefined(
        &self,
        resources: &layout::GraphResources<'data, '_, Elf<C>>,
    ) -> bool {
        let is_executable = resources.symbol_db.output_kind.is_executable();

        !resources.symbol_db. args.allow_shlib_undefined
            && is_executable
            // Like lld, our behaviour for --no-allow-shlib-undefined is to only report errors for
            // shared objects that have all their dependencies in the link. This is in contrast to
            // GNU ld which recursively loads all transitive dependencies of shared objects and
            // checks our shared object against those.
            && has_complete_deps(self, resources)
    }

    fn symbol_offset_in_section(
        &self,
        symbol: &<Self::Platform as Platform>::SymtabEntry,
        _section_index: object::SectionIndex,
    ) -> Result<u64> {
        Ok(symbol.value())
    }
}

impl<C: ElfClass> DynamicLayoutStateExt<'_, C> {
    /// Marks the specified version as needed, provided it's not a local or global version.
    fn mark_version_as_needed(&mut self, version_index: Versym) -> Result {
        let version_index = version_index.0.get(LittleEndian).index();

        // Versions 0 and 1 are local and global. We care about the versions after that.
        if !version_index.is_special() {
            *self
                .symbol_versions_needed
                .get_mut(usize::from(version_index - object::elf::VER_NDX_GLOBAL))
                .with_context(|| format!("Invalid symbol version index {version_index}"))? = true;
        }
        Ok(())
    }
}

fn process_eh_frame_relocations<
    'data,
    C: ElfClass,
    A: Arch<Platform = Elf<C>>,
    R: Relocation<Platform = Elf<C>>,
>(
    object: &mut layout::ObjectLayoutState<'data, Elf<C>>,
    common: &mut layout::CommonGroupState<'data, Elf<C>>,
    eh_frame_section_index: object::SectionIndex,
    frame_index_offset: usize,
    cie_index_offset: usize,
    data: &'data [u8],
    relocations: &R::Sequence<'data>,
) -> Result<EhFrameEntries<'data, R>> {
    let mut rel_iter = relocations.rel_iter().enumerate().peekable();
    let mut records = EhFrameRecords::new(data);
    let mut entries = EhFrameEntries::default();

    while let Some(record) = records.next()? {
        let offset = record.range.start;
        let next_offset = record.range.end;
        let size = record.range.len();

        if record.cie_id == 0 {
            // This is a CIE. We only keep it if an FDE that we load references it, so we hold on to
            // its relocations until then.
            let rel_start_index = rel_iter.peek().map_or(0, |(i, _)| *i);
            let mut rel_end_index = rel_start_index;
            while let Some((rel_index, rel)) = rel_iter.peek() {
                let rel_offset = rel.offset();
                if rel_offset >= next_offset as u64 {
                    // This relocation belongs to the next entry.
                    break;
                }
                rel_end_index = rel_index + 1;
                rel_iter.next();
            }

            entries.cies.push(CieAtOffset {
                offset: offset as u32,
                eh_frame_section_index,
                cie: Cie {
                    bytes: &data[offset..next_offset],
                },
                relocations: relocations.subsequence(rel_start_index..rel_end_index),
                loaded: false,
                frames_before: (frame_index_offset + entries.frames.len()) as u32,
                dynamic_relocations: DynamicRelocationSizes::default(),
            });
        } else {
            // This is an FDE
            let mut section_index = None;
            let rel_start_index = rel_iter.peek().map_or(0, |(i, _)| *i);
            let mut rel_end_index = 0;

            while let Some((rel_index, rel)) = rel_iter.peek() {
                let rel_offset = rel.offset();
                if rel_offset < next_offset as u64 {
                    if rel_offset < (offset + FDE_PC_BEGIN_OFFSET) as u64 {
                        bail!(
                            "Unsupported .eh_frame relocation {} at {rel_offset:#x} before FDE pc-begin in {}",
                            A::rel_type_to_string(rel.raw_type()),
                            object.input,
                        );
                    }
                    let is_pc_begin = (rel_offset as usize - offset) == FDE_PC_BEGIN_OFFSET;

                    if is_pc_begin && let Some(index) = rel.symbol() {
                        let elf_symbol = object.object.symbol(index)?;
                        section_index = object.object.symbol_section(elf_symbol, index)?;
                    }
                    rel_end_index = rel_index + 1;
                    rel_iter.next();
                } else {
                    break;
                }
            }

            if let Some(section_index) = section_index
                && let Some(unloaded) = object.sections[section_index.0].unloaded_mut()
            {
                // The CIE pointer is relative to its own position and always points backwards, so
                // the CIE is one that we've already seen in this section.
                let input_cie_pos = record
                    .cie_offset()
                    .with_context(|| format!("Invalid .eh_frame in {}", object.input))?;
                let cie_index = entries
                    .cies
                    .iter()
                    .rposition(|cie| cie.offset == input_cie_pos)
                    .with_context(|| {
                        format!(
                            "FDE referenced CIE at {input_cie_pos}, but no CIE at that position in .eh_frame of {}",
                            object.input
                        )
                    })?;

                let frame_index = FrameIndex::from_usize(frame_index_offset + entries.frames.len());

                // Update our unloaded section to point to our new frame. Our frame will then in
                // turn point to whatever the section pointed to before.
                let previous_frame_for_section = unloaded.last_frame_index.replace(frame_index);

                entries.frames.push(ExceptionFrame {
                    relocations: relocations.subsequence(rel_start_index..rel_end_index),
                    frame_size: size as u32,
                    previous_frame_for_section,
                    eh_frame_section_index: eh_frame_section_index.into(),
                    target_section: section_index.into(),
                    cie_index: (cie_index_offset + cie_index) as u32,
                    loaded: false,
                });
            }
        }
    }

    common.format_specific.exception_frame_count += entries.frames.len();

    // Allocate space for any remaining bytes in .eh_frame that aren't large enough to constitute an
    // actual entry. crtend.o has a single u32 equal to 0 as an end marker.
    let remaining = records.remaining();
    if !is_eh_frame_terminator(remaining) {
        object.format_specific.eh_frame_size += remaining.len() as u64;
    }

    Ok(entries)
}

/// Processes the exception frames for a section that we're loading. Space for them is allocated
/// later, by `allocate_exception_frames`.
fn process_section_exception_frames<
    'data,
    'scope,
    C: ElfClass,
    A: Arch<Platform = Elf<C>>,
    R: Relocation<Platform = Elf<C>>,
>(
    object: &mut layout::ObjectLayoutState<'data, Elf<C>>,
    frame_index: Option<FrameIndex>,
    common: &mut layout::CommonGroupState<'data, Elf<C>>,
    resources: &'scope layout::GraphResources<'data, '_, Elf<C>>,
    queue: &mut layout::LocalWorkQueue<Elf<C>>,
    scope: &Scope<'scope>,
    entries: &mut EhFrameEntries<'data, R>,
) -> Result {
    let mut next_frame_index = frame_index;
    while let Some(frame_index) = next_frame_index {
        let frame_data = &mut entries.frames[frame_index.as_usize()];
        frame_data.loaded = true;
        next_frame_index = frame_data.previous_frame_for_section;

        // Request loading of any sections/symbols referenced by the FDEs for our
        // section.
        let eh_frame_section = object
            .object
            .section(frame_data.eh_frame_section_index.into())?;
        let dynamic_relocations_before = DynamicRelocationSizes::allocated::<C, A>(common);
        for rel in frame_data.relocations.rel_iter() {
            process_relocation::<C, A, <R::Sequence<'data> as RelocationSequence>::Rel>(
                object,
                common,
                &rel,
                eh_frame_section,
                output_section_id::EH_FRAME.base_part_id::<Elf<C>>(),
                resources,
                queue,
                true,
                scope,
                &mut RelrEncoder::default(), // eh_frame relocations are never RELR-eligible
            )?;
        }
        common.format_specific.exception_frame_relocations +=
            frame_data.relocations.num_relocations();

        object.format_specific.record_dynamic_relocations(
            frame_data.target_section,
            DynamicRelocationSizes::allocated::<C, A>(common).since(dynamic_relocations_before),
            resources.symbol_db.args,
        );

        // The first FDE that we load for a CIE causes that CIE to be loaded too. CIEs that no
        // loaded FDE references don't get written, so we don't process their relocations. Once
        // GC is done, `CieDedupPlan::apply` takes back the space of CIEs that are identical to one
        // that comes earlier in the output.
        let cie = &mut entries.cies[frame_data.cie_index as usize];
        if !cie.loaded {
            cie.loaded = true;
            let dynamic_relocations_before = DynamicRelocationSizes::allocated::<C, A>(common);

            for rel in cie.relocations.rel_iter() {
                process_relocation::<C, A, <R::Sequence<'data> as RelocationSequence>::Rel>(
                    object,
                    common,
                    &rel,
                    eh_frame_section,
                    output_section_id::EH_FRAME.base_part_id::<Elf<C>>(),
                    resources,
                    queue,
                    false,
                    scope,
                    &mut RelrEncoder::default(), // eh_frame relocations are never RELR-eligible
                )?;
            }

            // If we don't write this CIE after all, `CieDedupPlan::apply` gives this space back.
            cie.dynamic_relocations =
                DynamicRelocationSizes::allocated::<C, A>(common).since(dynamic_relocations_before);
        }
    }

    Ok(())
}

/// Allocates space for the FDEs and CIEs that we loaded. This runs once GC and ICF are done, so
/// that the FDEs of sections that ICF folded, and CIEs that nothing else references, get no space.
fn allocate_exception_frames<C: ElfClass, A: Arch<Platform = Elf<C>>>(
    groups: &mut [layout::GroupState<'_, Elf<C>>],
    args: &ElfArgs,
) {
    timing_phase!("Allocate exception frames");

    groups.par_iter_mut().for_each(|group| {
        let mut num_frames = 0;
        let mut unused_dynamic_relocations = DynamicRelocationSizes::default();

        for file in &mut group.files {
            let layout::FileLayoutState::Object(object) = file else {
                continue;
            };
            let state = &mut object.format_specific;
            let sizes = match &mut state.exception_frames {
                ExceptionFrames::Rela(entries) => {
                    entries.unload_folded(&object.sections, &mut unused_dynamic_relocations)
                }
                ExceptionFrames::Rel(entries) => {
                    entries.unload_folded(&object.sections, &mut unused_dynamic_relocations)
                }
                ExceptionFrames::Crel(entries) => {
                    entries.unload_folded(&object.sections, &mut unused_dynamic_relocations)
                }
            };
            num_frames += sizes.num_frames;
            state.eh_frame_size += sizes.eh_frame_size;
        }

        unused_dynamic_relocations.deallocate::<C, A>(&mut group.common);

        if args.should_write_eh_frame_hdr {
            group.common.allocate(
                part_id::EH_FRAME_HDR,
                size_of::<EhFrameHdrEntry>() as u64 * num_frames,
            );
        }
    });
}

/// Identifies CIEs that are identical to a CIE that comes earlier in the output, so that FDEs can
/// share one copy. Identical means the same bytes and relocations that refer to the same symbols.
/// Like GNU ld, we pick the earliest copy in output order. Each FDE's CIE pointer points
/// backwards, and the CIE then comes before every FDE that uses it.
///
/// This runs after GC and before sizes are finalised, so it only considers CIEs that we loaded.
/// Groups are processed independently, then their unique CIEs are merged in output order.
fn plan_cie_dedup<'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    groups: &[layout::GroupState<'data, Elf<C>>],
    symbol_db: &SymbolDb<'data, Elf<C>>,
) -> CieDedupPlan {
    // GNU ld and lld don't merge CIEs from different objects when writing a relocatable object.
    if symbol_db.args.should_output_partial_object() || symbol_db.incremental {
        return CieDedupPlan::default();
    }

    timing_phase!("Plan .eh_frame CIE deduplication");

    let (by_group, unique_by_group): (Vec<_>, Vec<_>) = groups
        .par_iter()
        .enumerate()
        .map(|(group_index, group)| {
            let mut written = HashMap::new();
            let mut group_cies = GroupSharedCies {
                cies: Vec::new(),
                file_offsets: Vec::with_capacity(group.files.len() + 1),
            };
            let mut offset_in_group = 0;

            for file in &group.files {
                group_cies.file_offsets.push(group_cies.cies.len());

                let layout::FileLayoutState::Object(object) = file else {
                    continue;
                };
                let state = &object.format_specific;
                let mut eh_frame_size = state.eh_frame_size;
                let mut context = ObjectCieDedup {
                    symbol_id_range: object.symbol_id_range,
                    symbol_db,
                    group_index: group_index as u32,
                    offset_in_group,
                    written: &mut written,
                    eh_frame_size: &mut eh_frame_size,
                };

                match &state.exception_frames {
                    ExceptionFrames::Rela(entries) => {
                        context.deduplicate::<A, _>(entries, &mut group_cies.cies);
                    }
                    ExceptionFrames::Crel(entries) => {
                        context.deduplicate::<A, _>(entries, &mut group_cies.cies);
                    }
                    ExceptionFrames::Rel(entries) => {
                        context.deduplicate::<A, _>(entries, &mut group_cies.cies);
                    }
                }

                offset_in_group += eh_frame_size;
            }

            group_cies.file_offsets.push(group_cies.cies.len());
            (group_cies, written)
        })
        .unzip();

    let mut written: HashMap<CieKey<'data>, CieLocation> = HashMap::new();
    let mappings = unique_by_group
        .into_iter()
        .map(|unique| {
            let mut unique = unique.into_iter().collect::<Vec<_>>();
            unique.sort_unstable_by_key(|(_, location)| location.offset_in_group);
            let mut removed_bytes = 0;

            unique
                .into_iter()
                .map(|(key, local)| {
                    let location = if let Some(&location) = written.get(&key) {
                        removed_bytes += key.bytes.len() as u64;
                        location
                    } else {
                        let location = CieLocation {
                            offset_in_group: local.offset_in_group - removed_bytes,
                            ..local
                        };
                        written.insert(key, location);
                        location
                    };

                    CieLocationMapping {
                        local_offset: local.offset_in_group,
                        location,
                    }
                })
                .collect()
        })
        .collect();

    CieDedupPlan {
        shared_cies: SharedCies { by_group },
        mappings,
    }
}

struct CieLocationMapping {
    local_offset: u64,
    location: CieLocation,
}

#[derive(Default)]
struct CieDedupPlan {
    shared_cies: SharedCies,
    mappings: Vec<Vec<CieLocationMapping>>,
}

impl CieDedupPlan {
    fn apply<C: ElfClass, A: Arch<Platform = Elf<C>>>(
        mut self,
        groups: &mut [layout::GroupState<'_, Elf<C>>],
    ) -> SharedCies {
        if self.shared_cies.by_group.is_empty() {
            return self.shared_cies;
        }

        timing_phase!("Apply .eh_frame CIE deduplication");

        groups
            .par_iter_mut()
            .zip(&mut self.shared_cies.by_group)
            .zip(&self.mappings)
            .for_each(|((group, group_cies), mappings)| {
                if group_cies.cies.is_empty() {
                    return;
                }

                let mut unused_dynamic_relocations = DynamicRelocationSizes::default();

                for (file_index, file) in group.files.iter_mut().enumerate() {
                    let layout::FileLayoutState::Object(object) = file else {
                        continue;
                    };
                    let state = &mut object.format_specific;
                    let shared_cies = &mut group_cies.cies[group_cies.file_offsets[file_index]
                        ..group_cies.file_offsets[file_index + 1]];
                    let (removed_bytes, unused) = match &state.exception_frames {
                        ExceptionFrames::Rela(entries) => {
                            apply_cie_dedup(entries, shared_cies, mappings)
                        }
                        ExceptionFrames::Crel(entries) => {
                            apply_cie_dedup(entries, shared_cies, mappings)
                        }
                        ExceptionFrames::Rel(entries) => {
                            apply_cie_dedup(entries, shared_cies, mappings)
                        }
                    };
                    state.eh_frame_size -= removed_bytes;
                    unused_dynamic_relocations.add(unused);
                }

                unused_dynamic_relocations.deallocate::<C, A>(&mut group.common);
            });

        self.shared_cies
    }
}

fn apply_cie_dedup<R: Relocation>(
    entries: &EhFrameEntries<'_, R>,
    shared_cies: &mut [SharedCie],
    mappings: &[CieLocationMapping],
) -> (u64, DynamicRelocationSizes) {
    let mut removed_bytes = 0;
    let mut unused_dynamic_relocations = DynamicRelocationSizes::default();

    for (cie, shared) in entries
        .cies
        .iter()
        .filter(|cie| cie.loaded)
        .zip(shared_cies)
    {
        let index = mappings
            .binary_search_by_key(&shared.location.offset_in_group, |mapping| {
                mapping.local_offset
            })
            .expect("Missing group CIE mapping");
        let location = mappings[index].location;
        shared.is_written_here &= location.group_index == shared.location.group_index;
        shared.location = location;

        if !shared.is_written_here {
            removed_bytes += cie.cie.bytes.len() as u64;
            unused_dynamic_relocations.add(cie.dynamic_relocations);
        }
    }

    (removed_bytes, unused_dynamic_relocations)
}

/// What `plan_cie_dedup` needs while it processes the CIEs of one object.
struct ObjectCieDedup<'a, 'data, C: ElfClass> {
    symbol_id_range: crate::symbol_db::SymbolIdRange,
    symbol_db: &'a SymbolDb<'data, Elf<C>>,
    group_index: u32,

    /// Where the object's part of .eh_frame starts, relative to the start of its group's part.
    offset_in_group: u64,

    /// The CIEs that we write in this group, from earlier objects and from earlier in this object.
    written: &'a mut HashMap<CieKey<'data>, CieLocation>,

    eh_frame_size: &'a mut u64,
}

impl<'data, C: ElfClass> ObjectCieDedup<'_, 'data, C> {
    fn deduplicate<A: Arch<Platform = Elf<C>>, R: Relocation<Platform = Elf<C>>>(
        &mut self,
        entries: &EhFrameEntries<'data, R>,
        shared_cies: &mut Vec<SharedCie>,
    ) {
        // We write the CIEs and FDEs that we keep in input order, one .eh_frame section after the
        // other, so a CIE that we write goes at the size of what we keep before it. Whether we
        // write a CIE and where it goes only depend on what comes before it, so we work both out
        // as we go.
        let mut offset = 0;
        let mut next_frame = 0;

        for cie in &entries.cies {
            if !cie.loaded {
                continue;
            }

            let key = cie.key::<C, A>(self.symbol_id_range, self.symbol_db);
            let (location, is_written_here) = if let Some(&location) = self.written.get(&key) {
                // We write an identical CIE earlier, in this object or an earlier one. We allocated
                // space for this CIE and its dynamic relocations when we loaded it, but we're not
                // writing it after all.
                *self.eh_frame_size -= cie.cie.bytes.len() as u64;
                (location, false)
            } else {
                let frames_before = cie.frames_before as usize;
                offset += entries.frames[next_frame..frames_before]
                    .iter()
                    .filter(|frame| frame.loaded)
                    .map(|frame| u64::from(frame.frame_size))
                    .sum::<u64>();
                next_frame = frames_before;

                let location = CieLocation {
                    group_index: self.group_index,
                    offset_in_group: self.offset_in_group + offset,
                };
                self.written.insert(key, location);
                offset += cie.cie.bytes.len() as u64;
                (location, true)
            };

            shared_cies.push(SharedCie {
                eh_frame_section_index: cie.eh_frame_section_index,
                input_offset: cie.offset,
                location,
                is_written_here,
            });
        }
    }
}

/// Space allocated for dynamic relocations originating in input sections.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DynamicRelocationSizes {
    general: u64,
    relative: u64,
    relr: u64,
}

impl DynamicRelocationSizes {
    fn allocated<C: ElfClass, A: Arch<Platform = Elf<C>>>(
        common: &layout::CommonGroupState<'_, Elf<C>>,
    ) -> Self {
        Self {
            general: common.allocated(A::dyn_rel_general_part_id()),
            relative: common.allocated(A::dyn_rel_relative_part_id()),
            relr: common.allocated(part_id::RELR_DYN),
        }
    }

    fn since(self, before: Self) -> Self {
        Self {
            general: self.general - before.general,
            relative: self.relative - before.relative,
            relr: self.relr - before.relr,
        }
    }

    fn add(&mut self, other: Self) {
        self.general += other.general;
        self.relative += other.relative;
        self.relr += other.relr;
    }

    fn allocate(self, sizes: &mut OutputSectionPartMap<u64>, arch: crate::arch::Architecture) {
        let (general_part, relative_part) = if arch == crate::arch::Architecture::I386 {
            (part_id::REL_DYN_GENERAL, part_id::REL_DYN_RELATIVE)
        } else {
            (part_id::RELA_DYN_GENERAL, part_id::RELA_DYN_RELATIVE)
        };
        sizes.increment(general_part, self.general);
        sizes.increment(relative_part, self.relative);
        sizes.increment(part_id::RELR_DYN, self.relr);
    }

    pub(crate) fn deallocate<C: ElfClass, A: Arch<Platform = Elf<C>>>(
        self,
        common: &mut layout::CommonGroupState<'_, Elf<C>>,
    ) {
        common.deallocate(A::dyn_rel_general_part_id(), self.general);
        common.deallocate(A::dyn_rel_relative_part_id(), self.relative);
        common.deallocate(part_id::RELR_DYN, self.relr);
    }
}

fn allocate_sysv_hash<C: ElfClass>(
    state: &mut EpilogueLayoutExt,
    current_sizes: &OutputSectionPartMap<u64>,
    extra_sizes: &mut OutputSectionPartMap<u64>,
    dynamic_symbol_defs: &[DynamicSymbolDefinition<Elf<C>>],
) -> Result {
    let num_defs = dynamic_symbol_defs.len();
    if num_defs == 0 {
        return Ok(());
    }

    let bucket_count = (num_defs / 2).max(1).next_power_of_two() as u32;
    // Whereas `num_defs` above is the number of definitions, this is the number of dynamic
    // symbols, which also includes undefined dynamic symbols.
    let num_dynsym = current_sizes.get(part_id::DYNSYM) / C::SYMTAB_ENTRY_SIZE;
    let chain_count = num_dynsym
        .try_into()
        .context("Too many dynamic symbols for .hash")?;

    let sysv_hash_layout = SysvHashLayout {
        bucket_count,
        chain_count,
    };

    extra_sizes.increment(part_id::SYSV_HASH, sysv_hash_layout.byte_size()?);
    state.sysv_hash_layout = Some(sysv_hash_layout);

    Ok(())
}

/// Computes a mapping from input versions to output versions.
fn compute_version_mapping(
    symbol_versions_needed: &[bool],
    non_addressable_indexes: NonAddressableIndexes,
) -> Vec<object::elf::VersionIndex> {
    let mut out = vec![object::elf::VER_NDX_GLOBAL; symbol_versions_needed.len()];
    let mut next_output_version = non_addressable_indexes.next_gnu_version_r_index;
    for (input_version, needed) in symbol_versions_needed.iter().enumerate() {
        if *needed {
            out[input_version] = next_output_version;
            next_output_version += 1;
        }
    }
    out
}

macro_rules! impl_section_header {
    ($ty:ty) => {
        impl platform::SectionHeader for $ty {
            fn is_alloc(&self) -> bool {
                self.sh_flags(LittleEndian).is_alloc()
            }

            fn is_writable(&self) -> bool {
                self.sh_flags(LittleEndian).contains(shf::WRITE)
            }

            fn is_executable(&self) -> bool {
                self.sh_flags(LittleEndian).contains(shf::EXECINSTR)
            }

            fn is_tls(&self) -> bool {
                self.sh_flags(LittleEndian).contains(shf::TLS)
            }

            fn is_merge_section(&self) -> bool {
                self.sh_flags(LittleEndian).contains(shf::MERGE)
            }

            fn is_strings(&self) -> bool {
                self.sh_flags(LittleEndian).contains(shf::STRINGS)
            }

            fn should_retain(&self) -> bool {
                self.sh_flags(LittleEndian).contains(shf::GNU_RETAIN)
            }

            fn should_exclude(&self) -> bool {
                self.sh_flags(LittleEndian).contains(shf::EXCLUDE)
            }

            fn is_group(&self) -> bool {
                self.sh_flags(LittleEndian).contains(shf::GROUP)
            }

            fn is_group_header(&self) -> bool {
                self.sh_type(LittleEndian) == sht::GROUP
            }

            fn is_note(&self) -> bool {
                self.sh_type(LittleEndian) == sht::NOTE
            }

            fn is_prog_bits(&self) -> bool {
                self.sh_type(LittleEndian) == sht::PROGBITS
            }

            fn is_no_bits(&self) -> bool {
                self.sh_type(LittleEndian) == sht::NOBITS
            }

            fn is_null(&self) -> bool {
                self.sh_type(LittleEndian) == sht::NULL
            }

            fn is_rela(&self) -> bool {
                self.sh_type(LittleEndian) == sht::RELA
            }

            fn is_rel(&self) -> bool {
                self.sh_type(LittleEndian) == sht::REL
            }

            fn is_crel(&self) -> bool {
                self.sh_type(LittleEndian) == object::elf::SHT_CREL
            }

            fn relocation_target(&self) -> Option<object::SectionIndex> {
                let ty = self.sh_type(LittleEndian);
                if ty == sht::RELA || ty == sht::REL {
                    Some(object::SectionIndex(self.sh_info(LittleEndian) as usize))
                } else {
                    None
                }
            }

            fn link_order_target(&self) -> Option<object::SectionIndex> {
                if !self.sh_flags(LittleEndian).contains(shf::LINK_ORDER) {
                    return None;
                }
                let link = self.sh_link(LittleEndian);
                (link != 0).then_some(object::SectionIndex(link as usize))
            }
        }
    };
}

impl_section_header!(object::elf::SectionHeader32<LittleEndian>);
impl_section_header!(object::elf::SectionHeader64<LittleEndian>);

impl platform::SectionType for SectionType {
    fn is_rela(&self) -> bool {
        *self == sht::RELA
    }

    fn is_rel(&self) -> bool {
        *self == sht::REL
    }

    fn is_symtab(&self) -> bool {
        *self == sht::SYMTAB
    }

    fn is_strtab(&self) -> bool {
        *self == sht::STRTAB
    }
}

impl platform::SectionFlags for SectionFlags {
    fn is_alloc(self) -> bool {
        self.contains(shf::ALLOC)
    }
}

impl<T: ElfSymbol> platform::Symbol for T {
    fn as_common(&self) -> Option<CommonSymbol> {
        let e = LittleEndian;
        if !object::read::elf::Sym::is_common(self, e) {
            return None;
        }

        // Common symbols misuse the value field (which we access via `address()`) to store
        // the alignment.
        let Ok(alignment) = Alignment::new(object::read::elf::Sym::st_value(self, e).into()) else {
            return None;
        };
        let size = alignment.align_up(object::read::elf::Sym::st_size(self, e).into());

        let output_section_id = if self.st_type() == object::elf::STT_TLS {
            output_section_id::TBSS
        } else {
            output_section_id::BSS
        };

        let part_id = output_section_id.regular_part_id::<Elf<T::Class>>(alignment);

        Some(CommonSymbol {
            size,
            part_id,
            alignment,
        })
    }

    fn is_undefined(&self) -> bool {
        object::read::elf::Sym::is_undefined(self, LittleEndian)
    }

    fn is_local(&self) -> bool {
        object::read::elf::Sym::is_local(self)
    }

    fn visibility(&self) -> Visibility {
        convert_elf_visibility(self.st_visibility())
    }

    fn is_absolute(&self) -> bool {
        object::read::elf::Sym::is_absolute(self, LittleEndian)
    }

    fn is_weak(&self) -> bool {
        object::read::elf::Sym::is_weak(self)
    }

    fn value(&self) -> u64 {
        object::read::elf::Sym::st_value(self, LittleEndian).into()
    }

    fn size(&self) -> u64 {
        object::read::elf::Sym::st_size(self, LittleEndian).into()
    }

    fn has_name(&self) -> bool {
        object::read::elf::Sym::st_name(self, LittleEndian) != 0
    }

    fn is_file_symbol(&self) -> bool {
        self.st_type() == object::elf::STT_FILE
    }

    fn is_default_strippable(&self, name: &[u8]) -> bool {
        (self.is_local() && name.starts_with(b".L"))
            || crate::symbol_db::is_mapping_symbol_name(name)
    }

    fn debug_string(&self) -> String {
        SymDebug(self).to_string()
    }

    fn is_tls(&self) -> bool {
        self.st_type() == object::elf::STT_TLS
    }

    fn is_interposable(&self) -> bool {
        self.st_visibility() == object::elf::STV_DEFAULT
    }

    fn is_func(&self) -> bool {
        self.st_type() == object::elf::STT_FUNC
    }

    fn is_ifunc(&self) -> bool {
        self.st_type() == object::elf::STT_GNU_IFUNC
    }

    fn is_hidden(&self) -> bool {
        self.st_visibility() == object::elf::STV_HIDDEN
    }

    fn is_gnu_unique(&self) -> bool {
        self.st_bind() == object::elf::STB_GNU_UNIQUE
    }

    fn with_hidden(mut self, hidden: bool) -> Self {
        self.set_visibility(if hidden {
            object::elf::STV_HIDDEN
        } else {
            object::elf::STV_DEFAULT
        });
        self
    }
}

pub(crate) fn convert_elf_visibility(st_visibility: object::elf::SymbolVisibility) -> Visibility {
    match st_visibility {
        object::elf::STV_PROTECTED => Visibility::Protected,
        object::elf::STV_HIDDEN => Visibility::Hidden,
        _ => Visibility::Default,
    }
}

fn dynamic_tags<'data, C: ElfClass>(
    sections: &SectionTable<'data, C>,
    data: &'data [u8],
) -> Result<&'data [DynamicEntry<C>]> {
    let e = LittleEndian;
    if let Some(dynamic) = sections.dynamic(e, data).transpose() {
        return dynamic
            .map(|(dynamic, _)| dynamic)
            .context("Failed to read dynamic table");
    }
    Ok(&[])
}

fn decompress_into<C: CompressionHeader<Endian = LittleEndian>>(
    compression: &C,
    input: &[u8],
    out: &mut [u8],
) -> Result {
    match compression.ch_type(LittleEndian) {
        object::elf::ELFCOMPRESS_ZLIB => {
            let mut decompress = flate2::Decompress::new(true);
            let status = decompress.decompress(input, out, flate2::FlushDecompress::Finish)?;
            // The stream must end exactly when the buffer, sized from the header, is full.
            ensure!(
                status == flate2::Status::StreamEnd && decompress.total_out() == out.len() as u64,
                "compressed section data doesn't match its header's size of {} bytes",
                out.len(),
            );
        }
        // We might use pure Rust implementation for the decompression (ruzstd), however the
        // decompression speed is not on par with the official C library.
        // With the official library, the linking time of Clang binary (contains 1GB of debug info
        // sections) shrinks by 30%!
        object::elf::ELFCOMPRESS_ZSTD => {
            #[cfg(feature = "zstd")]
            {
                use std::io::Read as _;
                let mut decoder = zstd::stream::Decoder::new(input)?;
                // Both must hold: the data fills the buffer, and nothing is left over.
                let fills_buffer = decoder.read_exact(out).is_ok();
                ensure!(
                    fills_buffer && decoder.read(&mut [0u8])? == 0,
                    "compressed section data doesn't match its header's size of {} bytes",
                    out.len(),
                );
            }
            #[cfg(not(feature = "zstd"))]
            {
                bail!("wild was compiled without zstd support");
            }
        }
        c => bail!("Unsupported compression format: {}", c),
    }
    Ok(())
}

/// The module number for TLS variables in the current executable.
pub(crate) const CURRENT_EXE_TLS_MOD: u64 = 1;

/// See https://refspecs.linuxfoundation.org/LSB_1.3.0/gLSB/gLSB/ehframehdr.html
#[derive(FromBytes, IntoBytes, KnownLayout, Clone, Copy)]
#[repr(C)]
pub(crate) struct EhFrameHdr {
    pub(crate) version: u8,
    pub(crate) frame_pointer_encoding: u8,
    pub(crate) count_encoding: u8,
    pub(crate) table_encoding: u8,
    // For now we just use 32 bit pointer and count because it means that they're aligned. If we
    // need to upgrade these to u64, then we'd have to write these as unaligned fields.
    pub(crate) frame_pointer: i32,
    pub(crate) entry_count: u32,
}

pub(crate) const FRAME_POINTER_FIELD_OFFSET: usize = offset_of!(EhFrameHdr, frame_pointer);

/// The offset of the offset within the structure passed to __tls_get_addr.
#[derive(Debug, FromBytes, IntoBytes, KnownLayout, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub(crate) struct EhFrameHdrEntry {
    pub(crate) frame_ptr: i32,
    pub(crate) frame_info_ptr: i32,
}

#[derive(FromBytes, Clone, Copy)]
#[repr(C)]
struct EhFrameEntryPrefix {
    length: u32,
    cie_id: u32,
}

pub(crate) struct EhFrameRecord {
    pub(crate) range: Range<usize>,
    pub(crate) cie_id: u32,
}

impl EhFrameRecord {
    /// Returns the input offset of the CIE referenced by this FDE.
    pub(crate) fn cie_offset(&self) -> Result<u32> {
        let cie_pointer_pos = self.range.start as u32 + 4;
        cie_pointer_pos.checked_sub(self.cie_id).with_context(|| {
            format!(
                "CIE pointer is {}, but we're at offset {cie_pointer_pos}",
                self.cie_id
            )
        })
    }
}

pub(crate) struct EhFrameRecords<'data> {
    data: &'data [u8],
    offset: usize,
}

impl<'data> EhFrameRecords<'data> {
    pub(crate) fn new(data: &'data [u8]) -> Self {
        Self { data, offset: 0 }
    }

    pub(crate) fn next(&mut self) -> Result<Option<EhFrameRecord>> {
        let Some(bytes) = self.remaining().get(..size_of::<EhFrameEntryPrefix>()) else {
            return Ok(None);
        };

        // Archive members need not be aligned, so read the prefix by value.
        let prefix = EhFrameEntryPrefix::read_from_bytes(bytes).unwrap();

        if prefix.length == 0 {
            // Like LLD, stop at a zero-length record even if more records follow.
            self.offset = self.data.len();
            return Ok(None);
        }

        let end = self.offset + size_of::<u32>() + prefix.length as usize;
        ensure!(
            prefix.length >= size_of::<u32>() as u32 && end <= self.data.len(),
            "Invalid .eh_frame data"
        );
        let range = self.offset..end;
        self.offset = end;

        Ok(Some(EhFrameRecord {
            range,
            cie_id: prefix.cie_id,
        }))
    }

    pub(crate) fn remaining(&self) -> &'data [u8] {
        &self.data[self.offset..]
    }
}

pub(crate) fn is_eh_frame_terminator(data: &[u8]) -> bool {
    data.len() == size_of::<u32>() && data.iter().all(|&b| b == 0)
}

/// The offset of the pc_begin field in an FDE.
pub(crate) const FDE_PC_BEGIN_OFFSET: usize = 8;

// TODO: Right now, both x86_64 and AArch64 have 16 byte long entries, but
// the size should be generic over A: Arch.
pub(crate) const PLT_ENTRY_SIZE: u64 = 0x10;

pub(crate) fn plt_entry_size(arch: Architecture) -> u64 {
    match arch {
        Architecture::Ppc64 => 0x20,
        _ => PLT_ENTRY_SIZE,
    }
}

pub(crate) const SYMTAB_SHNDX_ENTRY_SIZE: u64 = size_of::<SymtabShndxEntry>() as u64;
pub(crate) const GNU_VERSION_ENTRY_SIZE: u64 = size_of::<Versym>() as u64;

pub(crate) const GNU_NOTE_NAME: &[u8] = b"GNU\0";

// Not yet defined by the object crate.
const GNU_PROPERTY_MEMORY_SEAL: object::elf::GnuPropertyType = object::elf::GnuPropertyType(3);

/// For additional information on Elf_Prop, see
/// Linux Extensions to gABI at https://gitlab.com/x86-psABIs/Linux-ABI.
///
/// This struct represents properties with a 4-byte payload. Any padding required for the ELF
/// class is written separately.
///
/// typedef struct {
/// Elf_Word pr_type;
/// Elf_Word pr_datasz;
/// unsigned char pr_data[PR_DATASZ];
/// unsigned char pr_padding[PR_PADDING];
/// } Elf_Prop;

#[derive(FromBytes, IntoBytes, KnownLayout, Clone, Copy)]
#[repr(C)]
pub(crate) struct NoteProperty {
    pub(crate) pr_type: u32,
    pub(crate) pr_datasz: u32,
    pub(crate) pr_data: u32,
}

/// GNU_PROPERTY_AARCH64_FEATURE_PAUTH.
///
/// The PAuth ABI defines pr_data as two 64-bit words: the platform
/// identifier followed by the version number.
///
/// https://github.com/ARM-software/abi-aa/blob/main/pauthabielf64/pauthabielf64.rst
#[derive(FromBytes, IntoBytes, KnownLayout, Clone, Copy)]
#[repr(C)]
pub(crate) struct AArch64PAuthProperty {
    pub(crate) pr_type: u32,
    pub(crate) pr_datasz: u32,
    pub(crate) platform: u64,
    pub(crate) version: u64,
}

pub(crate) struct PageMaskValue {
    pub(crate) symbol_plus_addend: u64,
    pub(crate) got_entry: u64,
    pub(crate) place: u64,
    pub(crate) got: u64,
}

impl Default for PageMaskValue {
    fn default() -> Self {
        Self {
            symbol_plus_addend: u64::MAX,
            got_entry: u64::MAX,
            place: u64::MAX,
            got: u64::MAX,
        }
    }
}

pub(crate) fn get_page_mask(mask: Option<PageMask>) -> PageMaskValue {
    let Some(mask) = mask else {
        return PageMaskValue::default();
    };

    match mask {
        PageMask::SymbolPlusAddendAndPosition(mask) => PageMaskValue {
            symbol_plus_addend: !mask.value(),
            place: !mask.value(),
            ..Default::default()
        },
        PageMask::GotEntryAndPosition(mask) => PageMaskValue {
            got_entry: !mask.value(),
            place: !mask.value(),
            ..Default::default()
        },
        PageMask::GotBase(mask) => PageMaskValue {
            got: !mask.value(),
            ..Default::default()
        },
        PageMask::Position(mask) => PageMaskValue {
            place: !mask.value(),
            ..Default::default()
        },
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub(crate) struct DynamicTagValues<'data> {
    pub(crate) verdefnum: u64,
    pub(crate) soname: Option<&'data [u8]>,
}

impl<'data> DynamicTagValues<'data> {
    fn read<C: ElfClass>(
        sections: &SectionTable<'data, C>,
        data: &'data [u8],
        symbols: &SymbolTable<'data, C>,
    ) -> Self {
        let mut values = DynamicTagValues::default();
        let Ok(dynamic_tags) = dynamic_tags::<C>(sections, data) else {
            return values;
        };
        let e = LittleEndian;
        for entry in dynamic_tags {
            let value: u64 = entry.d_val(e).into();
            match entry.d_tag(e) {
                object::elf::DT_VERDEFNUM => {
                    values.verdefnum = value;
                }
                object::elf::DT_SONAME => {
                    values.soname = symbols.strings().get(value as u32).ok();
                }
                _ => {}
            }
        }
        values
    }
}

impl<'data> platform::DynamicTagValues<'data> for DynamicTagValues<'data> {
    fn lib_name(&self, input: &InputRef<'data>) -> &'data [u8] {
        self.soname.unwrap_or_else(|| input.lib_name())
    }
}

struct SymDebug<'data, T: ElfSymbol>(pub(crate) &'data T);

impl<T: ElfSymbol> std::fmt::Display for SymDebug<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let e = LittleEndian;
        let sym = self.0;

        let vis = if object::read::elf::Sym::is_local(sym) {
            "Local"
        } else if object::read::elf::Sym::is_weak(sym) {
            "Weak"
        } else {
            "Global"
        };

        let kind = if object::read::elf::Sym::is_undefined(sym, e) {
            "Undefined"
        } else {
            match object::read::elf::Sym::st_type(sym) {
                object::elf::STT_FUNC => "Func",
                object::elf::STT_GNU_IFUNC => "IFunc",
                object::elf::STT_OBJECT => "Data",
                object::elf::STT_COMMON => "Common",
                object::elf::STT_SECTION => "Section",
                object::elf::STT_FILE => "File",
                object::elf::STT_NOTYPE => "NoType",
                object::elf::STT_TLS => "Tls",
                _ => "Unknown",
            }
        };

        write!(f, "{vis} {kind}")
    }
}

pub(crate) enum PropertyClass {
    // A bit in the output pr_data is set if it is set in any relocatable input.
    // If all bits in the output pr_data field are zero, this property should be removed from
    // output.
    Or,
    // A bit in the output pr_data field is set only if it is set in all relocatable input pr_data
    // fields. If all bits in the output pr_data field are zero, this property should be
    // removed from output.
    And,
    // A bit in the output pr_data field is set if it is set in any relocatable input pr_data
    // fields and this property is present in all relocatable input files. When all bits in
    // the output pr_data field are zero, this property should not be removed from output to
    // indicate it has zero in all bits.
    AndOr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AArch64PAuth {
    pub(crate) platform: u64,
    pub(crate) version: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum GnuPropertyData {
    Empty,
    U32(u32),
    AArch64PAuth(AArch64PAuth),
}

impl GnuPropertyData {
    pub(crate) fn as_u32(&self) -> Option<u32> {
        match self {
            Self::U32(data) => Some(*data),
            Self::Empty | Self::AArch64PAuth(_) => None,
        }
    }

    pub(crate) fn as_u32_mut(&mut self) -> Option<&mut u32> {
        match self {
            Self::U32(data) => Some(data),
            Self::Empty | Self::AArch64PAuth(_) => None,
        }
    }

    pub(crate) fn data_size(&self) -> u64 {
        match self {
            Self::Empty => 0,
            Self::U32(_) => size_of::<u32>() as u64,
            Self::AArch64PAuth(_) => 2 * size_of::<u64>() as u64,
        }
    }

    pub(crate) fn entry_size<C: ElfClass>(&self) -> u64 {
        const PROPERTY_HEADER_SIZE: u64 = 2 * size_of::<u32>() as u64;

        C::GNU_PROPERTY_ALIGNMENT.align_up(PROPERTY_HEADER_SIZE + self.data_size())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct GnuProperty {
    pub(crate) ptype: object::elf::GnuPropertyType,
    pub(crate) data: GnuPropertyData,
}

#[derive(Debug)]
pub(crate) struct RiscVArch {
    map: IndexMap<String, (u64, u64)>,
}

impl RiscVArch {
    pub(crate) fn to_attribute_string(&self) -> String {
        self.map
            .iter()
            .map(|(arch, (major, minor))| format!("{arch}{major}p{minor}"))
            .join("_")
    }
}

#[derive(Debug)]
pub(crate) struct RiscVAttributes {
    pub(crate) attributes: Vec<RiscVAttribute>,
    pub(crate) section_size: u64,
}

#[derive(Debug)]
pub(crate) enum RiscVAttribute {
    /// Indicates the stack alignment requirement in bytes.
    StackAlign(u64),
    /// Indicates the target architecture of this object.
    Arch(RiscVArch),
    /// Indicates whether to impose unaligned memory accesses in code generation.
    UnalignedAccess(bool),
    /// Indicates the major version of the privileged specification.
    PrivilegedSpecMajor(u64),
    /// Indicates the major version of the privileged specification.
    PrivilegedSpecMinor(u64),
    /// Indicates the revision version of the privileged specification.
    PrivilegedSpecRevision(u64),
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct AArch64BuildAttributes {
    pub(crate) feature_and_bits: Option<u32>,
    pub(crate) pauth: Option<AArch64PAuth>,
}

#[derive(Default)]
pub(crate) struct ObjectLayoutStateExt<'data, C: ElfClass> {
    gnu_property_notes: Vec<GnuProperty>,
    pub(crate) riscv_attributes: Vec<RiscVAttribute>,
    pub(crate) aarch64_build_attributes: Option<AArch64BuildAttributes>,

    has_eh_frame_input: bool,

    eh_frame_size: u64,

    pub(crate) exception_frames: ExceptionFrames<'data, C>,

    /// The space that we allocated for dynamic relocations in each section and its FDEs, so that
    /// ICF can give it back. Populated only when ICF is enabled.
    pub(crate) dynamic_relocations: HashMap<InputSectionIndex, DynamicRelocationSizes>,

    pub(crate) debug_index_sections: Vec<InputDebugIndexSection<'data>>,

    pub(crate) erratum_sections: HashMap<InputSectionIndex, ErratumSectionInfo>,
}

impl<C: ElfClass> ObjectLayoutStateExt<'_, C> {
    fn record_dynamic_relocations(
        &mut self,
        section_index: InputSectionIndex,
        sizes: DynamicRelocationSizes,
        args: &ElfArgs,
    ) {
        if args.icf != IcfMode::None && sizes != DynamicRelocationSizes::default() {
            self.dynamic_relocations
                .entry(section_index)
                .or_default()
                .add(sizes);
        }
    }
}

#[derive(Debug)]
pub(crate) struct LayoutExt {
    pub(crate) incremental_frames: Option<crate::incremental_elf::InitialFrames>,
    pub(crate) incremental_symbols: Option<crate::incremental_elf::InitialSymbolTable>,
    pub(crate) gnu_property_notes: Vec<GnuProperty>,
    pub(crate) riscv_attributes: RiscVAttributes,
    pub(crate) eflags: object::elf::FileFlags,
    has_eh_frame_input: bool,
    num_got_plt_header_entries: u64,
    pub(crate) shared_cies: SharedCies,
}

impl LayoutExt {
    pub(crate) fn new<
        'files,
        'states,
        'data: 'files + 'states,
        C: ElfClass,
        A: Arch<Platform = Elf<C>>,
    >(
        groups: &'files [layout::GroupState<'data, Elf<C>>],
        args: &ElfArgs,
    ) -> Result<Self> {
        let states = objects_iter(groups).map(|o| &o.format_specific);
        // The CET options only apply to x86-64. Like bfd, say they're ignored elsewhere.
        let is_x86_64 = args.architecture() == Architecture::X86_64;
        if !is_x86_64 {
            warn_ignored_x86_cet_options(args);
        }
        let mut forced_x86_features = 0;
        if is_x86_64 {
            if args.force_ibt || args.z_ibt {
                forced_x86_features |= GNU_PROPERTY_X86_FEATURE_1_IBT;
            }
            if args.z_shstk {
                forced_x86_features |= GNU_PROPERTY_X86_FEATURE_1_SHSTK;
            }
        }
        let mut gnu_property_notes =
            merge_gnu_property_notes::<C, A>(states.clone(), args.z_isa, forced_x86_features);

        merge_aarch64_build_attributes(states.clone(), &mut gnu_property_notes)?;

        if args.force_bti {
            apply_force_bti::<C, A>(groups, args, &mut gnu_property_notes)?;
        }

        if args.z_memory_seal {
            gnu_property_notes.push(GnuProperty {
                ptype: GNU_PROPERTY_MEMORY_SEAL,
                data: GnuPropertyData::Empty,
            });
            gnu_property_notes.sort_by_key(|property| property.ptype);
        }

        if is_x86_64 && (args.force_ibt || args.cet_report != crate::args::elf::CetReport::None) {
            let mut cet_errors = MultiErrorBuilder::new();
            for obj in objects_iter(groups) {
                let filename = obj.input.file.filename.to_string_lossy();
                check_cet_properties(
                    &filename,
                    &obj.format_specific.gnu_property_notes,
                    args,
                    &mut cet_errors,
                );
            }
            cet_errors.emit_errors_if_any()?;
        }
        let riscv_attributes = merge_riscv_attributes::<C, A>(states)?;
        let eflags = merge_eflags::<C, A>(objects_iter(groups).map(|o| o.object))?;
        let has_eh_frame_input = objects_iter(groups).any(|o| o.format_specific.has_eh_frame_input);

        Ok(Self {
            gnu_property_notes,
            riscv_attributes,
            eflags,
            has_eh_frame_input,
            num_got_plt_header_entries: A::NUM_GOT_PLT_HEADER_ENTRIES,
            shared_cies: SharedCies::default(),
            incremental_symbols: None,
            incremental_frames: None,
        })
    }

    pub(crate) fn has_aarch64_bti(&self) -> bool {
        self.gnu_property_notes.iter().any(|property| {
            property.ptype == object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_AND
                && property
                    .data
                    .as_u32()
                    .is_some_and(|bits| bits & object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_BTI != 0)
        })
    }

    fn num_got_plt_header_entries(&self, reserve_got_plt_header: bool) -> u64 {
        if reserve_got_plt_header {
            self.num_got_plt_header_entries
        } else {
            0
        }
    }
}

fn apply_force_bti<'files, 'data: 'files, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    groups: &'files [layout::GroupState<'data, Elf<C>>],
    args: &ElfArgs,
    gnu_property_notes: &mut Vec<GnuProperty>,
) -> Result {
    ensure!(
        A::arch_identifier() == object::elf::EM_AARCH64,
        "-z force-bti is only supported on AArch64"
    );

    let bti = object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_BTI;
    if let Some(property) = gnu_property_notes
        .iter_mut()
        .find(|property| property.ptype == object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_AND)
    {
        let Some(bits) = property.data.as_u32_mut() else {
            bail!("Invalid AArch64 feature GNU property");
        };
        *bits |= bti;
    } else {
        gnu_property_notes.push(GnuProperty {
            ptype: object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_AND,
            data: GnuPropertyData::U32(bti),
        });
        gnu_property_notes.sort_by_key(|property| property.ptype);
    }
    for obj in objects_iter(groups) {
        let features = effective_aarch64_features(&obj.format_specific)?.unwrap_or(0);
        if features & object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_BTI == 0 {
            let filename = obj.input.file.filename.to_string_lossy();
            args.warning(format!(
                "{filename}: -z force-bti: file does not have BTI property"
            ));
        }
    }

    Ok(())
}

/// Warns about x86-only CET options that were given when linking for another architecture.
fn warn_ignored_x86_cet_options(args: &ElfArgs) {
    for (given, option) in [
        (args.z_ibt, "-z ibt"),
        (args.z_ibtplt, "-z ibtplt"),
        (args.z_shstk, "-z shstk"),
        (args.force_ibt, "-z force-ibt"),
        (
            args.cet_report != crate::args::elf::CetReport::None,
            "-z cet-report",
        ),
    ] {
        if given {
            args.warning(format!("{option} ignored"));
        }
    }
}

/// Reports the CET properties that `filename` lacks, for `-z force-ibt` and `-z cet-report`.
fn check_cet_properties(
    filename: &str,
    props: &[GnuProperty],
    args: &ElfArgs,
    errors: &mut MultiErrorBuilder,
) {
    let feature_bits = props
        .iter()
        .find(|p| p.ptype == object::elf::GNU_PROPERTY_X86_FEATURE_1_AND)
        .and_then(|p| p.data.as_u32())
        .unwrap_or(0);

    if args.force_ibt && (feature_bits & GNU_PROPERTY_X86_FEATURE_1_IBT == 0) {
        args.warning(format!(
            "{filename}: -z force-ibt: file does not have GNU_PROPERTY_X86_FEATURE_1_IBT property"
        ));
    }

    if args.cet_report != crate::args::elf::CetReport::None {
        for (bit, name) in [
            (
                GNU_PROPERTY_X86_FEATURE_1_IBT,
                "GNU_PROPERTY_X86_FEATURE_1_IBT",
            ),
            (
                GNU_PROPERTY_X86_FEATURE_1_SHSTK,
                "GNU_PROPERTY_X86_FEATURE_1_SHSTK",
            ),
        ] {
            // `-z ibt` and `-z shstk` mark the output as compatible anyway, so like bfd, don't
            // report inputs that lack the corresponding property.
            let suppressed = (bit == GNU_PROPERTY_X86_FEATURE_1_IBT && args.z_ibt)
                || (bit == GNU_PROPERTY_X86_FEATURE_1_SHSTK && args.z_shstk);
            if feature_bits & bit == 0 && !suppressed {
                let msg = format!("{filename}: -z cet-report: file does not have {name} property");
                match args.cet_report {
                    CetReport::Warning => args.warning(msg),
                    CetReport::Error => errors.add_error(error!("{msg}")),
                    CetReport::None => unreachable!(),
                }
            }
        }
    }
}

pub(crate) fn x86_property_class(property_type: u32) -> Option<PropertyClass> {
    match property_type {
        object::elf::GNU_PROPERTY_X86_UINT32_AND_LO
            ..=object::elf::GNU_PROPERTY_X86_UINT32_AND_HI => Some(PropertyClass::And),
        object::elf::GNU_PROPERTY_X86_UINT32_OR_LO..=object::elf::GNU_PROPERTY_X86_UINT32_OR_HI => {
            Some(PropertyClass::Or)
        }
        object::elf::GNU_PROPERTY_X86_UINT32_OR_AND_LO
            ..=object::elf::GNU_PROPERTY_X86_UINT32_OR_AND_HI => Some(PropertyClass::AndOr),
        object::elf::GNU_PROPERTY_UINT32_AND_LO..=object::elf::GNU_PROPERTY_UINT32_AND_HI => {
            Some(PropertyClass::And)
        }
        object::elf::GNU_PROPERTY_UINT32_OR_LO..=object::elf::GNU_PROPERTY_UINT32_OR_HI => {
            Some(PropertyClass::Or)
        }
        _ => None,
    }
}

fn merge_gnu_property_notes<'states, 'data: 'states, C: ElfClass, A: Arch>(
    states: impl Iterator<Item = &'states ObjectLayoutStateExt<'data, C>>,
    isa_needed: Option<NonZeroU32>,
    forced_x86_features: u32,
) -> Vec<GnuProperty> {
    timing_phase!("Merge GNU property notes");

    let properties_per_file = states.map(|state| &state.gnu_property_notes).collect_vec();

    // Merge bits of each property type based on type: OR or AND operation.
    // Within a single file, OR the bits (accumulate all features the file has).
    // Across files, AND the bits (only keep features all files support).
    let mut property_map: HashMap<_, (u32, PropertyClass)> = HashMap::new();

    for file_props in &properties_per_file {
        // First OR within file to accumulate all features this file has.
        let mut file_map: HashMap<_, (u32, PropertyClass)> = HashMap::new();
        for prop in *file_props {
            let Some(property_class) = A::get_property_class(prop.ptype.0) else {
                continue;
            };
            let Some(data) = prop.data.as_u32() else {
                continue;
            };
            file_map
                .entry(prop.ptype)
                .and_modify(|entry: &mut (u32, PropertyClass)| {
                    entry.0 |= data;
                })
                .or_insert_with(|| (data, property_class));
        }
        // Then AND across files to keep only features all files support.
        for (ptype, (data, class)) in file_map {
            property_map
                .entry(ptype)
                .and_modify(|entry: &mut (u32, PropertyClass)| {
                    if matches!(class, PropertyClass::And) {
                        entry.0 &= data;
                    } else {
                        entry.0 |= data;
                    }
                })
                .or_insert_with(|| (data, class));
        }
    }

    // Merge needed ISA from CLI if set.
    if let Some(isa_needed) = isa_needed {
        property_map
            .entry(object::elf::GNU_PROPERTY_X86_ISA_1_NEEDED)
            .or_insert((0, PropertyClass::Or))
            .0 |= isa_needed.get();
    }

    // Iterate the properties sorted by property_type so that we have a stable output!

    let mut output = property_map
        .into_iter()
        .sorted_by_key(|x| x.0)
        .filter_map(|(property_type, (property_value, property_class))| {
            let type_present_in_all = properties_per_file.iter().all(|props_per_file| {
                props_per_file
                    .iter()
                    .any(|prop| prop.ptype == property_type)
            });
            if match property_class {
                PropertyClass::Or => property_value != 0,
                PropertyClass::And => type_present_in_all && property_value != 0,
                PropertyClass::AndOr => type_present_in_all,
            } {
                Some(GnuProperty {
                    ptype: property_type,
                    data: GnuPropertyData::U32(property_value),
                })
            } else {
                None
            }
        })
        .collect_vec();

    // Add the x86 features forced on by -z ibt, -z force-ibt or -z shstk. This is done after
    // merging so that it overrides the AND logic, matching bfd and lld.
    if forced_x86_features != 0 {
        if let Some(prop) = output
            .iter_mut()
            .find(|p| p.ptype == GNU_PROPERTY_X86_FEATURE_1_AND)
        {
            if let Some(data) = prop.data.as_u32_mut() {
                *data |= forced_x86_features;
            }
        } else {
            output.push(GnuProperty {
                ptype: GNU_PROPERTY_X86_FEATURE_1_AND,
                data: GnuPropertyData::U32(forced_x86_features),
            });
            output.sort_by_key(|p| p.ptype);
        }
    }

    output
}

fn get_aarch64_pauth_gnu_property(properties: &[GnuProperty]) -> Result<Option<AArch64PAuth>> {
    let pauth_values = properties
        .iter()
        .filter(|property| property.ptype == object::elf::GNU_PROPERTY_AARCH64_FEATURE_PAUTH)
        .map(|property| {
            let GnuPropertyData::AArch64PAuth(pauth) = property.data else {
                bail!("invalid AArch64 PAuth GNU property representation");
            };

            Ok(pauth)
        })
        .collect::<Result<Vec<_>>>()?;

    let Ok(pauth) = pauth_values.into_iter().unique().at_most_one() else {
        bail!("incompatible AArch64 PAuth GNU properties in input file")
    };

    Ok(pauth)
}

fn effective_aarch64_features<C: ElfClass>(
    state: &ObjectLayoutStateExt<'_, C>,
) -> Result<Option<u32>> {
    let attributes_features = state
        .aarch64_build_attributes
        .and_then(|attributes| attributes.feature_and_bits);

    let gnu_features = state
        .gnu_property_notes
        .iter()
        .filter(|property| property.ptype == object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_AND)
        .filter_map(|property| property.data.as_u32())
        .reduce(|lhs, rhs| lhs | rhs);

    if let (Some(build_features), Some(gnu_features)) = (attributes_features, gnu_features) {
        ensure!(
            build_features == gnu_features,
            "GNU properties and build attributes have conflicting AArch64 feature data"
        );
    }

    Ok(attributes_features.or(gnu_features))
}

fn merge_aarch64_build_attributes<'states, 'data: 'states, C: ElfClass>(
    states: impl Iterator<Item = &'states ObjectLayoutStateExt<'data, C>> + Clone,
    output: &mut Vec<GnuProperty>,
) -> Result {
    let has_build_attributes = states.clone().any(|state| {
        state.aarch64_build_attributes.is_some_and(|attributes| {
            attributes.feature_and_bits.is_some() || attributes.pauth.is_some()
        })
    });

    // GNU_PROPERTY_AARCH64_FEATURE_PAUTH has a 16-byte payload and therefore
    // isn't handled by the generic u32 GNU property merge above. Preserve and
    // validate it here when relinking GNU-property inputs.
    if !has_build_attributes {
        let pauth_per_file = states
            .map(|state| get_aarch64_pauth_gnu_property(&state.gnu_property_notes))
            .collect::<Result<Vec<_>>>()?;

        if pauth_per_file.iter().any(Option::is_some) {
            // An input with no PAuth marking contributes the reserved
            // incompatible value (0, 0).
            let Ok(pauth) = pauth_per_file
                .into_iter()
                .map(|pauth| {
                    pauth.unwrap_or(AArch64PAuth {
                        platform: 0,
                        version: 0,
                    })
                })
                .unique()
                .exactly_one()
            else {
                bail!("incompatible AArch64 PAuth GNU properties")
            };

            output.push(GnuProperty {
                ptype: object::elf::GNU_PROPERTY_AARCH64_FEATURE_PAUTH,
                data: GnuPropertyData::AArch64PAuth(pauth),
            });

            output.sort_by_key(|property| property.ptype);
        }

        return Ok(());
    }

    // Build attributes and GNU properties are two representations of the
    // same AArch64 feature information. Merge the effective value for each
    // input as we process it.
    output.retain(|property| {
        property.ptype != object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_AND
            && property.ptype != object::elf::GNU_PROPERTY_AARCH64_FEATURE_PAUTH
    });

    let mut saw_features = false;
    let mut merged_features = u32::MAX;
    let mut merged_pauth = None;

    for state in states {
        let attributes = state.aarch64_build_attributes.unwrap_or_default();

        let effective_features = effective_aarch64_features(state)?;
        saw_features |= effective_features.is_some();
        merged_features &= effective_features.unwrap_or(0);

        let gnu_pauth = get_aarch64_pauth_gnu_property(&state.gnu_property_notes)?;

        let build_pauth = match attributes.pauth {
            Some(AArch64PAuth {
                platform: 0,
                version: 0,
            })
            | None => None,

            Some(AArch64PAuth {
                platform: 0,
                version: 1,
            }) => Some(AArch64PAuth {
                platform: 0,
                version: 0,
            }),

            Some(pauth) if pauth.platform == 0 => {
                bail!(
                    "reserved AArch64 PAuth build attribute tuple (0, {})",
                    pauth.version
                )
            }

            Some(pauth) => Some(pauth),
        };

        if let (Some(build_pauth), Some(gnu_pauth)) = (build_pauth, gnu_pauth) {
            ensure!(
                build_pauth == gnu_pauth,
                "GNU properties and build attributes have conflicting AArch64 PAuth data"
            );
        }

        if let Some(pauth) = build_pauth.or(gnu_pauth) {
            if let Some(existing_pauth) = merged_pauth {
                ensure!(
                    existing_pauth == pauth,
                    "incompatible AArch64 PAuth properties"
                );
            } else {
                merged_pauth = Some(pauth);
            }
        }
    }

    if saw_features && merged_features != 0 {
        output.push(GnuProperty {
            ptype: object::elf::GNU_PROPERTY_AARCH64_FEATURE_1_AND,
            data: GnuPropertyData::U32(merged_features),
        });
    }

    if let Some(pauth) = merged_pauth {
        output.push(GnuProperty {
            ptype: object::elf::GNU_PROPERTY_AARCH64_FEATURE_PAUTH,
            data: GnuPropertyData::AArch64PAuth(pauth),
        });
    }

    output.sort_by_key(|property| property.ptype);

    Ok(())
}

fn merge_eflags<'files, 'data: 'files, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    objects: impl Iterator<Item = &'files File<'data, C>>,
) -> Result<object::elf::FileFlags> {
    timing_phase!("Merge e_flags");

    A::merge_eflags(objects.map(|object| object.eflags))
}

fn merge_riscv_attributes<'groups, 'data: 'groups, C: ElfClass, A: Arch>(
    states: impl Iterator<Item = &'groups ObjectLayoutStateExt<'data, C>>,
) -> Result<RiscVAttributes> {
    timing_phase!("Merge .riscv.attributes sections");

    let attributes = states
        .map(|state| &state.riscv_attributes)
        // Sort by the number of ISAs: better output ordering
        .sorted_by_key(|x| x.len())
        .rev()
        .flatten()
        .collect_vec();

    let mut merged = Vec::new();

    let mut arch_components = IndexMap::new();
    for (name, version) in attributes
        .iter()
        .filter_map(|a| {
            if let RiscVAttribute::Arch(arch) = a {
                Some(&arch.map)
            } else {
                None
            }
        })
        .flatten()
    {
        arch_components
            .entry(name.clone())
            .and_modify(|v: &mut (u64, u64)| *v = (*v).max(*version))
            .or_insert(*version);
    }

    verify_riscv_ext_conflicts(&arch_components)?;

    if !arch_components.is_empty() {
        merged.push(RiscVAttribute::Arch(RiscVArch {
            map: arch_components,
        }));
    }

    if let Some(align) = attributes
        .iter()
        .filter_map(|a| {
            if let RiscVAttribute::StackAlign(align) = a {
                Some(align)
            } else {
                None
            }
        })
        .max()
    {
        merged.push(RiscVAttribute::StackAlign(*align));
    }
    if let Some(access) = attributes
        .iter()
        .filter_map(|a| {
            if let RiscVAttribute::UnalignedAccess(access) = a {
                Some(access)
            } else {
                None
            }
        })
        .max()
    {
        merged.push(RiscVAttribute::UnalignedAccess(*access));
    }
    if let Some(version) = attributes
        .iter()
        .filter_map(|a| {
            if let RiscVAttribute::PrivilegedSpecMajor(version) = a {
                Some(version)
            } else {
                None
            }
        })
        .max()
    {
        merged.push(RiscVAttribute::PrivilegedSpecMajor(*version));
    }
    if let Some(version) = attributes
        .iter()
        .filter_map(|a| {
            if let RiscVAttribute::PrivilegedSpecMinor(version) = a {
                Some(version)
            } else {
                None
            }
        })
        .max()
    {
        merged.push(RiscVAttribute::PrivilegedSpecMinor(*version));
    }
    if let Some(version) = attributes
        .iter()
        .filter_map(|a| {
            if let RiscVAttribute::PrivilegedSpecRevision(version) = a {
                Some(version)
            } else {
                None
            }
        })
        .max()
    {
        merged.push(RiscVAttribute::PrivilegedSpecRevision(*version));
    }

    let section_size = riscv_attributes_section_size(&merged);

    Ok(RiscVAttributes {
        attributes: merged,
        section_size,
    })
}

/// Conflicting pairs of RISC-V ISA extensions.
const RISCV_CONFLICTING_EXT_PAIRS: &[(&str, &str)] = &[
    ("f", "zfinx"),
    ("d", "zdinx"),
    ("q", "zqinx"),
    ("zfh", "zhinx"),
    ("zfhmin", "zhinxmin"),
];

fn verify_riscv_ext_conflicts(arch_components: &IndexMap<String, (u64, u64)>) -> Result {
    if arch_components.is_empty() {
        return Ok(());
    }

    let mut conflicts = Vec::new();
    for &(std_ext, inx_ext) in RISCV_CONFLICTING_EXT_PAIRS {
        if arch_components.contains_key(std_ext) && arch_components.contains_key(inx_ext) {
            conflicts.push(format!("'{std_ext}' is incompatible with '{inx_ext}'"));
        }
    }

    if conflicts.is_empty() {
        Ok(())
    } else {
        bail!(
            "Conflicting RISC-V ISA extensions in merged .riscv.attributes:\n  - {}",
            conflicts.join("\n  - ")
        );
    }
}

pub(crate) fn gnu_property_notes_section_size<C: ElfClass>(
    gnu_property_notes: &[GnuProperty],
) -> u64 {
    if gnu_property_notes.is_empty() {
        0
    } else {
        C::NOTE_HEADER_SIZE
            + GNU_NOTE_NAME.len() as u64
            + gnu_property_notes
                .iter()
                .map(|property| property.data.entry_size::<C>())
                .sum::<u64>()
    }
}

fn riscv_attributes_section_size(riscv_attributes: &[RiscVAttribute]) -> u64 {
    let attribute_size = |attr: &RiscVAttribute| match attr {
        RiscVAttribute::StackAlign(align) => {
            uleb128_size(TAG_RISCV_STACK_ALIGN) + uleb128_size(*align)
        }
        RiscVAttribute::Arch(arch) => {
            uleb128_size(TAG_RISCV_ARCH) + arch.to_attribute_string().len() + 1
        }
        RiscVAttribute::UnalignedAccess(_) => uleb128_size(TAG_RISCV_UNALIGNED_ACCESS) + 1,
        RiscVAttribute::PrivilegedSpecMajor(version) => {
            uleb128_size(TAG_RISCV_PRIV_SPEC) + uleb128_size(*version)
        }
        RiscVAttribute::PrivilegedSpecMinor(version) => {
            uleb128_size(TAG_RISCV_PRIV_SPEC_MINOR) + uleb128_size(*version)
        }
        RiscVAttribute::PrivilegedSpecRevision(version) => {
            uleb128_size(TAG_RISCV_PRIV_SPEC_REVISION) + uleb128_size(*version)
        }
    };

    (if riscv_attributes.is_empty() {
        0
    } else {
        1 // 'A'
            + 4 // sizeof(u32)
            + uleb128_size(TAG_RISCV_WHOLE_FILE)
            + 4 // sizeof(u32)
            + RISCV_ATTRIBUTE_VENDOR_NAME.len() + 1
            + riscv_attributes.iter().map(attribute_size).sum::<usize>()
    }) as u64
}

pub(crate) fn process_aarch64_build_attributes(
    object: &File64,
    section_index: object::SectionIndex,
) -> Result<AArch64BuildAttributes> {
    let section = object.section(section_index)?;
    let mut content = section.data(LittleEndian, object.data)?;
    let section_size = content.len();

    ensure!(content.starts_with(b"A"), "Header must start with 'A'");
    content = &content[1..];

    let mut attributes = AArch64BuildAttributes::default();

    while !content.is_empty() {
        let read_offset = section_size - content.len();
        if content.len() < size_of::<u32>() {
            bail!(
                "({}): unexpected end of data at offset {:#x} while reading [{:#x}, {:#x})",
                secnames::ARM_ATTRIBUTES_SECTION_NAME_STR,
                section_size,
                read_offset,
                read_offset + size_of::<u32>()
            );
        }
        let subsection_size =
            read_u32(&mut content).context("Cannot read AArch64 subsection size")? as usize;

        ensure!(
            subsection_size >= size_of::<u32>(),
            "Invalid AArch64 attribute subsection size"
        );

        let payload_size = subsection_size - size_of::<u32>();

        ensure!(
            content.len() >= payload_size,
            "AArch64 attribute subsection extends beyond section"
        );

        let (mut subsection, rest) = content.split_at(payload_size);
        content = rest;

        let name = read_string(&mut subsection).context("Cannot read AArch64 subsection name")?;

        ensure!(
            subsection.len() >= 2,
            "Invalid AArch64 attribute subsection header"
        );

        let comprehension = subsection[0];
        let parameter_type = subsection[1];
        subsection = &subsection[2..];

        ensure!(
            comprehension <= 1,
            "Invalid AArch64 build attribute comprehension value {comprehension}"
        );
        ensure!(
            parameter_type <= 1,
            "Invalid AArch64 build attribute parameter type {parameter_type}"
        );

        match name.as_str() {
            "aeabi_feature_and_bits" => {
                ensure!(
                    comprehension == 1,
                    "aeabi_feature_and_bits must be optional"
                );
                ensure!(
                    parameter_type == 0,
                    "aeabi_feature_and_bits must use ULEB128 values"
                );

                let mut feature_bits = 0_u32;

                while !subsection.is_empty() {
                    let tag =
                        read_uleb128(&mut subsection).context("Cannot read AArch64 feature tag")?;
                    let value = read_uleb128(&mut subsection)
                        .context("Cannot read AArch64 feature value")?;

                    ensure!(tag < 128, "Invalid AArch64 feature tag {tag}");

                    if value != 0 && tag < u64::from(u32::BITS) {
                        feature_bits |= 1_u32 << tag;
                    }
                }

                attributes.feature_and_bits = Some(feature_bits);
            }

            "aeabi_pauthabi" => {
                ensure!(comprehension == 0, "aeabi_pauthabi must be required");
                ensure!(
                    parameter_type == 0,
                    "aeabi_pauthabi must use ULEB128 values"
                );

                let mut platform = 0_u64;
                let mut version = 0_u64;

                while !subsection.is_empty() {
                    let tag =
                        read_uleb128(&mut subsection).context("Cannot read AArch64 PAuth tag")?;
                    let value =
                        read_uleb128(&mut subsection).context("Cannot read AArch64 PAuth value")?;

                    match tag {
                        1 => platform = value,
                        2 => version = value,
                        _ => {
                            bail!("Unrecognized tag {tag} in required AArch64 subsection `{name}`");
                        }
                    }
                }

                attributes.pauth = Some(AArch64PAuth { platform, version });
            }

            _ => {
                ensure!(
                    !name.starts_with("aeabi_") || comprehension == 1,
                    "Unsupported required AArch64 build attribute subsection `{name}`"
                );
            }
        }
    }

    Ok(attributes)
}

pub(crate) fn process_riscv_attributes<C: ElfClass>(
    object: &File<C>,
    riscv_attributes_section_index: object::SectionIndex,
) -> Result<Vec<RiscVAttribute>> {
    let section = object.section(riscv_attributes_section_index)?;
    let e = LittleEndian;

    let content = section.data(e, object.data)?;
    ensure!(content.starts_with(b"A"), "Header must start with 'A'");
    let mut content = &content[1..];

    // Expect only one subsection
    let _size = read_u32(&mut content)?;
    let vendor = read_string(&mut content).context("Cannot read vendor string")?;
    ensure!(
        vendor == RISCV_ATTRIBUTE_VENDOR_NAME,
        "Unsupported vendor ('{vendor:?}') subsection"
    );

    // Assume only one sub-sub-section
    let tag = read_uleb128(&mut content).context("Cannot read tag of subsection")?;
    ensure!(tag == TAG_RISCV_WHOLE_FILE, "Whole file tag expected");
    let _size = read_u32(&mut content)?;
    let mut attributes = Vec::new();

    while !content.is_empty() {
        let tag = read_uleb128(&mut content).context("Cannot read tag of sub-subsection")?;
        let attribute = match tag {
            TAG_RISCV_STACK_ALIGN => {
                let align = read_uleb128(&mut content).context("Cannot read stack alignment")?;
                RiscVAttribute::StackAlign(align)
            }
            TAG_RISCV_ARCH => {
                let arch = read_string(&mut content).context("Cannot read arch attributes")?;
                let components = arch
                    .split('_')
                    .map(|part| {
                        let mut it = part.chars().rev();
                        let minor = it.next().context("Cannot parse minor")?.to_string();
                        let p = it.next().context("Cannot parse 'p' separator")?;
                        ensure!(p == 'p', "Separator expected");
                        let major = it.next().context("Cannot parse major")?.to_string();
                        let name = it.rev().collect();
                        Ok((name, (major.parse()?, minor.parse()?)))
                    })
                    .collect::<Result<IndexMap<_, _>>>()?;

                RiscVAttribute::Arch(RiscVArch { map: components })
            }
            TAG_RISCV_UNALIGNED_ACCESS => {
                let access = read_uleb128(&mut content).context("Cannot read unaligned access")?;
                RiscVAttribute::UnalignedAccess(access > 0)
            }
            TAG_RISCV_PRIV_SPEC => {
                let version =
                    read_uleb128(&mut content).context("Cannot read privileged major version")?;
                RiscVAttribute::PrivilegedSpecMajor(version)
            }
            TAG_RISCV_PRIV_SPEC_MINOR => {
                let version =
                    read_uleb128(&mut content).context("Cannot read privileged minor version")?;
                RiscVAttribute::PrivilegedSpecMinor(version)
            }
            TAG_RISCV_PRIV_SPEC_REVISION => {
                let version = read_uleb128(&mut content)
                    .context("Cannot read privileged revision version")?;
                RiscVAttribute::PrivilegedSpecRevision(version)
            }
            TAG_RISCV_ATOMIC_ABI => {
                let _abi = read_uleb128(&mut content).context("Cannot read atomic ABI")?;
                bail!("TAG_RISCV_ATOMIC_ABI is not supported yet");
            }
            TAG_RISCV_X3_REG_USAGE => {
                let _x3 = read_uleb128(&mut content).context("Cannot read x3 register usage")?;
                bail!("TAG_RISCV_X3_REG_USAGE is not supported yet");
            }
            _ => {
                bail!("Unsupported tag: {tag}");
            }
        };
        attributes.push(attribute);
    }

    ensure!(content.is_empty(), "Unexpected multiple sub-sections");

    Ok(attributes)
}

/// Attributes that we'll take from an input section and apply to the output section into which it's
/// placed.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SectionAttributes<C: ElfClass> {
    pub(crate) flags: SectionFlags,
    pub(crate) ty: SectionType,
    pub(crate) entsize: u64,
    alignment: Alignment,
    has_input_sections: bool,
    pub(crate) overrides: LinkerScriptOverrides,
    class: PhantomData<C>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LinkerScriptOverrides {
    pub(crate) avoid_propagation: SectionFlags,
    pub(crate) has_fixed_type: bool,
}

impl<C: ElfClass> platform::SectionAttributes for SectionAttributes<C> {
    const SECTION_FLAGS_PROPAGATION_MASK: SectionFlags = object::elf::SHF_GROUP;
    type Platform = Elf<C>;

    fn merge(&mut self, rhs: Self) {
        let intersected_flags = shf::MERGE | shf::STRINGS;

        let common_flags = if self.has_input_sections {
            self.flags & rhs.flags
        } else {
            rhs.flags
        };

        self.flags = (self.flags | rhs.flags).without(intersected_flags)
            | (common_flags & intersected_flags);

        // We somewhat arbitrarily tie-break by selecting the maximum type. This means for example
        // that types like SHT_INIT_ARRAY win out over more generic types like SHT_PROGBITS.
        self.ty = self.ty.max(rhs.ty);
        self.alignment = self.alignment.max(rhs.alignment);

        // If all input sections specify the same entsize, then we use that. If there's any
        // inconsistency, then we set entsize to 0.
        if !self.has_input_sections {
            self.entsize = rhs.entsize;
        } else if self.entsize != rhs.entsize {
            self.entsize = 0;
        }

        self.has_input_sections = true;

        if self.entsize == 0 {
            self.flags = self.flags.without(intersected_flags);
        }
    }

    fn apply(&self, output_sections: &mut OutputSections<Elf<C>>, section_id: OutputSectionId) {
        let info = output_sections.section_infos.get_mut(section_id);

        let mut attributes = *self;

        attributes.flags = attributes.flags.without(
            Self::SECTION_FLAGS_PROPAGATION_MASK
                | info.section_attributes.overrides.avoid_propagation,
        );

        if info.section_attributes.overrides.has_fixed_type {
            attributes.ty = info.section_attributes.ty;
        }

        info.section_attributes.merge(attributes);
        info.min_alignment = info.min_alignment.max(self.alignment);

        if let SectionKind::Secondary(primary_id) = info.kind
            && info.location_info.is_some()
        {
            self.apply(output_sections, primary_id);
        }
    }

    fn is_null(&self) -> bool {
        self.ty == sht::NULL
    }

    fn is_alloc(&self) -> bool {
        self.flags.contains(shf::ALLOC)
    }

    fn flags(&self) -> <Self::Platform as Platform>::SectionFlags {
        self.flags
    }

    fn ty(&self) -> <Self::Platform as Platform>::SectionType {
        self.ty
    }

    fn set_to_default_type(&mut self) {
        self.ty = sht::PROGBITS;
    }

    fn is_executable(&self) -> bool {
        self.flags.contains(shf::EXECINSTR)
    }

    fn is_tls(&self) -> bool {
        self.flags.contains(shf::TLS)
    }

    fn occupies_only_tls_address_space(&self) -> bool {
        self.is_tls() && self.is_no_bits()
    }

    fn is_writable(&self) -> bool {
        self.flags.contains(shf::WRITE)
    }

    fn is_no_bits(&self) -> bool {
        self.ty == sht::NOBITS
    }
}

pub(crate) struct VersionNames<'data> {
    pub(crate) names: Vec<Option<&'data [u8]>>,
}

#[derive(Debug)]
pub(crate) struct RawSymbolName<'data> {
    pub(crate) name: &'data [u8],

    pub(crate) version_name: Option<&'data [u8]>,

    /// Whether the symbol can be referred to without a version.
    pub(crate) is_default: bool,
}

impl<'data> platform::RawSymbolName<'data> for RawSymbolName<'data> {
    fn parse(mut name_bytes: &'data [u8]) -> Self {
        let mut version_name = None;
        let mut is_default = true;

        // Symbols can contain version specifiers, e.g. `foo@1.1` or `foo@@2.0`. The latter,
        // with double-at specifies that it's the default version.
        if let Some(at_offset) = memchr::memchr(b'@', name_bytes) {
            if name_bytes[at_offset..].starts_with(b"@@") {
                version_name = Some(&name_bytes[at_offset + 2..]);
            } else {
                version_name = Some(&name_bytes[at_offset + 1..]);
                is_default = false;
            }

            name_bytes = &name_bytes[..at_offset];
        }

        RawSymbolName {
            name: name_bytes,
            version_name,
            is_default,
        }
    }

    fn name(&self) -> &'data [u8] {
        self.name
    }

    fn version_name(&self) -> Option<&'data [u8]> {
        self.version_name
    }

    fn is_default(&self) -> bool {
        self.is_default
    }
}

impl std::fmt::Display for RawSymbolName<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", String::from_utf8_lossy(self.name))?;
        if let Some(version) = self.version_name {
            if self.is_default {
                write!(f, "@@")?;
            } else {
                write!(f, "@")?;
            }
            write!(f, "{}", String::from_utf8_lossy(version))?;
        }

        Ok(())
    }
}

pub(crate) struct VerneedTable<'data> {
    versym: &'data [Versym],
    version_names_by_index: Vec<Option<&'data [u8]>>,
}

impl<'data> VerneedTable<'data> {
    fn new<C: ElfClass>(file: &File<'data, C>) -> Result<Self> {
        Ok(Self {
            versym: file.versym,
            version_names_by_index: verneed_names_by_index(file)?,
        })
    }
}

impl<'data> platform::VerneedTable<'data> for VerneedTable<'data> {
    fn version_name(&self, local_symbol_index: object::SymbolIndex) -> Option<&'data [u8]> {
        let version_index = self.versym.get(local_symbol_index.0)?.0.get(LittleEndian);
        self.version_names_by_index
            .get(usize::from(version_index.index()))
            .copied()
            .flatten()
    }
}

fn verneed_names_by_index<'data, C: ElfClass>(
    file: &File<'data, C>,
) -> Result<Vec<Option<&'data [u8]>>> {
    let mut version_names = Vec::new();
    let endian = LittleEndian;

    if let Some((verneeds, string_table_index)) = &file.verneed {
        let strings = file
            .sections
            .strings(endian, file.data, *string_table_index)?;

        for r in verneeds.clone() {
            let (_verneed, aux_iterator) = r?;
            for aux in aux_iterator {
                let aux = aux?;
                let version_index = usize::from(aux.vna_other.get(endian));
                let name = aux.name(endian, strings)?;

                if version_names.len() <= version_index {
                    version_names.resize_with(version_index + 1, || None);
                }
                version_names[version_index] = Some(name);
            }
        }
    }

    Ok(version_names)
}

pub(crate) fn version_need_size(version_count: u16) -> u64 {
    size_of::<Verneed>() as u64 + u64::from(version_count) * size_of::<Vernaux>() as u64
}

#[derive(Debug)]
pub(crate) struct VerneedInfo<'data, C: ElfClass> {
    pub(crate) defs: VerdefIterator<'data, C>,
    pub(crate) string_table_index: object::SectionIndex,

    /// Number of symbol versions that we're going to emit. This is the number of entries in
    /// `symbol_versions_needed` that are true. Computed after graph traversal.
    pub(crate) version_count: u16,
}

#[derive(Default)]
pub(crate) struct DynamicLayoutStateExt<'data, C: ElfClass> {
    /// Which symbol versions are needed. A symbol version is needed if a symbol with that version
    /// has been loaded. The first version has index 1, so we store it at offset 0.
    symbol_versions_needed: Vec<bool>,

    verneed_info: Option<VerneedInfo<'data, C>>,

    non_addressable_indexes: NonAddressableIndexes,

    /// Maps from addresses within the shared object to copy relocations at that address.
    copy_relocations: HashMap<u64, CopyRelocationInfo>,
}

#[derive(Debug)]
pub(crate) struct DynamicLayoutExt<'data, C: ElfClass> {
    /// Mapping from input versions to output versions. Input version 1 is at index 0.
    pub(crate) version_mapping: Vec<object::elf::VersionIndex>,

    pub(crate) verneed_info: Option<VerneedInfo<'data, C>>,

    /// Whether this is the last DynamicLayout that puts content into .gnu.version_r.
    pub(crate) is_last_verneed: bool,

    pub(crate) copy_relocation_symbols: Vec<SymbolId>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct NonAddressableIndexes {
    /// The version index that will be used for the next `.gnu.version_r` entry that we define.
    next_gnu_version_r_index: object::elf::VersionIndex,
}

impl platform::NonAddressableIndexes for NonAddressableIndexes {
    fn new<P: Platform>(symbol_db: &crate::symbol_db::SymbolDb<P>) -> Self {
        Self {
            // Allocate version indexes starting from after the local and global indexes and any
            // versions defined by a version script.
            next_gnu_version_r_index: object::elf::VER_NDX_GLOBAL
                + 1.max(symbol_db.version_script.version_count()),
        }
    }
}

struct CopyRelocationInfo {
    /// The symbol ID for which we'll actually generate the copy relocation. See
    /// `CopyRelocationInfo::consider_symbol` for how we choose it.
    symbol_id: SymbolId,

    is_weak: bool,

    /// The size of `symbol_id`, which is the largest of the symbols at this address that we've
    /// considered so far.
    size: u64,

    /// The first non-weak symbol at this address that we were asked to copy-relocate, if any. We
    /// track this separately from `symbol_id`, since that might be a weak symbol.
    non_weak_request: Option<SymbolId>,
}

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct NonAddressableCounts {
    /// The number of shared objects that want to emit a verneed record.
    pub(crate) verneed_count: u64,
    /// The number of verdef records provided in version script.
    pub(crate) verdef_count: u16,
}

#[derive(Debug)]
pub(crate) struct EpilogueLayoutExt {
    pub(crate) sysv_hash_layout: Option<SysvHashLayout>,
    pub(crate) gnu_hash_layout: Option<GnuHashLayout>,
    pub(crate) verdefs: Option<Vec<VersionDef>>,
    build_id_size: Option<usize>,
    pub(crate) needs_eh_frame_terminator: bool,
    sorted_section_relocations: DynamicRelocationSizes,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct GnuHashLayout {
    pub(crate) num_defs: u32,
    pub(crate) bucket_count: u32,
    pub(crate) bloom_shift: u32,
    pub(crate) bloom_count: u32,
    pub(crate) symbol_base: u32,
}

fn create_gnu_hash_layout<C: ElfClass>(
    args: &ElfArgs,
    output_kind: OutputKind,
    dynamic_symbol_definitions: &mut [DynamicSymbolDefinition<'_, Elf<C>>],
) -> Option<GnuHashLayout> {
    if !args.hash_style.includes_gnu() || !output_kind.needs_dynamic() {
        return None;
    }

    // Our number of buckets is computed somewhat arbitrarily so that we have on average 2
    // symbols per bucket, but then we round up to a power of two.
    let num_defs = dynamic_symbol_definitions.len();
    let gnu_hash_layout = GnuHashLayout {
        num_defs: dynamic_symbol_definitions.len() as u32,
        bucket_count: (num_defs / 2).next_power_of_two() as u32,
        bloom_shift: 6,
        bloom_count: 1,
        // `symbol_base` is set later in `finalise_layout`.
        symbol_base: 0,
    };

    // If we're going to emit .gnu.hash, then we need to stort the dynamic symbols by bucket.
    // Tie-break by name for determinism. We can use an unstable sort because names should be
    // unique. We use a parallel sort because we're processing symbols from potentially many
    // input objects, so there can be a lot.
    dynamic_symbol_definitions.par_sort_unstable_by_key(|d| {
        (
            gnu_hash_layout.bucket_for_hash(d.format_specific.hash),
            d.name,
        )
    });

    Some(gnu_hash_layout)
}

impl GnuHashLayout {
    /// Allocates space required for .gnu.hash. Also sorts dynamic symbol definitions by their hash
    /// bucket as required by .gnu.hash.
    fn allocate<C: ElfClass>(&self, mem_sizes: &mut OutputSectionPartMap<u64>) {
        mem_sizes.increment(
            part_id::GNU_HASH,
            (size_of::<GnuHashHeader>()
                + C::GNU_HASH_BLOOM_SIZE as usize * self.bloom_count as usize
                + size_of::<u32>() * self.bucket_count as usize
                + size_of::<u32>() * self.num_defs as usize) as u64,
        );
    }

    pub(crate) fn bucket_for_hash(&self, hash: u32) -> u32 {
        hash % self.bucket_count
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub(crate) struct SysvHashLayout {
    pub(crate) bucket_count: u32,
    pub(crate) chain_count: u32,
}

#[derive(derive_more::Debug)]
pub(crate) struct VersionDef {
    #[debug("{}", String::from_utf8_lossy(name))]
    pub(crate) name: Vec<u8>,
    pub(crate) parent_indices: SmallVec<[usize; 1]>,
}

impl VersionDef {
    pub(crate) fn aux_count(&self) -> u16 {
        1 + self.parent_indices.len() as u16
    }

    pub(crate) fn byte_size(&self) -> u64 {
        size_of::<Verdef>() as u64 + size_of::<Verdaux>() as u64 * u64::from(self.aux_count())
    }
}

impl SysvHashLayout {
    fn byte_size(self) -> Result<u64> {
        let words = 2u64
            .checked_add(u64::from(self.bucket_count))
            .and_then(|v| v.checked_add(u64::from(self.chain_count)))
            .context("Too many dynamic symbols for .hash")?;
        Ok(words * size_of::<u32>() as u64)
    }
}

fn finalise_gnu_version_size<'data, C: ElfClass>(
    mem_sizes: &mut OutputSectionPartMap<u64>,
    symbol_db: &SymbolDb<'data, crate::elf::Elf<C>>,
) {
    if symbol_db.output_kind.should_output_symbol_versions() {
        let num_dynamic_symbols = mem_sizes.get(part_id::DYNSYM) / C::SYMTAB_ENTRY_SIZE;
        // Note, sets the GNU_VERSION allocation rather than incrementing it. Assuming there are
        // multiple files in our group, we'll update this same value multiple times, each time
        // with a possibly revised dynamic symbol count. The important thing is that when we're
        // done finalising the group sizes, the GNU_VERSION size should be consistent with the
        // DYNSYM size.
        *mem_sizes.get_mut(part_id::GNU_VERSION) =
            num_dynamic_symbols * crate::elf::GNU_VERSION_ENTRY_SIZE;
    }
}

/// A "common information entry". This is part of the .eh_frame data in ELF.
#[derive(PartialEq, Eq, Hash)]
struct Cie<'data> {
    bytes: &'data [u8],
}

pub(crate) struct CieAtOffset<'data, R: Relocation> {
    /// Offset within .eh_frame
    offset: u32,

    /// The .eh_frame section that the CIE is in. An object can have more than one.
    eh_frame_section_index: object::SectionIndex,

    cie: Cie<'data>,

    /// The relocations that need to be processed if we load this CIE.
    relocations: R::Sequence<'data>,

    /// Whether we've loaded an FDE that references this CIE. CIEs that no loaded FDE references
    /// are left out of the output.
    loaded: bool,

    /// How many of the object's frames come before this CIE, counting all its .eh_frame sections.
    frames_before: u32,

    /// The space in .rela.dyn that we allocated when we loaded this CIE.
    dynamic_relocations: DynamicRelocationSizes,
}

impl<'data, R: Relocation> CieAtOffset<'data, R> {
    pub(crate) fn key<C: ElfClass, A: Arch<Platform = Elf<C>>>(
        &self,
        symbol_id_range: crate::symbol_db::SymbolIdRange,
        symbol_db: &SymbolDb<'data, Elf<C>>,
    ) -> CieKey<'data>
    where
        R: Relocation<Platform = Elf<C>>,
    {
        CieKey {
            bytes: self.cie.bytes,
            relocations: self
                .relocations
                .rel_iter()
                .filter(|rel| {
                    // A relocation that does nothing doesn't make two CIEs different.
                    !matches!(
                        A::relocation_from_raw(rel.raw_type()),
                        Ok(RelocationKindInfo {
                            kind: RelocationKind::None,
                            ..
                        })
                    )
                })
                .map(|rel| {
                    let offset = (rel.offset() - u64::from(self.offset)) as u32;
                    CieRelocationKey {
                        offset,
                        r_type: rel.raw_type().0,
                        addend: rel
                            .addend_at_offset::<A>(self.cie.bytes, u64::from(offset))
                            .unwrap_or(0),
                        symbol_id: rel.symbol().map(|symbol| {
                            symbol_db.definition(symbol_id_range.input_to_id(symbol))
                        }),
                    }
                })
                .collect(),
        }
    }
}

/// What makes two CIEs identical for deduplication: the same bytes, and relocations at the same
/// places with the same types and addends that refer to the same symbols.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct CieKey<'data> {
    bytes: &'data [u8],
    relocations: SmallVec<[CieRelocationKey; 1]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CieRelocationKey {
    /// Offset of the relocation within the CIE.
    offset: u32,
    r_type: u32,
    addend: i64,

    /// The symbol that the relocation refers to, after symbol resolution, if any.
    symbol_id: Option<SymbolId>,
}

/// Where we write a CIE whose FDEs might be in other objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CieLocation {
    pub(crate) group_index: u32,

    /// Offset from the start of the group's part of .eh_frame.
    pub(crate) offset_in_group: u64,
}

/// A CIE that we loaded, and which copy of it the FDEs that reference it use.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SharedCie {
    /// The .eh_frame section that the CIE is in.
    pub(crate) eh_frame_section_index: object::SectionIndex,

    /// The CIE's offset in that section.
    pub(crate) input_offset: u32,

    /// Where we write the copy of this CIE that the object's FDEs reference.
    pub(crate) location: CieLocation,

    /// Whether that copy is this CIE. Otherwise it's an identical CIE that comes earlier in the
    /// output.
    pub(crate) is_written_here: bool,
}

/// The result of `CieDedupPlan::apply`.
#[derive(Debug, Default)]
pub(crate) struct SharedCies {
    by_group: Vec<GroupSharedCies>,
}

#[derive(Debug)]
struct GroupSharedCies {
    /// For each object, the CIEs that we loaded, in input order: ordered by section index, then by
    /// offset.
    cies: Vec<SharedCie>,
    file_offsets: Vec<usize>,
}

impl SharedCies {
    pub(crate) fn for_file(&self, file_id: FileId) -> &[SharedCie] {
        let Some(group) = self.by_group.get(file_id.group()) else {
            return &[];
        };

        &group.cies[group.file_offsets[file_id.file()]..group.file_offsets[file_id.file() + 1]]
    }
}

pub(crate) enum ExceptionFrames<'data, C: ElfClass> {
    Rela(EhFrameEntries<'data, ElfRela<C>>),
    Crel(EhFrameEntries<'data, ElfCrel<C>>),
    Rel(EhFrameEntries<'data, ElfRel<C>>),
}

/// The CIEs and FDEs from an object's .eh_frame sections.
pub(crate) struct EhFrameEntries<'data, R: Relocation> {
    /// Indexed by `FrameIndex`.
    pub(crate) frames: Vec<ExceptionFrame<'data, R>>,

    /// Indexed by `ExceptionFrame::cie_index`.
    pub(crate) cies: Vec<CieAtOffset<'data, R>>,
}

impl<'data, C: ElfClass> ExceptionFrames<'data, C> {
    fn extend(&mut self, other: Self) {
        match (self, other) {
            (ExceptionFrames::Rel(a), ExceptionFrames::Rel(b)) => a.extend(b),
            (ExceptionFrames::Rela(a), ExceptionFrames::Rela(b)) => a.extend(b),
            (ExceptionFrames::Crel(a), ExceptionFrames::Crel(b)) => a.extend(b),
            (a, b) if a.is_empty() => *a = b,
            _ => panic!("Mixed exception frame relocations"),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            ExceptionFrames::Rel(a) => a.is_empty(),
            ExceptionFrames::Rela(a) => a.is_empty(),
            ExceptionFrames::Crel(a) => a.is_empty(),
        }
    }
}

impl<'data, C: ElfClass> Default for ExceptionFrames<'data, C> {
    fn default() -> Self {
        ExceptionFrames::Rela(EhFrameEntries::default())
    }
}

impl<'data, R: Relocation> EhFrameEntries<'data, R> {
    fn extend(&mut self, other: Self) {
        self.frames.extend(other.frames);
        self.cies.extend(other.cies);
    }

    fn is_empty(&self) -> bool {
        self.frames.is_empty() && self.cies.is_empty()
    }

    /// Unloads the frames of sections that ICF folded, and the CIEs that no loaded frame then
    /// references. Returns the number of frames that are still loaded and the size of those frames
    /// and their CIEs.
    fn unload_folded(
        &mut self,
        sections: &[SectionSlot],
        unused_dynamic_relocations: &mut DynamicRelocationSizes,
    ) -> EhFrameSizes {
        let mut sizes = EhFrameSizes {
            num_frames: 0,
            eh_frame_size: 0,
        };
        let mut referenced = vec![false; self.cies.len()];

        for frame in self.frames.iter_mut().filter(|frame| frame.loaded) {
            if matches!(
                sections[frame.target_section.as_usize()],
                SectionSlot::IcfFolded(_)
            ) {
                frame.loaded = false;
            } else {
                sizes.num_frames += 1;
                sizes.eh_frame_size += u64::from(frame.frame_size);
                referenced[frame.cie_index as usize] = true;
            }
        }

        for (cie, referenced) in self.cies.iter_mut().zip(referenced) {
            if referenced {
                sizes.eh_frame_size += cie.cie.bytes.len() as u64;
            } else if cie.loaded {
                cie.loaded = false;
                unused_dynamic_relocations.add(cie.dynamic_relocations);
            }
        }

        sizes
    }
}

impl<'data, R: Relocation> Default for EhFrameEntries<'data, R> {
    fn default() -> Self {
        Self {
            frames: Vec::new(),
            cies: Vec::new(),
        }
    }
}

pub(crate) struct ExceptionFrame<'data, R: Relocation> {
    /// The relocations that need to be processed if we load this frame. The first one is for
    /// pc-begin.
    pub(crate) relocations: R::Sequence<'data>,

    /// Number of bytes required to store this frame.
    pub(crate) frame_size: u32,

    /// The index of the CIE that this frame references.
    pub(crate) cie_index: u32,

    /// The index of the previous frame that is for the same section.
    pub(crate) previous_frame_for_section: Option<FrameIndex>,

    pub(crate) eh_frame_section_index: InputSectionIndex,

    /// The section that this frame describes.
    pub(crate) target_section: InputSectionIndex,

    /// Whether we loaded the section that this frame describes, so we'll write the frame.
    loaded: bool,
}

struct EhFrameSizes {
    num_frames: u64,
    eh_frame_size: u64,
}

impl<'data, C: ElfClass> ExceptionFrames<'data, C> {
    fn len(&self) -> usize {
        match self {
            ExceptionFrames::Rela(f) => f.frames.len(),
            ExceptionFrames::Crel(f) => f.frames.len(),
            ExceptionFrames::Rel(f) => f.frames.len(),
        }
    }

    fn num_cies(&self) -> usize {
        match self {
            ExceptionFrames::Rela(f) => f.cies.len(),
            ExceptionFrames::Crel(f) => f.cies.len(),
            ExceptionFrames::Rel(f) => f.cies.len(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct GroupLayoutExt {
    pub(crate) eh_frame_start_address: u64,
}

#[derive(Debug, Default)]
pub(crate) struct CommonGroupStateExt {
    sorted_section_relocations: DynamicRelocationSizes,
    pub(crate) exception_frame_relocations: usize,
    pub(crate) exception_frame_count: usize,
}

/// Return whether all DT_NEEDED entries for this shared object correspond to input files that
/// we have loaded.
fn has_complete_deps<'data, C: ElfClass>(
    file: &File<'data, C>,
    resources: &layout::GraphResources<'data, '_, Elf<C>>,
) -> bool {
    file.needed_libraries()
        .all(|name| name.is_some_and(|name| resources.layout_resources_ext.sonames.contains(name)))
}

#[derive(Debug)]
pub(crate) struct LayoutResourcesExt<'data> {
    sonames: Sonames<'data>,
    uses_tlsld: AtomicBool,
}

#[derive(Debug)]
struct Sonames<'data>(HashSet<&'data [u8]>);

impl<'data> Sonames<'data> {
    /// Builds an index of the DT_SONAMEs of the input dynamic objects. Note, that we include
    /// --as-needed shared objects that we're not actually linking against. This means that we can
    /// report --no-shlib-undefined errors for shared libraries that have all of their dependencies
    /// as inputs, even if we weren't going to add them as direct dependencies of our output file.
    fn new<C: ElfClass>(groups: &[Group<'data, Elf<C>>]) -> Self {
        timing_phase!("Build SONAME index");

        Sonames(
            groups
                .iter()
                .flat_map(|group| {
                    let objects = match group {
                        Group::Objects(objects) => *objects,
                        _ => &[],
                    };
                    objects.iter().filter_map(|input| {
                        input
                            .parsed
                            .object
                            .dynamic_tag_values()
                            .map(|tag_values| tag_values.lib_name(&input.parsed.input))
                    })
                })
                .collect(),
        )
    }

    fn contains(&self, name: &[u8]) -> bool {
        self.0.contains(name)
    }
}

impl platform::SegmentType for SegmentType {}

impl EpilogueLayoutExt {
    fn gnu_build_id_note_section_size<C: ElfClass>(&self) -> Option<u64> {
        Some(C::NOTE_HEADER_SIZE + GNU_NOTE_NAME.len() as u64 + self.build_id_size? as u64)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProgramSegmentDef {
    pub(crate) segment_type: SegmentType,
    pub(crate) segment_flags: SegmentFlags,
}

/// The different kinds of program segments that we generate based on section properties. Note, this
/// doesn't include the PT_GNU_STACK segment, since it isn't generated in response to any sections
/// because it doesn't contain any.
const PROGRAM_SEGMENT_DEFS: &[ProgramSegmentDef] = &[
    ProgramSegmentDef {
        segment_type: pt::PHDR,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::INTERP,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::NOTE,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::GNU_PROPERTY,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::LOAD,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::LOAD,
        segment_flags: pf::READABLE.with(pf::EXECUTABLE),
    },
    ProgramSegmentDef {
        segment_type: pt::LOAD,
        segment_flags: pf::READABLE.with(pf::WRITABLE),
    },
    ProgramSegmentDef {
        segment_type: pt::LOAD,
        segment_flags: pf::READABLE.with(pf::WRITABLE).with(pf::EXECUTABLE),
    },
    ProgramSegmentDef {
        segment_type: pt::TLS,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::GNU_EH_FRAME,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::GNU_SFRAME,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::DYNAMIC,
        segment_flags: pf::READABLE.with(pf::WRITABLE),
    },
    ProgramSegmentDef {
        segment_type: pt::GNU_RELRO,
        segment_flags: pf::READABLE,
    },
    ProgramSegmentDef {
        segment_type: pt::RISCV_ATTRIBUTES,
        segment_flags: pf::READABLE,
    },
];

pub(crate) const STACK_SEGMENT_DEF: ProgramSegmentDef = ProgramSegmentDef {
    segment_type: pt::GNU_STACK,
    segment_flags: pf::READABLE.with(pf::WRITABLE),
};

impl platform::ProgramSegmentDef for ProgramSegmentDef {
    fn is_writable(self) -> bool {
        self.segment_flags.contains(pf::WRITABLE)
    }

    fn is_executable(self) -> bool {
        self.segment_flags.contains(pf::EXECUTABLE)
    }

    fn always_keep(self) -> bool {
        false
    }

    fn is_loadable(self) -> bool {
        self.segment_type == pt::LOAD
    }

    fn is_stack(self) -> bool {
        self.segment_type == pt::GNU_STACK
    }

    fn is_tls(self) -> bool {
        self.segment_type == pt::TLS
    }

    fn order_key(self) -> usize {
        // Segment types that we put first. Other types
        const TYPE_ORDER: &[SegmentType] = &[pt::PHDR, pt::INTERP, pt::LOAD, pt::DYNAMIC];

        TYPE_ORDER
            .iter()
            .position(|t| *t == self.segment_type)
            .unwrap_or(TYPE_ORDER.len() + self.segment_type.0 as usize)
    }

    fn should_cut_rw_segment_when_ending(self) -> bool {
        self.segment_type == pt::GNU_RELRO
    }

    fn from_linker_script(ptype: u32, flags: u32) -> Self {
        Self {
            segment_type: SegmentType(ptype),
            segment_flags: SegmentFlags(flags),
        }
    }
}

impl std::fmt::Display for ProgramSegmentDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}, {}",
            pt::Display(self.segment_type),
            pf::Display(self.segment_flags),
        )
    }
}

#[derive(Debug)]
pub(crate) struct BuiltInSectionDetails<C: ElfClass> {
    pub(crate) kind: SectionKind<'static, Elf<C>>,
    pub(crate) section_flags: SectionFlags,
    /// Sections to try to link to. The first section that we're outputting is the one used.
    pub(crate) link: &'static [OutputSectionId],
    pub(crate) min_alignment: Alignment,
    pub(crate) element_size: u64,
    pub(crate) ty: SectionType,
    pub(crate) is_relro: bool,
    pub(crate) target_segment_type: Option<SegmentType>,
}

impl<C: ElfClass> Elf<C> {
    fn should_map_file_header<'scope, 'data: 'scope>(
        linker_scripts: impl Iterator<Item = &'scope ProcessedLinkerScript<'data, Self>>,
    ) -> bool {
        let mut has_custom_phdrs = false;
        let mut has_filehdr = false;

        for script in linker_scripts {
            has_custom_phdrs |= !script.program_headers.is_empty();
            has_filehdr |= script.program_headers.iter().any(|phdr| phdr.has_filehdr);
        }

        !has_custom_phdrs || has_filehdr
    }

    const DEFAULT_DEFS: BuiltInSectionDetails<C> = BuiltInSectionDetails {
        kind: Self::primary_section(&[]),
        section_flags: SectionFlags(0),
        link: &[],
        min_alignment: alignment::MIN,
        element_size: 0,
        ty: sht::NULL,
        is_relro: false,
        target_segment_type: None,
    };

    const fn primary_section(name: &'static [u8]) -> SectionKind<'static, Elf<C>> {
        SectionKind::Primary(SectionIdentity::new(
            SectionName(name),
            ElfSectionIdentity::NONE,
        ))
    }

    const SECTION_DEFINITIONS: [BuiltInSectionDetails<C>; ELF_NUM_BUILT_IN_SECTIONS] = {
        let mut defs = [Self::DEFAULT_DEFS; ELF_NUM_BUILT_IN_SECTIONS];

        // A section into which we write headers.
        defs[crate::output_section_id::FILE_HEADER.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(b""),
            section_flags: shf::ALLOC,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::PROGRAM_HEADERS.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(PROGRAM_HEADERS_SECTION_NAME),
            section_flags: shf::ALLOC,
            min_alignment: C::PROGRAM_HEADER_ALIGNMENT,
            target_segment_type: Some(pt::PHDR),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::SECTION_HEADERS.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(SECTION_HEADERS_SECTION_NAME),
            min_alignment: C::SECTION_HEADER_ALIGNMENT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::SHSTRTAB.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(SHSTRTAB_SECTION_NAME),
            ty: sht::STRTAB,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::STRTAB.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(STRTAB_SECTION_NAME),
            ty: sht::STRTAB,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::GOT.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(GOT_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::WRITE.with(shf::ALLOC),
            element_size: C::GOT_ENTRY_SIZE,
            min_alignment: C::GOT_ENTRY_ALIGNMENT,
            is_relro: true,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::GOT_RELR.as_usize()] = BuiltInSectionDetails {
            kind: SectionKind::Secondary(output_section_id::GOT),
            element_size: C::GOT_ENTRY_SIZE,
            min_alignment: C::GOT_ENTRY_ALIGNMENT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::PLT_GOT.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(PLT_GOT_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC.with(shf::EXECINSTR),
            element_size: crate::elf::PLT_ENTRY_SIZE,
            min_alignment: alignment::PLT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::RELA_PLT.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(RELA_PLT_SECTION_NAME),
            ty: sht::RELA,
            section_flags: shf::ALLOC.with(shf::INFO_LINK),
            element_size: C::RELA_ENTRY_SIZE,
            link: &[output_section_id::DYNSYM],
            min_alignment: C::RELA_ENTRY_ALIGNMENT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::REL_PLT.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(linker_utils::elf::secnames::REL_PLT_SECTION_NAME),
            ty: sht::REL,
            section_flags: shf::ALLOC.with(shf::INFO_LINK),
            element_size: C::REL_ENTRY_SIZE,
            link: &[output_section_id::DYNSYM],
            min_alignment: C::RELA_ENTRY_ALIGNMENT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::EH_FRAME.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(EH_FRAME_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC,
            min_alignment: C::ADDRESS_ALIGNMENT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::EH_FRAME_HDR.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(EH_FRAME_HDR_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC,
            min_alignment: alignment::EH_FRAME_HDR,
            target_segment_type: Some(pt::GNU_EH_FRAME),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::SFRAME.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(SFRAME_SECTION_NAME),
            ty: sht::GNU_SFRAME,
            section_flags: shf::ALLOC,
            min_alignment: C::ADDRESS_ALIGNMENT,
            target_segment_type: Some(pt::GNU_SFRAME),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::DYNAMIC.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(DYNAMIC_SECTION_NAME),
            ty: sht::DYNAMIC,
            section_flags: shf::ALLOC.with(shf::WRITE),
            element_size: C::DYNAMIC_ENTRY_SIZE,
            link: &[output_section_id::DYNSTR],
            min_alignment: C::ADDRESS_ALIGNMENT,
            is_relro: true,
            target_segment_type: Some(pt::DYNAMIC),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::HASH.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(HASH_SECTION_NAME),
            ty: sht::HASH,
            section_flags: shf::ALLOC,
            link: &[output_section_id::DYNSYM],
            min_alignment: alignment::SYSV_HASH,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::GNU_HASH.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(GNU_HASH_SECTION_NAME),
            ty: sht::GNU_HASH,
            section_flags: shf::ALLOC,
            element_size: C::GNU_HASH_ENTRY_SIZE,
            link: &[output_section_id::DYNSYM],
            min_alignment: C::GNU_HASH_ALIGNMENT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::DYNSYM.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(DYNSYM_SECTION_NAME),
            ty: sht::DYNSYM,
            section_flags: shf::ALLOC,
            element_size: C::SYMTAB_ENTRY_SIZE,
            link: &[output_section_id::DYNSTR],
            min_alignment: C::SYMTAB_ENTRY_ALIGNMENT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::DYNSTR.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(DYNSTR_SECTION_NAME),
            ty: sht::STRTAB,
            section_flags: shf::ALLOC,
            min_alignment: alignment::MIN,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::INTERP.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(INTERP_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC,
            target_segment_type: Some(pt::INTERP),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::GNU_VERSION.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(GNU_VERSION_SECTION_NAME),
            ty: sht::GNU_VERSYM,
            section_flags: shf::ALLOC,
            element_size: size_of::<Versym>() as u64,
            min_alignment: alignment::VERSYM,
            link: &[output_section_id::DYNSYM],
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::GNU_VERSION_D.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(GNU_VERSION_D_SECTION_NAME),
            ty: sht::GNU_VERDEF,
            section_flags: shf::ALLOC,
            min_alignment: C::VERSION_D_ALIGNMENT,
            link: &[output_section_id::DYNSTR],
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::GNU_VERSION_R.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(GNU_VERSION_R_SECTION_NAME),
            ty: sht::GNU_VERNEED,
            section_flags: shf::ALLOC,
            min_alignment: C::VERSION_R_ALIGNMENT,
            link: &[output_section_id::DYNSTR],
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::NOTE_GNU_PROPERTY.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(NOTE_GNU_PROPERTY_SECTION_NAME),
            ty: sht::NOTE,
            section_flags: shf::ALLOC,
            min_alignment: C::GNU_PROPERTY_ALIGNMENT,
            target_segment_type: Some(pt::GNU_PROPERTY),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::NOTE_GNU_BUILD_ID.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(NOTE_GNU_BUILD_ID_SECTION_NAME),
            ty: sht::NOTE,
            section_flags: shf::ALLOC,
            min_alignment: alignment::NOTE_GNU_BUILD_ID,
            ..Self::DEFAULT_DEFS
        };
        // Multi-part generated sections
        defs[output_section_id::SYMTAB_LOCAL.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(SYMTAB_SECTION_NAME),
            ty: sht::SYMTAB,
            element_size: C::SYMTAB_ENTRY_SIZE,
            min_alignment: C::SYMTAB_ENTRY_ALIGNMENT,
            link: &[output_section_id::STRTAB],
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::SYMTAB_GLOBAL.as_usize()] = BuiltInSectionDetails {
            kind: SectionKind::Secondary(output_section_id::SYMTAB_LOCAL),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::RELA_DYN_RELATIVE.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(RELA_DYN_SECTION_NAME),
            ty: sht::RELA,
            section_flags: shf::ALLOC,
            element_size: C::RELA_ENTRY_SIZE,
            min_alignment: C::RELA_ENTRY_ALIGNMENT,
            link: &[output_section_id::DYNSYM],
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::RELA_DYN_GENERAL.as_usize()] = BuiltInSectionDetails {
            kind: SectionKind::Secondary(output_section_id::RELA_DYN_RELATIVE),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::REL_DYN_RELATIVE.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(linker_utils::elf::secnames::REL_DYN_SECTION_NAME),
            ty: sht::REL,
            section_flags: shf::ALLOC,
            element_size: C::REL_ENTRY_SIZE,
            min_alignment: C::RELA_ENTRY_ALIGNMENT,
            link: &[output_section_id::DYNSYM],
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::REL_DYN_GENERAL.as_usize()] = BuiltInSectionDetails {
            kind: SectionKind::Secondary(output_section_id::REL_DYN_RELATIVE),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::RELR_DYN.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(RELR_DYN_SECTION_NAME),
            ty: sht::RELR,
            section_flags: shf::ALLOC,
            element_size: C::RELR_ENTRY_SIZE,
            min_alignment: C::RELR_ENTRY_ALIGNMENT,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::RISCV_ATTRIBUTES.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(RISCV_ATTRIBUTES_SECTION_NAME),
            ty: sht::RISCV_ATTRIBUTES,
            target_segment_type: Some(pt::RISCV_ATTRIBUTES),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::RELRO_PADDING.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(RELRO_PADDING_SECTION_NAME),
            ty: sht::NOBITS,
            section_flags: shf::ALLOC.with(shf::WRITE),
            is_relro: true,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::SYMTAB_SHNDX_LOCAL.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(SYMTAB_SHNDX_SECTION_NAME),
            ty: sht::SYMTAB_SHNDX,
            element_size: SYMTAB_SHNDX_ENTRY_SIZE,
            min_alignment: alignment::SYMTAB_SHNDX_ENTRY,
            link: &[output_section_id::SYMTAB_LOCAL],
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::SYMTAB_SHNDX_GLOBAL.as_usize()] = BuiltInSectionDetails {
            kind: SectionKind::Secondary(output_section_id::SYMTAB_SHNDX_LOCAL),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::GDB_INDEX.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(GDB_INDEX_SECTION_NAME),
            ty: sht::PROGBITS,
            ..Self::DEFAULT_DEFS
        };
        // Start of regular sections
        defs[output_section_id::RODATA.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(RODATA_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::INIT_ARRAY.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(INIT_ARRAY_SECTION_NAME),
            ty: sht::INIT_ARRAY,
            section_flags: shf::ALLOC.with(shf::WRITE),
            element_size: C::ADDRESS_SIZE,
            min_alignment: C::ADDRESS_ALIGNMENT,
            is_relro: true,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::FINI_ARRAY.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(FINI_ARRAY_SECTION_NAME),
            ty: sht::FINI_ARRAY,
            section_flags: shf::ALLOC.with(shf::WRITE),
            element_size: C::ADDRESS_SIZE,
            min_alignment: C::ADDRESS_ALIGNMENT,
            is_relro: true,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::PREINIT_ARRAY.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(PREINIT_ARRAY_SECTION_NAME),
            ty: sht::PREINIT_ARRAY,
            section_flags: shf::ALLOC.with(shf::WRITE),
            is_relro: true,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::SDATA.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(SDATA_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC.with(shf::WRITE),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::SBSS.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(SBSS_SECTION_NAME),
            ty: sht::NOBITS,
            section_flags: shf::ALLOC.with(shf::WRITE),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::TEXT.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(TEXT_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC.with(shf::EXECINSTR),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::INIT.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(INIT_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC.with(shf::EXECINSTR),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::FINI.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(FINI_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC.with(shf::EXECINSTR),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::DATA.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(DATA_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC.with(shf::WRITE),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::TDATA.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(TDATA_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::WRITE.with(shf::ALLOC).with(shf::TLS),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::TBSS.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(TBSS_SECTION_NAME),
            ty: sht::NOBITS,
            section_flags: shf::WRITE.with(shf::ALLOC).with(shf::TLS),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::BSS.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(BSS_SECTION_NAME),
            ty: sht::NOBITS,
            section_flags: shf::ALLOC.with(shf::WRITE),
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::COMMENT.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(COMMENT_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::STRINGS.with(shf::MERGE),
            element_size: 1,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::GCC_EXCEPT_TABLE.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(GCC_EXCEPT_TABLE_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::NOTE_ABI_TAG.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(NOTE_ABI_TAG_SECTION_NAME),
            ty: sht::NOTE,
            section_flags: shf::ALLOC,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::DATA_REL_RO.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(DATA_REL_RO_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC.with(shf::WRITE),
            is_relro: true,
            ..Self::DEFAULT_DEFS
        };
        defs[output_section_id::TOC.as_usize()] = BuiltInSectionDetails {
            kind: Self::primary_section(TOC_SECTION_NAME),
            ty: sht::PROGBITS,
            section_flags: shf::ALLOC.with(shf::WRITE),
            min_alignment: C::ADDRESS_ALIGNMENT,
            is_relro: true,
            ..Self::DEFAULT_DEFS
        };

        defs
    };
}

pub(crate) const fn relocation_entry_size<C: ElfClass, A: Arch>() -> u64 {
    if A::DEFAULT_RELOCATION_TYPE.0 == sht::REL.0 {
        C::REL_ENTRY_SIZE
    } else {
        C::RELA_ENTRY_SIZE
    }
}

impl<C: ElfClass> platform::BuiltInSectionDetails for BuiltInSectionDetails<C> {}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DynamicSymbolDefinitionExt {
    pub(crate) hash: u32,
    pub(crate) version: object::elf::VersymIndex,
}

fn load_section_relocations<'scope, 'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    state: &layout::ObjectLayoutState<'data, Elf<C>>,
    common: &mut CommonGroupState<'data, Elf<C>>,
    queue: &mut layout::LocalWorkQueue<Elf<C>>,
    resources: &'scope layout::GraphResources<'data, '_, Elf<C>>,
    section_index: object::SectionIndex,
    scope: &Scope<'scope>,
) -> Result {
    let mut relr_writer = RelrEncoder::default();
    let section_header = state.object.section(section_index)?;

    let section_part_id =
        state.section_part_id(section_index, &resources.symbol_db.section_part_ids);
    let is_sframe = section_part_id.output_section_id::<Elf<C>>() == output_section_id::SFRAME;

    let section_bytes = state.object.raw_section_data(section_header)?;
    state
        .relocations(section_index)?
        .for_each::<A>(section_bytes, {
            #[inline(always)]
            |rel| {
                if is_sframe
                    && refers_to_discarded_comdat_copy(state.object, &state.section_groups, &rel)?
                {
                    return Ok(RelocationModifier::Normal);
                }
                process_relocation::<C, A, _>(
                    state,
                    common,
                    &rel,
                    section_header,
                    section_part_id,
                    resources,
                    queue,
                    false,
                    scope,
                    &mut relr_writer,
                )
            }
        })
        .with_context(|| {
            format!(
                "Failed to copy section {} from file {state}",
                layout::section_debug::<Elf<C>>(state.object, section_index)
            )
        })
}

/// Returns whether `rel` refers to a section that we discarded because we kept another copy of its
/// COMDAT group. The assembler writes an SFrame FDE for each copy of a COMDAT function, so .sframe
/// can have relocations like this. We don't load anything for them, and the writer drops their
/// FDEs.
pub(crate) fn refers_to_discarded_comdat_copy<C: ElfClass, R: Relocation<Platform = Elf<C>>>(
    object: &File<'_, C>,
    section_groups: &crate::comdat::ObjectSectionGroups,
    rel: &R,
) -> Result<bool> {
    let Some(symbol_index) = rel.symbol() else {
        return Ok(false);
    };
    let symbol = object.symbol(symbol_index)?;
    Ok(object
        .symbol_section(symbol, symbol_index)?
        .is_some_and(|section_index| section_groups.is_discarded(section_index)))
}

pub(crate) const fn relr_bitmap_slots<C: ElfClass>() -> u64 {
    C::RELR_ENTRY_SIZE * 8 - 1
}

struct RelrBitmap<C: ElfClass> {
    range: Range<u64>,
    encoded: u64,
    class: PhantomData<C>,
}

impl<C: ElfClass> RelrBitmap<C> {
    // Return bitmap starting after the current address.
    fn after(address: u64) -> Self {
        let start = address + C::RELR_ENTRY_SIZE;
        Self {
            range: start..start + relr_bitmap_slots::<C>() * C::RELR_ENTRY_SIZE,
            encoded: 1,
            class: PhantomData,
        }
    }

    // Return bitmap that will follow after the current bitmap range.
    fn next(&self) -> Self {
        let address_range = relr_bitmap_slots::<C>() * C::RELR_ENTRY_SIZE;
        Self {
            range: self.range.start + address_range..self.range.end + address_range,
            encoded: 1,
            class: PhantomData,
        }
    }

    // Encoding address if properly aligned and fits in the current range. If fits, true is
    // returned.
    fn insert(&mut self, address: u64) -> bool {
        let offset = address.wrapping_sub(self.range.start);
        if !self.range.contains(&address) || !offset.is_multiple_of(C::RELR_ENTRY_SIZE) {
            false
        } else {
            self.encoded |= 1 << (offset / C::RELR_ENTRY_SIZE + 1);
            true
        }
    }
}

/// Tracks RELR bitmap packing within one input section. Runs deliberately don't
/// cross section boundaries because layout of separate sections is parallel.
#[derive(Default)]
enum RelrState<C: ElfClass> {
    #[default]
    NoRun,
    AddressOnly {
        next_bitmap: RelrBitmap<C>,
    },
    WithBitmap {
        bitmap: RelrBitmap<C>,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum RelrEntryEncoding {
    New,
    Update,
}

#[derive(Default)]
pub(crate) struct RelrEncoder<C: ElfClass> {
    state: RelrState<C>,
}

// RELR bitmap packing state used for both allocation and the actual writing of relocations
// to the output stream.
impl<C: ElfClass> RelrEncoder<C> {
    pub(crate) fn encode(
        &mut self,
        address: u64,
        mut encode_fn: impl FnMut(u64, RelrEntryEncoding) -> Result,
    ) -> Result {
        self.state = match std::mem::take(&mut self.state) {
            RelrState::NoRun => {
                encode_fn(address, RelrEntryEncoding::New)?;
                RelrState::AddressOnly {
                    next_bitmap: RelrBitmap::after(address),
                }
            }
            RelrState::AddressOnly { mut next_bitmap } => {
                if next_bitmap.insert(address) {
                    encode_fn(next_bitmap.encoded, RelrEntryEncoding::New)?;
                    RelrState::WithBitmap {
                        bitmap: next_bitmap,
                    }
                } else {
                    encode_fn(address, RelrEntryEncoding::New)?;
                    RelrState::AddressOnly {
                        next_bitmap: RelrBitmap::after(address),
                    }
                }
            }
            RelrState::WithBitmap { mut bitmap } => {
                if bitmap.insert(address) {
                    encode_fn(bitmap.encoded, RelrEntryEncoding::Update)?;
                    RelrState::WithBitmap { bitmap }
                } else {
                    // Current window has bits — try next window.
                    // lld only advances to a new bitmap if the current one is
                    // non-empty (breaks on empty bitmap). Same rule here.
                    let mut next_bitmap = bitmap.next();
                    if next_bitmap.insert(address) {
                        encode_fn(next_bitmap.encoded, RelrEntryEncoding::New)?;
                        RelrState::WithBitmap {
                            bitmap: next_bitmap,
                        }
                    } else {
                        // Gap too large — start new address entry.
                        encode_fn(address, RelrEntryEncoding::New)?;
                        RelrState::AddressOnly {
                            next_bitmap: RelrBitmap::after(address),
                        }
                    }
                }
            }
        };
        Ok(())
    }
}

#[inline(always)]
fn process_relocation<
    'data,
    'scope,
    C: ElfClass,
    A: Arch<Platform = Elf<C>>,
    R: Relocation<Platform = Elf<C>>,
>(
    object: &ObjectLayoutState<'data, Elf<C>>,
    common: &mut CommonGroupState<'data, Elf<C>>,
    rel: &R,
    section: &<A::Platform as Platform>::SectionHeader,
    section_part_id: PartId,
    resources: &'scope layout::GraphResources<'data, '_, Elf<C>>,
    queue: &mut layout::LocalWorkQueue<Elf<C>>,
    is_debug_section: bool,
    scope: &Scope<'scope>,
    relr_writer: &mut RelrEncoder<C>,
) -> Result<RelocationModifier> {
    let Some(local_sym_index) = rel.symbol() else {
        return Ok(RelocationModifier::Normal);
    };

    let local_symbol_id = object.symbol_id_range.input_to_id(local_sym_index);
    let symbol_id = resources.symbol_db.definition(local_symbol_id);
    let mut flags = resources.local_flags_for_symbol(symbol_id);
    flags.merge(resources.local_flags_for_symbol(local_symbol_id));
    let mut classified = classify_symbol_relocation::<C, A, R>(
        object.object,
        rel,
        section,
        resources.symbol_db.args,
        resources.symbol_db.output_kind,
        flags,
    )?;

    materialize_relocation_requirements::<C, A>(
        common,
        section,
        section_part_id,
        resources,
        is_debug_section,
        relr_writer,
        &mut classified,
        symbol_id,
    )?;

    let previous_flags =
        note_relocation_symbol_reference::<C, A>(&classified, symbol_id, resources, queue, scope);

    if !is_debug_section {
        crate::thunks::handle_thunk_extensions_for_relocation::<A>(
            section_part_id,
            resources,
            local_symbol_id,
            symbol_id,
            classified.r_type,
        );
    }

    layout::check_for_undefined::<A>(
        object,
        section,
        classified.rel_offset,
        local_sym_index,
        classified.flags,
        symbol_id,
        resources,
    )?;

    if classified.flags_to_add.needs_copy_relocation() && !previous_flags.needs_copy_relocation() {
        queue.send_copy_relocation_request::<A>(symbol_id, resources, scope);
    }

    Ok(classified.next_modifier)
}

/// Symbol and relocation-kind info needed for both GC edges and output accounting.
pub(crate) struct ClassifiedSymbolRelocation {
    /// Definition (and local) value flags before this relocation's contributions.
    flags: ValueFlags,
    pub(crate) flags_to_add: ValueFlags,
    pub(crate) rel_offset: u64,
    r_type: object::elf::RelocationType,
    pub(crate) rel_kind: linker_utils::elf::RelocationKind,
    rel_size: RelocationSize,
    pub(crate) next_modifier: RelocationModifier,
    section_is_writable: bool,
}

pub(crate) fn can_relax_symbol(
    flags: ValueFlags,
    output_kind: OutputKind,
    is_linker_script_symbol: bool,
) -> bool {
    !(is_linker_script_symbol && output_kind.is_position_independent() && !flags.is_absolute())
}

pub(crate) fn should_apply_relaxation(
    args: &ElfArgs,
    relaxation: &impl platform::Relaxation,
) -> bool {
    args.should_relax() || relaxation.is_mandatory()
}

/// Determine the effective relocation kind and initial requirements for a symbol reference.
#[inline(always)]
pub(crate) fn classify_symbol_relocation<
    'data,
    C: ElfClass,
    A: Arch<Platform = Elf<C>>,
    R: Relocation<Platform = Elf<C>>,
>(
    object: &File<'data, C>,
    rel: &R,
    section: &<A::Platform as Platform>::SectionHeader,
    args: &ElfArgs,
    output_kind: OutputKind,
    flags: ValueFlags,
) -> Result<ClassifiedSymbolRelocation> {
    let rel_offset = rel.offset();
    let r_type = rel.raw_type();
    let section_flags = section.sh_flags(LittleEndian);

    let mut next_modifier = RelocationModifier::Normal;
    let mut flags_to_add = ValueFlags::empty();
    let is_linker_script_symbol = flags.is_linker_script_symbol();
    let can_relax = can_relax_symbol(flags, output_kind, is_linker_script_symbol);

    let section_bytes = object.raw_section_data(section)?;

    let relaxation = if can_relax {
        A::new_relaxation(
            r_type,
            section_bytes,
            rel_offset,
            flags,
            output_kind,
            section_flags,
            None,
            1,
            0,
            rel.addend::<A>(section_bytes)?,
            None,
        )
        .filter(|relaxation| should_apply_relaxation(args, relaxation))
    } else {
        None
    };

    let rel_info = if let Some(relaxation) = relaxation {
        next_modifier = relaxation.next_modifier();
        if relaxation.needs_got_fallback() {
            flags_to_add |= ValueFlags::GOT;
        }
        relaxation.rel_info()
    } else {
        A::relocation_from_raw(r_type)?
    };

    Ok(ClassifiedSymbolRelocation {
        flags,
        flags_to_add: flags_to_add | layout::resolution_flags(rel_info.kind),
        rel_offset,
        r_type,
        rel_kind: rel_info.kind,
        rel_size: rel_info.size,
        next_modifier,
        section_is_writable: section.is_writable(),
    })
}

/// Account for GOT/PLT/dynamic-reloc/TLS sizes implied by this relocation.
#[inline(always)]
fn materialize_relocation_requirements<'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    common: &mut CommonGroupState<'data, Elf<C>>,
    section: &<A::Platform as Platform>::SectionHeader,
    section_part_id: PartId,
    resources: &layout::GraphResources<'data, '_, Elf<C>>,
    is_debug_section: bool,
    relr_writer: &mut RelrEncoder<C>,
    classified: &mut ClassifiedSymbolRelocation,
    symbol_id: SymbolId,
) -> Result {
    let args = resources.symbol_db.args;
    let rel_offset = classified.rel_offset;
    relocation_requirements::<C, A, _, _>(
        args,
        resources.symbol_db.output_kind,
        section,
        is_debug_section,
        classified,
        || resources.symbol_db.symbol_name_for_display(symbol_id),
        || resources.symbol_debug(symbol_id),
        |requirement| {
            match requirement {
                RelocationRequirement::StaticTls => {
                    resources
                        .has_static_tls
                        .store(true, atomic::Ordering::Relaxed);
                }
                RelocationRequirement::Tlsld => {
                    if !resources
                        .layout_resources_ext
                        .uses_tlsld
                        .load(atomic::Ordering::Relaxed)
                    {
                        resources
                            .layout_resources_ext
                            .uses_tlsld
                            .store(true, atomic::Ordering::Relaxed);
                    }
                }
                RelocationRequirement::Textrel => {
                    resources.has_textrel.store(true, atomic::Ordering::Relaxed);
                }
                RelocationRequirement::DynamicRelocation => {
                    common.allocate(
                        A::dyn_rel_general_part_id(),
                        relocation_entry_size::<C, A>(),
                    );
                }
                RelocationRequirement::RelativeRelocation => {
                    // The .eh_frame writer always emits RELA because it can move individual
                    // entries.
                    if args.is_relr_enabled()
                        && section_part_id != part_id::EH_FRAME
                        && can_pack_relative_relocation(
                            section.sh_addralign(LittleEndian).into(),
                            rel_offset,
                        )
                    {
                        relr_writer.encode(rel_offset, |_, encoding| {
                            if matches!(encoding, RelrEntryEncoding::New) {
                                common.allocate(part_id::RELR_DYN, C::RELR_ENTRY_SIZE);
                            }
                            Ok(())
                        })?;
                    } else {
                        common.allocate(
                            A::dyn_rel_relative_part_id(),
                            relocation_entry_size::<C, A>(),
                        );
                    }
                }
            }
            Ok(())
        },
    )
}

/// Effects on output state beyond the bytes of the relocated section.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RelocationRequirement {
    DynamicRelocation,
    RelativeRelocation,
    StaticTls,
    Tlsld,
    Textrel,
}

#[inline(always)]
pub(crate) fn relocation_requirements<
    C: ElfClass,
    A: Arch<Platform = Elf<C>>,
    N: std::fmt::Display,
    D: std::fmt::Display,
>(
    args: &ElfArgs,
    output_kind: OutputKind,
    section: &<A::Platform as Platform>::SectionHeader,
    is_debug_section: bool,
    classified: &mut ClassifiedSymbolRelocation,
    symbol_name: impl Fn() -> N,
    symbol_debug: impl Fn() -> D,
    mut require: impl FnMut(RelocationRequirement) -> Result,
) -> Result {
    let section_flags = section.sh_flags(LittleEndian);
    let flags = classified.flags;
    let r_type = classified.r_type;
    let section_is_writable = classified.section_is_writable;
    let flags_to_add = &mut classified.flags_to_add;
    let rel_kind = classified.rel_kind;

    // Keep the named symbol live, but the GOT base is local even when the operand is
    // interposable. No dynamic or copy relocation is needed.
    if rel_kind == RelocationKind::GotBaseRelative {
        return Ok(());
    }

    let require_address_sized_relocation = {
        #[inline(always)]
        || -> Result {
            (classified.rel_size == RelocationSize::ByteSize(C::ADDRESS_SIZE as u8))
                .then_some(())
                .with_context(|| {
                    format!(
                        "Relocation {} against symbol `{}` cannot use a runtime address relocation: \
                         a full {}-byte address field is required",
                        A::rel_type_to_string(r_type),
                        symbol_name(),
                        C::ADDRESS_SIZE,
                    )
                })
        }
    };

    if !section_flags.is_alloc() {
        // Non-alloc sections never get dynamic relocations, so there's nothing to do here.
    } else if rel_kind.is_tls() {
        // A local-exec access is an offset from the thread pointer into the executable's TLS
        // block. A shared object's TLS block is placed at runtime, so that offset can't be known.
        if matches!(rel_kind, RelocationKind::TpOff | RelocationKind::TpOffNeg)
            && output_kind.is_shared_object()
        {
            bail!(
                "relocation {} against symbol `{}` cannot be used when making a shared object; \
                recompile with -fPIC",
                A::rel_type_to_string(r_type),
                symbol_name(),
            );
        }

        if does_relocation_require_static_tls(rel_kind) {
            require(RelocationRequirement::StaticTls)?;
        }

        if layout::needs_tlsld(rel_kind) {
            require(RelocationRequirement::Tlsld)?;
        }
    } else if rel_kind == RelocationKind::SymbolSize
        && needs_dynamic_symbol_size_relocation(flags, output_kind)
    {
        if !section_is_writable {
            bail!(
                "Cannot apply dynamic relocation {} to read-only section for symbol `{}`",
                A::rel_type_to_string(r_type),
                symbol_name(),
            );
        }

        require(RelocationRequirement::DynamicRelocation)?;
    } else if flags_to_add.needs_direct() && flags.is_interposable() {
        if output_kind.is_shared_object() && A::is_disallowed_for_interposable_symbols(r_type) {
            bail!(
                "relocation {} cannot be used when making a shared object; \
                recompile with -fPIC",
                A::rel_type_to_string(r_type),
            );
        }

        // Dynamic absolute relocations write a full address, so narrower references need
        // a copy relocation or canonical PLT even when the section is writable.
        let is_narrow_absolute = rel_kind == RelocationKind::Absolute
            && classified.rel_size != RelocationSize::ByteSize(C::ADDRESS_SIZE as u8);

        if rel_kind == RelocationKind::Absolute && output_kind.is_position_independent() {
            require_address_sized_relocation()?;
        }

        let needs_plt_for_call = classified.rel_size.is_ppc64_branch();

        if !needs_plt_for_call && section_is_writable && !is_narrow_absolute {
            require(RelocationRequirement::DynamicRelocation)?;
        } else if needs_plt_for_call {
            flags_to_add.remove(ValueFlags::DIRECT);
            // Omit CANONICAL_PLT. Its non-zero st_value would be a definition to glibc, so ld.so
            // would call the ppc64 stub with its own r2.
            *flags_to_add |= ValueFlags::PLT | ValueFlags::GOT;
        } else if flags.is_function() {
            flags_to_add.remove(ValueFlags::DIRECT);
            *flags_to_add |= ValueFlags::PLT | ValueFlags::GOT | ValueFlags::CANONICAL_PLT;
        } else if !flags.is_absolute() {
            match args.copy_relocations_enabled() {
                crate::args::CopyRelocations::Allowed => {
                    *flags_to_add |= ValueFlags::COPY_RELOCATION;
                }
                crate::args::CopyRelocations::Disallowed(reason) => {
                    // Text relocations against interposable symbols are not supported, so if we
                    // can't apply a copy relocation, we error instead.
                    bail!(
                        "Direct relocation ({}) to dynamic symbol requires a copy relocation, \
                        but copy relocations are disabled because {reason}. {}",
                        A::rel_type_to_string(r_type),
                        symbol_debug(),
                    );
                }
            }
        }

        if rel_kind == RelocationKind::Absolute
            && output_kind.is_position_independent()
            && !section_is_writable
            && !flags.is_absolute()
        {
            require(RelocationRequirement::Textrel)?;
            require(RelocationRequirement::RelativeRelocation)?;
        }
    } else if flags.is_ifunc()
        && rel_kind == RelocationKind::Absolute
        && A::absolute_ifunc_needs_irelative(output_kind, section_is_writable)
    {
        require_address_sized_relocation()?;

        if !section_is_writable {
            require(RelocationRequirement::Textrel)?;
        }
        require(RelocationRequirement::DynamicRelocation)?;
    } else if output_kind.is_position_independent()
        && rel_kind == RelocationKind::Absolute
        && (flags.has_link_time_address()
            || (flags.is_ifunc() && A::ifunc_address_uses_plt(output_kind)))
    {
        if section_is_writable {
            require_address_sized_relocation()?;

            if flags.is_linker_script_symbol() {
                require(RelocationRequirement::DynamicRelocation)?;
            } else {
                require(RelocationRequirement::RelativeRelocation)?;
            }
        } else if !is_debug_section {
            bail!(
                "Cannot apply relocation {} to read-only section. \
                Please recompile with -fPIC or link with -no-pie",
                A::rel_type_to_string(r_type),
            );
        }
    }

    // For ifunc symbols with GOT-relative references (like R_X86_64_GOTPCRELX), we need a
    // separate GOT entry for address equality. The main GOT entry will be used by the PLT stub
    // with an IRELATIVE relocation, while this extra entry will contain the PLT stub address so
    // that all references to the ifunc return the same address.

    let relocation_needs_got = flags_to_add.needs_got();
    let relocation_needs_got_for_address = relocation_needs_got && !flags_to_add.needs_plt();

    if flags.is_function() && relocation_needs_got_for_address {
        *flags_to_add |= ValueFlags::GOT_FOR_PLT_ENTRY;
    }

    if flags.is_ifunc() && !output_kind.is_static_executable() {
        *flags_to_add |= ValueFlags::GOT | ValueFlags::PLT;
    }

    if flags.is_ifunc() && relocation_needs_got && A::ifunc_address_uses_plt(output_kind) {
        *flags_to_add |= ValueFlags::IFUNC_GOT_FOR_ADDRESS;
    }

    Ok(())
}

/// Record a reference from a live section and enqueue graph work if needed.
#[inline(always)]
fn note_relocation_symbol_reference<'data, 'scope, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    classified: &ClassifiedSymbolRelocation,
    symbol_id: SymbolId,
    resources: &'scope layout::GraphResources<'data, '_, Elf<C>>,
    queue: &mut layout::LocalWorkQueue<Elf<C>>,
    scope: &Scope<'scope>,
) -> ValueFlags {
    let flags = classified.flags;
    let flags_to_add = classified.flags_to_add;

    let atomic_flags = &resources.per_symbol_flags.get_atomic(symbol_id);
    let previous_flags = atomic_flags.fetch_or(flags_to_add);

    if !previous_flags.has_resolution() {
        if flags.is_ifunc() && resources.symbol_db.output_kind.is_static_executable() {
            atomic_flags.fetch_or(ValueFlags::GOT | ValueFlags::PLT);
        }

        queue.send_symbol_request::<A>(symbol_id, resources, scope);
    }

    previous_flags
}

/// Returns whether the supplied relocation type requires static TLS. If true and we're writing a
/// shared object, then the STATIC_TLS will be set in the shared object which is a signal to the
/// runtime loader that the shared object cannot be loaded at runtime (e.g. with dlopen).
fn does_relocation_require_static_tls(rel_kind: RelocationKind) -> bool {
    layout::resolution_flags(rel_kind) == ValueFlags::GOT_TLS_OFFSET
}

#[derive(Default, Debug)]
pub(crate) struct PreludeLayoutStateExt {
    needs_tlsld_got_entry: bool,
    shstrtab_size: u64,
}

#[derive(Default, Debug)]
pub(crate) struct PreludeLayoutExt {
    pub(crate) got_plt_header_entries: u64,
    pub(crate) tlsld_got_entry: Option<NonZeroU64>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ResolutionExt {
    /// The base GOT address for this resolution. For pointers to symbols the GOT entry will
    /// contain a single pointer. For TLS variables there can be up to 3 pointers. If
    /// ValueFlags::GOT_TLS_OFFSET is set, then that will be the first value. If
    /// ValueFlags::GOT_TLS_MODULE is set, then there will be a pair of values (module and
    /// offset within module).
    pub(crate) got_address: Option<NonZeroU64>,
    pub(crate) plt_address: Option<NonZeroU64>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SymtabShndxEntry {
    pub(crate) _shndx: u32,
}

pub(crate) enum ImportedSymbolKind {
    Undefined,
    CopyRelocation,
    CanonicalPlt,
}

pub(crate) fn imported_symbol_kind(
    flags: ValueFlags,
    owned_by_dynamic_object: bool,
) -> ImportedSymbolKind {
    if flags.needs_copy_relocation() {
        ImportedSymbolKind::CopyRelocation
    } else if flags.needs_canonical_plt() && owned_by_dynamic_object {
        ImportedSymbolKind::CanonicalPlt
    } else {
        ImportedSymbolKind::Undefined
    }
}

#[derive(Clone, Copy)]
pub(crate) enum GotRelocationKind {
    None,
    JumpSlot,
    DynamicSymbol,
    Ifunc,
    LinkerScript,
    Relative,
}

pub(crate) fn got_relocation_kind(
    flags: ValueFlags,
    output_kind: OutputKind,
    is_linker_script_symbol: bool,
    args: &ElfArgs,
) -> GotRelocationKind {
    if flags.needs_canonical_plt()
        || (args.is_plt_marking_enabled()
            && flags.needs_plt()
            && flags.needs_dynamic_symbol_relocation())
    {
        GotRelocationKind::JumpSlot
    } else if flags.needs_dynamic_symbol_relocation() {
        GotRelocationKind::DynamicSymbol
    } else if flags.is_ifunc() {
        GotRelocationKind::Ifunc
    } else if is_linker_script_symbol && output_kind.is_position_independent() {
        GotRelocationKind::LinkerScript
    } else if flags.has_link_time_address() && output_kind.is_position_independent() {
        GotRelocationKind::Relative
    } else {
        GotRelocationKind::None
    }
}

pub(crate) enum TlsOffsetRelocationKind {
    None,
    Symbol,
    Local,
}

pub(crate) fn tls_offset_relocation_kind(
    flags: ValueFlags,
    output_kind: OutputKind,
) -> TlsOffsetRelocationKind {
    if flags.needs_dynamic_symbol_relocation() {
        TlsOffsetRelocationKind::Symbol
    } else if output_kind.is_shared_object() {
        TlsOffsetRelocationKind::Local
    } else {
        TlsOffsetRelocationKind::None
    }
}

pub(crate) fn needs_tls_dynamic_offset_relocation(flags: ValueFlags) -> bool {
    flags.is_interposable() && flags.needs_dynamic_symbol_relocation()
}

pub(crate) fn needs_tls_module_relocation(flags: ValueFlags, output_kind: OutputKind) -> bool {
    !output_kind.is_executable() || flags.is_dynamic()
}

pub(crate) fn needs_dynamic_symbol_size_relocation(
    flags: ValueFlags,
    output_kind: OutputKind,
) -> bool {
    flags.is_interposable() && (flags.is_dynamic() || output_kind.is_shared_object())
}

pub(crate) fn can_pack_relative_relocation(section_alignment: u64, offset: u64) -> bool {
    // Only even addresses can use RELR. For sections with alignment < 2, we can't be sure at the
    // time of allocation whether an address will be even or odd, so refuse use of RELR for
    // relocations in such sections.
    section_alignment >= 2 && can_encode_relr_address(offset)
}

pub(crate) fn can_encode_relr_address(address: u64) -> bool {
    // The low bit distinguishes bitmap entries from address entries.
    address.is_multiple_of(2)
}

/// Returns true if this GOT entry should go to GOT_RELR (bitmap-packed)
/// rather than GOT (flat RELR or RELA).
pub(crate) fn is_got_relr_eligible(
    flags: ValueFlags,
    args: &ElfArgs,
    output_kind: OutputKind,
    is_linker_script_symbol: bool,
) -> bool {
    args.is_relr_enabled()
        && !flags.is_ifunc()
        && !flags.needs_dynamic_symbol_relocation()
        && flags.has_link_time_address()
        && !flags.is_downgraded_to_local()
        && !is_linker_script_symbol
        && output_kind.is_position_independent()
}

fn got_relr_bitmap_relr_count<C: ElfClass>(n: u64) -> u64 {
    if n == 0 {
        0
    } else {
        1 + n.saturating_sub(1).div_ceil(relr_bitmap_slots::<C>())
    }
}

fn allocate_got<C: ElfClass>(
    num_entries: u64,
    memory_offsets: &mut OutputSectionPartMap<u64>,
) -> NonZeroU64 {
    let got_address = NonZeroU64::new(memory_offsets.get(part_id::GOT)).unwrap();
    memory_offsets.increment(part_id::GOT, C::GOT_ENTRY_SIZE * num_entries);
    got_address
}

fn allocate_got_relr<C: ElfClass>(memory_offsets: &mut OutputSectionPartMap<u64>) -> NonZeroU64 {
    let got_address = NonZeroU64::new(memory_offsets.get(part_id::GOT_RELR)).unwrap();
    memory_offsets.increment(part_id::GOT_RELR, C::GOT_ENTRY_SIZE);
    got_address
}

fn allocate_plt(memory_offsets: &mut OutputSectionPartMap<u64>, entry_size: u64) -> NonZeroU64 {
    let plt_address = NonZeroU64::new(memory_offsets.get(part_id::PLT_GOT)).unwrap();
    memory_offsets.increment(part_id::PLT_GOT, entry_size);
    plt_address
}

impl<C: ElfClass> Resolution<Elf<C>> {
    pub(crate) fn got_address(&self) -> Result<u64> {
        Ok(self
            .format_specific
            .got_address
            .context("Missing GOT address")?
            .get())
    }

    pub(crate) fn got_address_for_relocation(&self) -> Result<u64> {
        let mut got_address = self.got_address()?;
        if self.flags.needs_ifunc_got_for_address()
            || self.flags.needs_canonical_plt_got_for_address()
        {
            got_address += C::GOT_ENTRY_SIZE;
        }
        Ok(got_address)
    }

    pub(crate) fn tlsgd_got_address(&self) -> Result<u64> {
        debug_assert_bail!(
            self.flags.needs_got_tls_module(),
            "Called tlsgd_got_address without GOT_TLS_MODULE being set"
        );
        // If we've got both a GOT_TLS_OFFSET and a GOT_TLS_MODULE, then the latter comes second.
        let mut got_address = self.got_address()?;
        if self.flags.needs_got_tls_offset() {
            got_address += C::GOT_ENTRY_SIZE;
        }
        Ok(got_address)
    }

    pub(crate) fn tls_descriptor_got_address(&self) -> Result<u64> {
        debug_assert_bail!(
            self.flags.needs_got_tls_descriptor(),
            "Called tls_descriptor_got_address without GOT_TLS_DESCRIPTOR being set"
        );
        // We might have both GOT_TLS_OFFSET, GOT_TLS_MODULE and GOT_TLS_DESCRIPTOR at the same time
        // for a single symbol. Then the TLS descriptor comes as the last one.
        let mut got_address = self.got_address()?;
        if self.flags.needs_got_tls_offset() {
            got_address += C::GOT_ENTRY_SIZE;
        }
        if self.flags.needs_got_tls_module() {
            got_address += 2 * C::GOT_ENTRY_SIZE;
        }

        Ok(got_address)
    }

    pub(crate) fn plt_address(&self) -> Result<u64> {
        Ok(self
            .format_specific
            .plt_address
            .context("Missing PLT address")?
            .get())
    }

    #[inline(always)]
    pub(crate) fn value_with_addend<'data>(
        &self,
        addend: i64,
        symbol_index: object::SymbolIndex,
        object_layout: &ObjectLayout<'data, Elf<C>>,
        section_part_ids: &[PartId],
        merged_strings: &OutputSectionMap<MergedStringsSection>,
        merged_string_start_addresses: &MergedStringStartAddresses,
    ) -> Result<u64> {
        if self.flags.is_ifunc() {
            return Ok(self.plt_address()?.wrapping_add(addend as u64));
        }

        // For most symbols, `raw_value` won't be zero, so we can save ourselves from looking up the
        // section to see if it's a string-merge section. For string-merge symbols with names,
        // `raw_value` will have already been computed, so we can avoid computing it again.
        if self.raw_value == 0
            && let Some(r) = crate::string_merging::get_merged_string_output_address::<Elf<C>>(
                symbol_index,
                addend,
                object_layout.object,
                &object_layout.sections,
                section_part_ids,
                object_layout.section_id_range,
                merged_strings,
                merged_string_start_addresses,
                false,
            )?
        {
            if self.raw_value != 0 {
                bail!("Merged string resolution has value 0x{}", self.raw_value);
            }
            return Ok(r);
        }
        Ok(self.raw_value.wrapping_add(addend as u64))
    }
}

#[derive(Debug, Default)]
pub(crate) struct ResolvedObjectExt<'data> {
    debug_index_sections: Vec<InputDebugIndexSection<'data>>,
    erratum_sections: HashMap<InputSectionIndex, ErratumSectionInfo>,
}

/// Rules that map input sections to built-in output sections when no linker script is in use.
const DEFAULT_SECTION_PLACEMENT_RULES: &[SectionRule<'static>] = &[
    SectionRule::exact_section_keep(secnames::INIT_SECTION_NAME, output_section_id::INIT),
    SectionRule::exact_section_keep(secnames::FINI_SECTION_NAME, output_section_id::FINI),
    SectionRule::exact_section_keep(
        secnames::PREINIT_ARRAY_SECTION_NAME,
        output_section_id::PREINIT_ARRAY,
    ),
    SectionRule::exact_section_keep(secnames::COMMENT_SECTION_NAME, output_section_id::COMMENT),
    SectionRule::exact_section_keep(
        secnames::NOTE_ABI_TAG_SECTION_NAME,
        output_section_id::NOTE_ABI_TAG,
    ),
    SectionRule::prefix_section(secnames::RODATA_SECTION_NAME, output_section_id::RODATA),
    SectionRule::prefix_section(secnames::TEXT_SECTION_NAME, output_section_id::TEXT),
    SectionRule::prefix_section(
        secnames::DATA_REL_RO_SECTION_NAME,
        output_section_id::DATA_REL_RO,
    ),
    SectionRule::prefix_section(secnames::SDATA_SECTION_NAME, output_section_id::SDATA),
    SectionRule::prefix_section(secnames::SBSS_SECTION_NAME, output_section_id::SBSS),
    SectionRule::exact(
        secnames::TOC_SECTION_NAME,
        SectionRuleOutcome::Section(crate::layout_rules::SectionOutputInfo::regular(
            output_section_id::TOC,
        )),
    ),
    SectionRule::prefix(
        b".toc.",
        SectionRuleOutcome::Section(crate::layout_rules::SectionOutputInfo::regular(
            output_section_id::TOC,
        )),
    ),
    SectionRule::prefix_section(secnames::DATA_SECTION_NAME, output_section_id::DATA),
    SectionRule::prefix_section(secnames::BSS_SECTION_NAME, output_section_id::BSS),
    SectionRule::prefix_section_sort(
        secnames::INIT_ARRAY_SECTION_NAME,
        output_section_id::INIT_ARRAY,
    ),
    SectionRule::prefix_section_sort(secnames::CTORS_SECTION_NAME, output_section_id::INIT_ARRAY),
    SectionRule::prefix_section_sort(
        secnames::FINI_ARRAY_SECTION_NAME,
        output_section_id::FINI_ARRAY,
    ),
    SectionRule::prefix_section_sort(secnames::DTORS_SECTION_NAME, output_section_id::FINI_ARRAY),
    SectionRule::prefix_section(secnames::TDATA_SECTION_NAME, output_section_id::TDATA),
    SectionRule::prefix_section(secnames::TBSS_SECTION_NAME, output_section_id::TBSS),
    SectionRule::prefix_section(
        secnames::GCC_EXCEPT_TABLE_SECTION_NAME,
        output_section_id::GCC_EXCEPT_TABLE,
    ),
];

/// Rules for input sections that the linker writes its own version of, which take precedence over
/// linker script rules.
const LINKER_REPLACED_SECTION_RULES: &[SectionRule<'static>] = &[
    SectionRule::exact(
        secnames::NOTE_GNU_BUILD_ID_SECTION_NAME,
        SectionRuleOutcome::Discard,
    ),
    SectionRule::exact(
        secnames::GDB_INDEX_SECTION_NAME,
        SectionRuleOutcome::Discard,
    ),
];

/// Rules for input sections that the linker processes itself instead of copying them into an output
/// section.
const LINKER_MANAGED_SECTION_RULES: &[SectionRule<'static>] = &[
    SectionRule::prefix(secnames::RELA_SECTION_NAME, SectionRuleOutcome::Discard),
    SectionRule::prefix(secnames::REL_SECTION_NAME, SectionRuleOutcome::Discard),
    SectionRule::prefix(secnames::CREL_SECTION_NAME, SectionRuleOutcome::Discard),
    SectionRule::exact(
        secnames::NOTE_GNU_STACK_SECTION_NAME,
        SectionRuleOutcome::NoteGnuStack,
    ),
    SectionRule::exact(secnames::STRTAB_SECTION_NAME, SectionRuleOutcome::Discard),
    SectionRule::exact(secnames::SYMTAB_SECTION_NAME, SectionRuleOutcome::Discard),
    SectionRule::exact(secnames::SHSTRTAB_SECTION_NAME, SectionRuleOutcome::Discard),
    SectionRule::exact(secnames::GROUP_SECTION_NAME, SectionRuleOutcome::Discard),
    SectionRule::exact(secnames::EH_FRAME_SECTION_NAME, SectionRuleOutcome::EhFrame),
    SectionRule::exact(
        secnames::NOTE_GNU_PROPERTY_SECTION_NAME,
        SectionRuleOutcome::NoteGnuProperty,
    ),
    SectionRule::exact(
        secnames::RISCV_ATTRIBUTES_SECTION_NAME,
        SectionRuleOutcome::RiscVAttribute,
    ),
    SectionRule::exact(
        secnames::ARM_ATTRIBUTES_SECTION_NAME_STR.as_bytes(),
        SectionRuleOutcome::AArch64Attribute,
    ),
    SectionRule::exact(
        secnames::SYMTAB_SHNDX_SECTION_NAME,
        SectionRuleOutcome::Discard,
    ),
    SectionRule::prefix(b".debug_", SectionRuleOutcome::Debug),
    // GNU ld consumes these rather than copying them to the output.
    SectionRule::prefix(b".gnu.warning.", SectionRuleOutcome::Discard),
];

fn init_fini_priority(name: &[u8]) -> Option<u16> {
    if name == secnames::INIT_ARRAY_SECTION_NAME || name == secnames::FINI_ARRAY_SECTION_NAME {
        return Some(u16::MAX);
    }

    if let Some(rest) = name.strip_prefix(b".init_array.") {
        return parse_priority_suffix(rest);
    }

    if let Some(rest) = name.strip_prefix(b".fini_array.") {
        return parse_priority_suffix(rest);
    }

    // .ctors and .dtors without suffix have the same priority as .init_array/.fini_array
    if name == secnames::CTORS_SECTION_NAME || name == secnames::DTORS_SECTION_NAME {
        return Some(u16::MAX);
    }

    // .ctors uses descending order (65535 = lowest priority, 0 = highest)
    // while .init_array uses ascending order (0 = highest priority, 65535 = lowest)
    if let Some(rest) = name.strip_prefix(b".ctors.") {
        return parse_priority_suffix(rest).map(|p| u16::MAX.saturating_sub(p));
    }

    if let Some(rest) = name.strip_prefix(b".dtors.") {
        return parse_priority_suffix(rest).map(|p| u16::MAX.saturating_sub(p));
    }

    None
}

fn parse_priority_suffix(suffix: &[u8]) -> Option<u16> {
    if suffix.is_empty() || !suffix.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }

    let value = core::str::from_utf8(suffix).ok()?.parse::<u32>().ok()?;
    Some(u16::try_from(value).unwrap_or(u16::MAX))
}

pub(crate) fn program_headers_size<C: ElfClass>(header_info: &layout::HeaderInfo) -> u64 {
    u64::from(C::PROGRAM_HEADER_SIZE) * header_info.active_segment_ids.len() as u64
}

fn section_headers_size<C: ElfClass>(header_info: &layout::HeaderInfo) -> u64 {
    u64::from(C::SECTION_HEADER_SIZE) * u64::from(header_info.num_output_sections_with_content)
}

/// Where we've decided that we need copy relocations, look for symbols with the same address as the
/// symbols with copy relocations. We may do the copy relocation for one of those symbols instead.
/// We also request dynamic symbol definitions for each copy relocation.
/// For that reason, this needs to be done before we merge dynamic symbol definitions.
fn finalise_copy_relocations<'data, C: ElfClass>(
    group_states: &mut [layout::GroupState<'data, Elf<C>>],
    symbol_db: &SymbolDb<'data, Elf<C>>,
    symbol_flags: &AtomicPerSymbolFlags,
) -> Result {
    timing_phase!("Finalise copy relocations");

    group_states.par_iter_mut().try_for_each(|group| {
        verbose_timing_phase!("Finalise copy relocations for group");
        for file in &mut group.files {
            if let layout::FileLayoutState::Dynamic(dynamic) = file {
                // Skip iterating over our symbol table if we don't have any copy relocations.
                if dynamic.format_specific.copy_relocations.is_empty() {
                    continue;
                }

                select_copy_relocation_alternatives(
                    dynamic,
                    symbol_flags,
                    &mut group.common,
                    symbol_db,
                )?;
            }
        }

        Ok(())
    })
}

/// Looks at the other symbols at the same addresses as any of our copy relocations. If only weak
/// symbols were requested at an address, then we'll generate the copy relocation for a non-weak
/// symbol at that address instead, provided it isn't smaller.
fn select_copy_relocation_alternatives<'data, C: ElfClass>(
    state: &mut layout::DynamicLayoutState<'data, Elf<C>>,
    per_symbol_flags: &AtomicPerSymbolFlags,
    common: &mut CommonGroupState<'data, Elf<C>>,
    symbol_db: &SymbolDb<'data, Elf<C>>,
) -> Result {
    for (i, symbol) in state.object.enumerate_symbols() {
        let address = symbol.value();
        let Some(info) = state.format_specific.copy_relocations.get_mut(&address) else {
            continue;
        };

        let symbol_id = state.symbol_id_range.input_to_id(i);

        if !symbol_db.is_canonical(symbol_id) || !can_alias_copy_relocation::<C>(symbol) {
            continue;
        }

        layout::export_dynamic(common, symbol_id, symbol_db)?;

        per_symbol_flags
            .get_atomic(symbol_id)
            .fetch_or(ValueFlags::COPY_RELOCATION);

        // Naming a symbol in a copy relocation makes the program fail to start if the library
        // doesn't have that symbol, so we only name a symbol that nothing referenced when it's the
        // non-weak counterpart of a weak symbol.
        if !symbol.is_weak() && info.non_weak_request.is_none() {
            info.consider_symbol(symbol_id, false, symbol.size());
        }
    }

    // We may have selected symbols that nothing referenced, so make sure we keep their versions.
    let selected = state
        .format_specific
        .copy_relocations
        .values()
        .map(|info| info.symbol_id)
        .collect_vec();

    for symbol_id in selected {
        let symbol_index = state.symbol_id_range.id_to_input(symbol_id);
        state.object.dynamic_symbol_used(symbol_index, state)?;
    }

    Ok(())
}

fn allocate_for_copy_relocations<'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    state: &layout::DynamicLayoutState<'data, Elf<C>>,
    common: &mut CommonGroupState<'data, Elf<C>>,
) -> Result {
    for value in state.format_specific.copy_relocations.values() {
        let symbol_id = value.symbol_id;

        let storage = copy_relocation_storage(state, symbol_id)?;
        common.allocate(storage.part_id, storage.allocation_size);

        // Allocate space required for the copy relocation itself.
        common.allocate(
            A::dyn_rel_general_part_id(),
            relocation_entry_size::<C, A>(),
        );
    }

    Ok(())
}

fn assign_copy_relocation_addresses<'data, C: ElfClass>(
    state: &layout::DynamicLayoutState<'data, Elf<C>>,
    copy_relocation_symbols: &[SymbolId],
    memory_offsets: &mut OutputSectionPartMap<u64>,
) -> Result<HashMap<u64, u64>> {
    copy_relocation_symbols
        .iter()
        .map(|symbol_id| {
            let storage = copy_relocation_storage(state, *symbol_id)?;
            let output_address = memory_offsets.get(storage.part_id);
            memory_offsets.increment(storage.part_id, storage.allocation_size);

            Ok((storage.input_address, output_address))
        })
        .try_collect()
}

struct CopyRelocationStorage {
    input_address: u64,
    part_id: PartId,
    allocation_size: u64,
}

fn copy_relocation_storage<C: ElfClass>(
    state: &layout::DynamicLayoutState<'_, Elf<C>>,
    symbol_id: SymbolId,
) -> Result<CopyRelocationStorage> {
    let symbol_index = state.symbol_id_range.id_to_input(symbol_id);
    let symbol = state.object.symbol(symbol_index)?;
    let section_index = state
        .object
        .symbol_section(symbol, symbol_index)?
        .context("Copy relocation for undefined symbol")?;
    let section = state.object.section(section_index)?;
    let alignment = Alignment::new(state.object.section_alignment(section)?)?;

    Ok(CopyRelocationStorage {
        input_address: symbol.value(),
        part_id: output_section_id::BSS.regular_part_id::<Elf<C>>(alignment),
        allocation_size: alignment.align_up(symbol.size()),
    })
}

/// Returns whether a symbol with the same value as a copy-relocated symbol refers to the same data
/// and can be moved along with it. The values of TLS and absolute symbols aren't addresses in the
/// shared object and the shared object always uses its own definition of a protected symbol.
fn can_alias_copy_relocation<C: ElfClass>(symbol: &SymtabEntry<C>) -> bool {
    !platform::Symbol::is_undefined(symbol)
        && !platform::Symbol::is_absolute(symbol)
        && !symbol.is_tls()
        && symbol.visibility() != Visibility::Protected
}

impl CopyRelocationInfo {
    fn new(symbol_id: SymbolId, is_weak: bool, size: u64) -> Self {
        Self {
            symbol_id,
            is_weak,
            size,
            non_weak_request: None,
        }
    }

    fn add_symbol<'data, P: Platform>(
        &mut self,
        symbol_id: SymbolId,
        is_weak: bool,
        size: u64,
        resources: &layout::GraphResources<'data, '_, P>,
    ) {
        if !is_weak {
            match self.non_weak_request {
                Some(other) if other != symbol_id => {
                    resources.symbol_db.warning(format!(
                        "Multiple non-weak symbols at the same address have copy relocations: {}, {}",
                        resources.symbol_debug(other),
                        resources.symbol_debug(symbol_id)
                    ));
                }
                _ => self.non_weak_request = Some(symbol_id),
            }
        }

        self.consider_symbol(symbol_id, is_weak, size);
    }

    /// Requests arrive in an order that depends on thread scheduling, so the choice mustn't depend
    /// on it. The dynamic loader copies only the size of the symbol named in the copy relocation,
    /// so we pick the largest symbol, then non-weak, then the lowest symbol ID.
    fn consider_symbol(&mut self, symbol_id: SymbolId, is_weak: bool, size: u64) {
        let key =
            |size: u64, is_weak: bool, symbol_id: SymbolId| (size, !is_weak, Reverse(symbol_id));

        if key(size, is_weak, symbol_id) > key(self.size, self.is_weak, self.symbol_id) {
            self.symbol_id = symbol_id;
            self.is_weak = is_weak;
            self.size = size;
        }
    }
}

/// Returns the thunk config for the architecture of the given object. This is only needed in
/// contexts that aren't currently generic over Arch.
fn thunk_config_for_object<C: ElfClass>(file: &File<'_, C>) -> Option<ThunkConfig> {
    match file.arch {
        crate::arch::Architecture::AArch64 => crate::elf_aarch64::ElfAArch64::thunk_config(),
        _ => None,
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

impl RegularSectionId {
    const fn output_section_id(self) -> OutputSectionId {
        OutputSectionId::from_u32(ELF_NUM_SINGLE_PART_SECTIONS).offset(self as usize)
    }
}
