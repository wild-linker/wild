use crate::FileSystem;
use crate::alignment::Alignment;
use crate::args::wasm::WasmArgs;
use crate::bail;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Result;
use crate::input_data::PRELUDE_FILE_ID;
use crate::layout;
use crate::layout_rules::SectionKind;
use crate::layout_rules::SectionRule;
use crate::layout_rules::SectionRuleOutcome;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::SectionIdentity;
use crate::output_section_id::SectionName;
use crate::part_id::PartId;
use crate::platform;
use crate::platform::Args as _;
use crate::symbol::UnversionedSymbolName;
use crate::symbol_db::SymbolDb;
use crate::symbol_db::SymbolId;
use crate::timing_phase;
use crate::value_flags::ValueFlags;
use crate::verbose_timing_phase;
use crate::wasm_writer::EncodedMetadata;
use crate::wasm_writer::OutputExport;
use crate::wasm_writer::OutputGlobal;
use crate::wasm_writer::OutputImport;
use crate::wasm_writer::OutputImportEntity;
use hashbrown::HashMap;
use hashbrown::HashSet;
use itertools::Itertools;
use leb128::write::signed_len as sleb128_size;
use leb128::write::unsigned_len as uleb128_size;
use linker_utils::utils::u32_from_slice;
use object::Object as _;
use object::ObjectSection as _;
use object::ObjectSymbol as _;
use rayon::prelude::*;
use std::borrow::Cow;
use std::ops::Range;
use wasmparser::BinaryReader;
use wasmparser::CodeSectionReader;
use wasmparser::ConstExpr;
use wasmparser::DataKind;
use wasmparser::DataSectionReader;
use wasmparser::ExportSectionReader;
use wasmparser::FuncType;
use wasmparser::FunctionSectionReader;
use wasmparser::GlobalSectionReader;
use wasmparser::GlobalType;
use wasmparser::ImportSectionReader;
use wasmparser::MemorySectionReader;
use wasmparser::MemoryType;
use wasmparser::TagSectionReader;
use wasmparser::TypeRef;
use wasmparser::TypeSectionReader;

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct Wasm;

pub(crate) fn link_for_arch<'data, F: FileSystem>(
    linker: &'data crate::Linker<F>,
    args: &'data WasmArgs,
) -> crate::error::Result<crate::LinkerOutput<'data>> {
    if !(cfg!(feature = "wasm")) {
        bail!(
            "Wasm support isn't included in this build. Rebuild with `--features wasm` to enable it."
        );
    }

    linker.link_for_arch::<Wasm, crate::wasm_wasm32::WasmWasm32>(args)
}

#[repr(u32)]
#[derive(Clone, Copy)]
enum SinglePartSectionId {
    WasmType = crate::output_section_id::NUM_COMMON_SINGLE_PART_SECTIONS,
    WasmImport,
    WasmFunction,
    WasmTable,
    WasmMemory,
    WasmGlobal,
    WasmTag,
    WasmExport,
    WasmStart,
    WasmElement,
    WasmDataCount,
    WasmCode,
    WasmData,
    WasmName,
    WasmTargetFeatures,
    WasmDebug,

    // Must be last.
    Count,
}

pub(crate) mod part_id {
    use super::SinglePartSectionId;
    use crate::part_id::PartId;

    pub(crate) const WASM_TYPE: PartId = SinglePartSectionId::WasmType.part_id();
    pub(crate) const WASM_IMPORT: PartId = SinglePartSectionId::WasmImport.part_id();
    pub(crate) const WASM_FUNCTION: PartId = SinglePartSectionId::WasmFunction.part_id();
    pub(crate) const WASM_TABLE: PartId = SinglePartSectionId::WasmTable.part_id();
    pub(crate) const WASM_MEMORY: PartId = SinglePartSectionId::WasmMemory.part_id();
    pub(crate) const WASM_GLOBAL: PartId = SinglePartSectionId::WasmGlobal.part_id();
    pub(crate) const WASM_TAG: PartId = SinglePartSectionId::WasmTag.part_id();
    pub(crate) const WASM_EXPORT: PartId = SinglePartSectionId::WasmExport.part_id();
    pub(crate) const WASM_START: PartId = SinglePartSectionId::WasmStart.part_id();
    pub(crate) const WASM_ELEMENT: PartId = SinglePartSectionId::WasmElement.part_id();
    pub(crate) const WASM_DATA_COUNT: PartId = SinglePartSectionId::WasmDataCount.part_id();
    pub(crate) const WASM_CODE: PartId = SinglePartSectionId::WasmCode.part_id();
    pub(crate) const WASM_DATA: PartId = SinglePartSectionId::WasmData.part_id();
    pub(crate) const WASM_NAME: PartId = SinglePartSectionId::WasmName.part_id();
    pub(crate) const WASM_TARGET_FEATURES: PartId =
        SinglePartSectionId::WasmTargetFeatures.part_id();
    pub(crate) const WASM_DEBUG: PartId = SinglePartSectionId::WasmDebug.part_id();
}

pub(crate) mod output_section_id {
    use super::SinglePartSectionId;
    use crate::output_section_id::OutputSectionId;

    pub(crate) const WASM_TYPE: OutputSectionId = SinglePartSectionId::WasmType.output_section_id();
    pub(crate) const WASM_IMPORT: OutputSectionId =
        SinglePartSectionId::WasmImport.output_section_id();
    pub(crate) const WASM_FUNCTION: OutputSectionId =
        SinglePartSectionId::WasmFunction.output_section_id();
    pub(crate) const WASM_TABLE: OutputSectionId =
        SinglePartSectionId::WasmTable.output_section_id();
    pub(crate) const WASM_MEMORY: OutputSectionId =
        SinglePartSectionId::WasmMemory.output_section_id();
    pub(crate) const WASM_GLOBAL: OutputSectionId =
        SinglePartSectionId::WasmGlobal.output_section_id();
    pub(crate) const WASM_TAG: OutputSectionId = SinglePartSectionId::WasmTag.output_section_id();
    pub(crate) const WASM_EXPORT: OutputSectionId =
        SinglePartSectionId::WasmExport.output_section_id();
    pub(crate) const WASM_START: OutputSectionId =
        SinglePartSectionId::WasmStart.output_section_id();
    pub(crate) const WASM_ELEMENT: OutputSectionId =
        SinglePartSectionId::WasmElement.output_section_id();
    pub(crate) const WASM_DATA_COUNT: OutputSectionId =
        SinglePartSectionId::WasmDataCount.output_section_id();
    pub(crate) const WASM_CODE: OutputSectionId = SinglePartSectionId::WasmCode.output_section_id();
    pub(crate) const WASM_DATA: OutputSectionId = SinglePartSectionId::WasmData.output_section_id();
    pub(crate) const WASM_NAME: OutputSectionId = SinglePartSectionId::WasmName.output_section_id();
    pub(crate) const WASM_TARGET_FEATURES: OutputSectionId =
        SinglePartSectionId::WasmTargetFeatures.output_section_id();
    pub(crate) const WASM_DEBUG: OutputSectionId =
        SinglePartSectionId::WasmDebug.output_section_id();
}

/// Size of a lookup indexed by a standard section id through `tag`.
pub(crate) const STANDARD_SECTION_LOOKUP_LEN: usize = object::wasm::SEC_TAG.0 as usize + 1;

/// Name of the indirect function table (`--export-table` / `--import-table`).
const INDIRECT_FUNCTION_TABLE_NAME: &str = "__indirect_function_table";

/// Module the indirect function table is imported from (`--import-table`).
const TABLE_IMPORT_MODULE: &str = "env";

/// Default static data base for linker-produced executables.
const LINKER_MEMORY_BASE: u32 = 1024;

/// Empty function body: zero locals + `end`.
const EMPTY_FUNCTION_BODY: &[u8] = &[0x00, 0x0b];

/// Undefined weak function stubs.
const UNREACHABLE_FUNCTION_BODY: &[u8] = &[0x00, 0x00, 0x0b];

/// `i32.const` body for `LINKER_MEMORY_BASE`.
const LINKER_MEMORY_BASE_INIT_EXPR: &[u8] = &[0x41, 0x80, 0x08];

/// `i32.const 0` for `__tls_base` and GOT slots.
const ZERO_I32_INIT_EXPR: &[u8] = &[0x41, 0x00];

/// Sentinel for a GC'd Wasm index slot.
pub(crate) const WASM_DEAD_INDEX: u32 = u32::MAX;

#[derive(derive_more::Debug)]
pub(crate) struct File<'data> {
    #[debug(skip)]
    pub(crate) data: &'data [u8],

    #[debug(skip)]
    pub(crate) sections: Vec<SectionHeader>,

    /// For each standard Wasm section id, the index into `sections`, if present.
    #[debug(skip)]
    pub(crate) standard_section_index: [Option<u32>; STANDARD_SECTION_LOOKUP_LEN],

    #[debug(skip)]
    pub(crate) symbols: Vec<WasmSymbol>,

    /// Per-data-segment metadata from the linking `SegmentInfo` subsection.
    #[debug(skip)]
    pub(crate) segment_infos: Vec<WasmSegmentInfo<'data>>,

    /// Init functions from the linking section (`InitFuncs`), in input order.
    #[debug(skip)]
    pub(crate) init_funcs: Vec<object::wasm::InitFunc>,

    /// Entries from the `target_features` custom section, if present.
    #[debug(skip)]
    pub(crate) target_features: Vec<WasmTargetFeature<'data>>,

    pub(crate) num_function_imports: u32,
    pub(crate) num_global_imports: u32,
    pub(crate) num_defined_functions: u32,
    pub(crate) num_defined_globals: u32,
    pub(crate) num_data_segments: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WasmSegmentInfo<'data> {
    pub(crate) name: &'data str,
    pub(crate) alignment: Alignment,
    pub(crate) flags: object::wasm::SegmentFlags,
}

impl WasmSegmentInfo<'_> {
    fn is_tls(self) -> bool {
        self.flags.contains(object::wasm::SEG_FLAG_TLS)
            || self.name.starts_with(".tdata")
            || self.name.starts_with(".tbss")
    }
}

/// One entry of the Wasm tool-conventions `target_features` custom section.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WasmTargetFeature<'data> {
    pub(crate) prefix: u8,
    pub(crate) name: &'data str,
}

/// A single section of a Wasm module.
#[derive(Debug, Default, Clone)]
pub(crate) struct SectionHeader {
    /// The wasm section id.
    pub(crate) id: u8,

    /// Byte range of the section (id + size + payload) within the original Wasm binary.
    pub(crate) payload_range: Range<u32>,

    /// For custom sections, the byte range within the input data of the section's name string.
    /// `None` for standard sections, whose canonical name is derived from `id`.
    pub(crate) name_range: Option<Range<u32>>,

    pub(crate) relocations: Vec<object::wasm::Relocation>,
}

impl SectionHeader {
    pub(crate) fn payload_range_usize(&self) -> Range<usize> {
        self.payload_range.start as usize..self.payload_range.end as usize
    }
}

fn standard_section_name(id: u8) -> Option<&'static [u8]> {
    Some(match object::wasm::SectionId(id) {
        object::wasm::SEC_TYPE => b"type",
        object::wasm::SEC_IMPORT => b"import",
        object::wasm::SEC_FUNCTION => b"function",
        object::wasm::SEC_TABLE => b"table",
        object::wasm::SEC_MEMORY => b"memory",
        object::wasm::SEC_GLOBAL => b"global",
        object::wasm::SEC_TAG => b"tag",
        object::wasm::SEC_EXPORT => b"export",
        object::wasm::SEC_START => b"start",
        object::wasm::SEC_ELEMENT => b"element",
        object::wasm::SEC_CODE => b"code",
        object::wasm::SEC_DATA => b"data",
        object::wasm::SEC_DATA_COUNT => b"data_count",
        _ => return None,
    })
}

// NOTE: We deliberately don't reuse `wasmparser::SymbolInfo<'data>` here. It carries `&'data str`
// names, but `Platform::SymtabEntry` requires `Symbol: 'static + Copy`, so a wrapper around
// `SymbolInfo` would have to drop the borrowed strings anyway.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WasmSymbol {
    pub(crate) kind: object::wasm::SymbolKind,
    pub(crate) flags: object::wasm::SymbolFlags,
    pub(crate) index: u32,
    pub(crate) offset: u32,
    pub(crate) size: u32,
    pub(crate) name_start: u32,
    pub(crate) name_len: u32,
}

impl WasmSymbol {
    pub(crate) fn is_undefined(&self) -> bool {
        self.flags.contains(object::wasm::SYM_UNDEFINED)
    }

    pub(crate) fn is_weak(&self) -> bool {
        self.flags.binding() == object::wasm::SYM_BINDING_WEAK
    }

    pub(crate) fn is_local(&self) -> bool {
        self.flags.binding() == object::wasm::SYM_BINDING_LOCAL
    }

    pub(crate) fn is_hidden(&self) -> bool {
        self.flags.visibility() == object::wasm::SYM_VISIBILITY_HIDDEN
    }

    pub(crate) fn is_explicit_name(&self) -> bool {
        self.flags.contains(object::wasm::SYM_EXPLICIT_NAME)
    }

    fn has_name(&self) -> bool {
        self.name_len != 0
    }

    fn name_range(&self) -> Range<usize> {
        let s = self.name_start as usize;
        s..s + self.name_len as usize
    }
}

/// A single imported function. `module` / `name` borrow into the source bytes.
#[derive(Debug, Copy, Clone)]
pub(crate) struct WasmFunctionImport<'data> {
    pub(crate) module: &'data str,
    pub(crate) name: &'data str,
    /// Index into the `type` section.
    pub(crate) type_index: u32,
}

/// A single imported global.
#[derive(Debug, Copy, Clone)]
pub(crate) struct WasmGlobalImport<'data> {
    pub(crate) module: &'data str,
    pub(crate) name: &'data str,
    pub(crate) ty: GlobalType,
}

/// A single imported tag.
#[derive(Debug, Copy, Clone)]
pub(crate) struct WasmTagImport<'data> {
    pub(crate) module: &'data str,
    pub(crate) name: &'data str,
    pub(crate) ty: wasmparser::TagType,
}

/// A global defined inside the module (not imported).
#[derive(Debug, Clone)]
pub(crate) struct WasmModuleGlobal<'data> {
    pub(crate) ty: GlobalType,
    pub(crate) init_expr: ConstExpr<'data>,
}

/// A single data segment from the `data` section.
#[derive(Debug, Clone)]
pub(crate) struct WasmDataSegment<'data> {
    pub(crate) kind: DataKind<'data>,
    pub(crate) data: &'data [u8],
    /// Byte offset of this segment's encoding within the input data section payload.
    pub(crate) section_offset: u32,
    /// Encoded size of this segment within the input data section payload.
    pub(crate) encoded_size: u32,
}

/// Layout for one data segment within an input object.
#[derive(Debug)]
pub(crate) struct WasmDataSegmentLayout<'data> {
    /// Index of this segment within the object's data section.
    pub(crate) segment_index: u32,
    pub(crate) data: &'data [u8],
    /// Range into the owning object's data-relocation list.
    pub(crate) reloc_range: Range<u32>,
    /// Section-payload offset of the first data byte.
    pub(crate) payload_start: u32,
    /// Output memory index after index remapping. Unused for passive segments.
    pub(crate) output_memory_index: u32,
    /// Byte offset within linear memory, or within the TLS block for a shared-memory template.
    pub(crate) output_memory_offset: u32,
    /// Encoded size of this segment within the output data section payload.
    pub(crate) encoded_output_size: u32,
    /// Passive segments are not placed in linear memory.
    pub(crate) passive: bool,
    /// Shared-memory TLS initialization image.
    pub(crate) tls_template: bool,
    /// Ordinary data kept passive so another shared-memory instance does not reapply it.
    pub(crate) shared_init: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct WasmFunctionBody<'data> {
    /// Raw body bytes (locals + operators) without the LEB128 size prefix.
    pub(crate) bytes: Cow<'data, [u8]>,
    /// Byte offset of this body (starting at its size prefix) within the code section payload.
    pub(crate) code_offset: u32,
    /// Range into the owning object's code-relocation list.
    pub(crate) reloc_range: Range<u32>,
    /// Index of the object this body belongs to.
    pub(crate) object_index: usize,
}

fn is_debug_section_name(name: &[u8]) -> bool {
    name.starts_with(b".debug")
}

/// A `.debug*` custom section read from an input object.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DebugSectionInput<'data> {
    /// The section name, e.g. `.debug_info`.
    pub(crate) name: &'data [u8],
    /// Index of this section within the input object's section list.
    #[expect(dead_code)]
    pub(crate) section_index: u32,
    /// Index of the owning object within the object layout inputs.
    pub(crate) object_index: usize,
    /// The raw DWARF payload, excluding the custom section's name.
    pub(crate) data: &'data [u8],
}

macro_rules! wasm_section_reader {
    ($($fn_name:ident, $id:expr, $reader:ident;)*) => {
        $(
            pub(crate) fn $fn_name(&self) -> Result<Option<$reader<'data>>> {
                self.standard_section_reader($id)
                    .map(|reader| $reader::new(reader).map_err(Into::into))
                    .transpose()
            }
        )*
    };
}

impl<'data> File<'data> {
    fn debug_sections(&self) -> impl Iterator<Item = DebugSectionInput<'data>> + '_ {
        self.sections
            .iter()
            .enumerate()
            .filter_map(|(index, header)| {
                let name_range = header.name_range.as_ref()?;
                let name = self
                    .data
                    .get(name_range.start as usize..name_range.end as usize)?;
                if !is_debug_section_name(name) {
                    return None;
                }
                let data = self
                    .data
                    .get(name_range.end as usize..header.payload_range.end as usize)?;
                Some(DebugSectionInput {
                    name,
                    section_index: index as u32,
                    object_index: 0,
                    data,
                })
            })
    }

    fn section_is_debug(&self, index: u32) -> bool {
        let Some(header) = self.sections.get(index as usize) else {
            return false;
        };
        let Some(name_range) = &header.name_range else {
            return false;
        };
        let name = self
            .data
            .get(name_range.start as usize..name_range.end as usize)
            .unwrap_or_default();
        is_debug_section_name(name)
    }

    /// Construct a `BinaryReader` over the payload of the standard section with the given id,
    /// or `None` if the input has no such section.
    fn standard_section_reader(&self, id: u8) -> Option<BinaryReader<'data>> {
        let section_index = self.standard_section_index.get(id as usize)?.as_ref()?;
        let header = self.sections.get(*section_index as usize)?;
        let payload = self.data.get(header.payload_range_usize())?;
        Some(BinaryReader::new(
            payload,
            u64::from(header.payload_range.start),
        ))
    }

    wasm_section_reader! {
        import_section_reader, object::wasm::SEC_IMPORT.0, ImportSectionReader;
        function_section_reader, object::wasm::SEC_FUNCTION.0, FunctionSectionReader;
        global_section_reader, object::wasm::SEC_GLOBAL.0, GlobalSectionReader;
        tag_section_reader, object::wasm::SEC_TAG.0, TagSectionReader;
        data_section_reader, object::wasm::SEC_DATA.0, DataSectionReader;
        code_section_reader, object::wasm::SEC_CODE.0, CodeSectionReader;
        memory_section_reader, object::wasm::SEC_MEMORY.0, MemorySectionReader;
        export_section_reader, object::wasm::SEC_EXPORT.0, ExportSectionReader;
        type_section_reader, object::wasm::SEC_TYPE.0, TypeSectionReader;
    }

    /// Type indices of functions defined in this module (excluding imports), in `function`
    /// section order. The function body for each entry lives in the `code` section.
    pub(crate) fn module_functions(&self) -> Result<Vec<u32>> {
        let Some(reader) = self.function_section_reader()? else {
            return Ok(Vec::new());
        };

        reader
            .into_iter()
            .map(|res| res.map_err(Into::into))
            .collect()
    }

    /// Globals defined in this module (excluding imports), in `global` section order.
    pub(crate) fn module_globals(&self) -> Result<Vec<WasmModuleGlobal<'data>>> {
        let Some(reader) = self.global_section_reader()? else {
            return Ok(Vec::new());
        };

        reader
            .into_iter()
            .map(|res| {
                res.map(|g| WasmModuleGlobal {
                    ty: g.ty,
                    init_expr: g.init_expr,
                })
                .map_err(Into::into)
            })
            .collect()
    }

    pub(crate) fn memories(&self) -> Result<Vec<MemoryType>> {
        let Some(reader) = self.memory_section_reader()? else {
            return Ok(Vec::new());
        };
        reader
            .into_iter()
            .map(|res| res.map_err(Into::into))
            .collect()
    }

    /// Function bodies in code-section order. The returned bytes include the body size prefix.
    pub(crate) fn function_bodies(&self) -> Result<Vec<WasmFunctionBody<'data>>> {
        let Some(reader) = self.code_section_reader()? else {
            return Ok(Vec::new());
        };
        let code_payload_start = self.standard_section_index[object::wasm::SEC_CODE.0 as usize]
            .and_then(|i| self.sections.get(i as usize))
            .map_or(0, |h| h.payload_range.start);
        reader
            .into_iter()
            .map(|res| {
                res.map(|body| {
                    let range = body.range();
                    let range = range.start as usize..range.end as usize;
                    WasmFunctionBody {
                        bytes: Cow::Borrowed(&self.data[range.clone()]),
                        code_offset: range.start as u32 - code_payload_start,
                        reloc_range: 0..0,
                        object_index: 0,
                    }
                })
                .map_err(Into::into)
            })
            .collect()
    }

    /// Data segments in declaration order.
    pub(crate) fn data_segments(&self) -> Result<Vec<WasmDataSegment<'data>>> {
        let Some(reader) = self.data_section_reader()? else {
            return Ok(Vec::new());
        };

        let mut segments = Vec::new();
        let mut section_offset = u32::try_from(uleb128_size(u64::from(reader.count())))
            .context("Wasm data count LEB")?;
        for res in reader {
            let d = res?;
            let encoded_size = wasm_data_segment_encoded_size(&d.kind, d.data.len())?;
            segments.push(WasmDataSegment {
                kind: d.kind.clone(),
                data: d.data,
                section_offset,
                encoded_size,
            });
            section_offset = section_offset
                .checked_add(encoded_size)
                .context("Wasm data section offset overflow")?;
        }
        Ok(segments)
    }
}

impl<'data> platform::ObjectFile<'data> for File<'data> {
    type Platform = Wasm;

    fn parse_bytes(input: &'data [u8], _is_dynamic: bool) -> crate::error::Result<Self> {
        parse_wasm_module(input).context("failed to parse Wasm object file")
    }

    fn parse(
        input: &crate::input_data::InputBytes<'data>,
        _args: &<Self::Platform as platform::Platform>::Args,
    ) -> crate::error::Result<Self> {
        Self::parse_bytes(input.data, false)
    }

    fn is_dynamic(&self) -> bool {
        // Wasm has no notion of "dynamic objects" in the ELF sense yet.
        false
    }

    fn num_symbols(&self) -> usize {
        self.symbols.len()
    }

    fn symbols_iter(&self) -> impl Iterator<Item = &WasmSymbol> {
        self.symbols.iter()
    }

    fn symbol(
        &self,
        index: object::SymbolIndex,
    ) -> crate::error::Result<&<Self::Platform as platform::Platform>::SymtabEntry> {
        self.symbols
            .get(index.0)
            .with_context(|| format!("wasm symbol index {} out of range", index.0))
    }

    fn section_size(
        &self,
        header: &<Self::Platform as platform::Platform>::SectionHeader,
    ) -> crate::error::Result<u64> {
        Ok(header.payload_range.len() as u64)
    }

    fn symbol_name(
        &self,
        symbol: &<Self::Platform as platform::Platform>::SymtabEntry,
    ) -> crate::error::Result<&'data [u8]> {
        if !symbol.has_name() {
            return Ok(&[]);
        }
        self.data
            .get(symbol.name_range())
            .context("wasm symbol name range out of bounds")
    }

    fn symbol_offset_in_section(
        &self,
        symbol: &<Self::Platform as platform::Platform>::SymtabEntry,
        _section_index: object::SectionIndex,
    ) -> crate::error::Result<u64> {
        Ok(match symbol.kind {
            object::wasm::SYM_TYPE_DATA => u64::from(symbol.offset),
            _ => 0,
        })
    }

    fn num_sections(&self) -> usize {
        self.sections.len()
    }

    fn section_iter<'a>(&'a self) -> <Self::Platform as platform::Platform>::SectionIterator<'a> {
        self.sections.iter()
    }

    fn enumerate_sections(
        &self,
    ) -> impl Iterator<
        Item = (
            object::SectionIndex,
            &<Self::Platform as platform::Platform>::SectionHeader,
        ),
    > {
        self.sections
            .iter()
            .enumerate()
            .map(|(i, section)| (object::SectionIndex(i), section))
    }

    fn section(
        &self,
        index: object::SectionIndex,
    ) -> crate::error::Result<&<Self::Platform as platform::Platform>::SectionHeader> {
        self.sections
            .get(index.0)
            .with_context(|| format!("wasm section index {} out of range", index.0))
    }

    fn section_by_name(
        &self,
        name: &str,
    ) -> Option<(
        object::SectionIndex,
        &<Self::Platform as platform::Platform>::SectionHeader,
    )> {
        let needle = name.as_bytes();
        self.sections
            .iter()
            .enumerate()
            .find(|(_, header)| {
                if let Some(name_range) = &header.name_range {
                    self.data
                        .get(name_range.start as usize..name_range.end as usize)
                        == Some(needle)
                } else {
                    standard_section_name(header.id) == Some(needle)
                }
            })
            .map(|(i, header)| (object::SectionIndex(i), header))
    }

    fn symbol_section(
        &self,
        _symbol: &<Self::Platform as platform::Platform>::SymtabEntry,
        _index: object::SymbolIndex,
    ) -> crate::error::Result<Option<object::SectionIndex>> {
        Ok(None)
    }

    fn symbol_versions(&self) -> &[<Self::Platform as platform::Platform>::SymbolVersionIndex] {
        // Wasm doesn't have ELF-style symbol versioning.
        &[]
    }

    fn finalise_sizes_dynamic(
        &self,
        _lib_name: &[u8],
        _state: &mut <Self::Platform as platform::Platform>::DynamicLayoutStateExt<'data>,
        _mem_sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) -> crate::error::Result {
        Ok(())
    }

    fn apply_non_addressable_indexes_dynamic(
        &self,
        _indexes: &mut <Self::Platform as platform::Platform>::NonAddressableIndexes,
        _counts: &mut <Self::Platform as platform::Platform>::NonAddressableCounts,
        _state: &mut <Self::Platform as platform::Platform>::DynamicLayoutStateExt<'data>,
    ) -> crate::error::Result {
        Ok(())
    }

    fn section_name(&self, index: object::SectionIndex) -> crate::error::Result<&'data [u8]> {
        let header = self
            .sections
            .get(index.0)
            .with_context(|| format!("wasm section index {} out of range", index.0))?;
        if let Some(name_range) = &header.name_range {
            Ok(&self.data[name_range.start as usize..name_range.end as usize])
        } else {
            standard_section_name(header.id)
                .with_context(|| format!("unknown wasm section id {}", header.id))
        }
    }

    fn raw_section_data(
        &self,
        section: &<Self::Platform as platform::Platform>::SectionHeader,
    ) -> crate::error::Result<&'data [u8]> {
        Ok(&self.data[section.payload_range_usize()])
    }

    fn section_data(
        &self,
        section: &<Self::Platform as platform::Platform>::SectionHeader,
        _member: &bumpalo_herd::Member<'data>,
        _loaded_metrics: &crate::resolution::LoadedMetrics,
    ) -> crate::error::Result<&'data [u8]> {
        // Wasm sections are never compressed.
        self.raw_section_data(section)
    }

    fn copy_section_data(
        &self,
        section: &<Self::Platform as platform::Platform>::SectionHeader,
        out: &mut [u8],
    ) -> crate::error::Result {
        let bytes = self.raw_section_data(section)?;
        ensure!(
            out.len() == bytes.len(),
            "copy_section_data: output buffer size {} does not match section size {}",
            out.len(),
            bytes.len()
        );
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn section_data_cow(
        &self,
        section: &<Self::Platform as platform::Platform>::SectionHeader,
    ) -> crate::error::Result<std::borrow::Cow<'data, [u8]>> {
        Ok(std::borrow::Cow::Borrowed(self.raw_section_data(section)?))
    }

    fn section_alignment(
        &self,
        _section: &<Self::Platform as platform::Platform>::SectionHeader,
    ) -> crate::error::Result<u64> {
        // Wasm sections themselves don't carry an alignment requirement.
        Ok(1)
    }

    fn relocations(
        &self,
        index: object::SectionIndex,
        _relocations: &<Self::Platform as platform::Platform>::RelocationSections,
    ) -> crate::error::Result<<Self::Platform as platform::Platform>::RelocationList<'data>> {
        let target = u32::try_from(index.0).unwrap_or(u32::MAX);
        let entries = decode_relocs_for(self, Some(target));
        Ok(RelocationList {
            entries,
            _phantom: std::marker::PhantomData,
        })
    }

    fn parse_relocations(
        &self,
    ) -> crate::error::Result<<Self::Platform as platform::Platform>::RelocationSections> {
        Ok(())
    }

    fn symbol_version_debug(&self, _symbol_index: object::SymbolIndex) -> Option<String> {
        // Wasm doesn't have ELF-style symbol versioning.
        None
    }

    fn section_display_name(&self, index: object::SectionIndex) -> std::borrow::Cow<'data, str> {
        self.section_name(index).map_or_else(
            |_| format!("<index {}>", index.0).into(),
            String::from_utf8_lossy,
        )
    }

    fn dynamic_tag_values(
        &self,
    ) -> Option<<Self::Platform as platform::Platform>::DynamicTagValues<'data>> {
        None
    }

    fn get_version_names(
        &self,
    ) -> crate::error::Result<<Self::Platform as platform::Platform>::VersionNames<'data>> {
        Ok(())
    }

    fn get_symbol_name_and_version(
        &self,
        symbol: &<Self::Platform as platform::Platform>::SymtabEntry,
        _local_index: usize,
        _version_names: &<Self::Platform as platform::Platform>::VersionNames<'data>,
    ) -> crate::error::Result<<Self::Platform as platform::Platform>::RawSymbolName<'data>> {
        Ok(RawSymbolName {
            name: self.symbol_name(symbol)?,
        })
    }

    fn should_enforce_undefined(
        &self,
        _resources: &crate::layout::GraphResources<'data, '_, Self::Platform>,
    ) -> bool {
        // Wasm has no dynamic objects yet, so this is never reached in practice.
        false
    }

    fn verneed_table(
        &self,
    ) -> crate::error::Result<<Self::Platform as platform::Platform>::VerneedTable<'data>> {
        Ok(VerneedTable { _phantom: &[] })
    }

    fn process_gnu_note_section(
        &self,
        _state: &mut <Self::Platform as platform::Platform>::ObjectLayoutStateExt<'data>,
        _section_index: object::SectionIndex,
    ) -> crate::error::Result {
        // Wasm objects don't carry GNU property notes.
        Ok(())
    }

    fn dynamic_tags(
        &self,
    ) -> crate::error::Result<&'data [<Self::Platform as platform::Platform>::DynamicEntry]> {
        Ok(&[])
    }
}

impl platform::SectionHeader for SectionHeader {
    fn is_alloc(&self) -> bool {
        true
    }

    fn is_writable(&self) -> bool {
        // Wasm sections are not classified into RW vs RO at the section level.
        false
    }

    fn is_executable(&self) -> bool {
        // Code lives in the dedicated CODE section.
        false
    }

    fn is_tls(&self) -> bool {
        // Wasm has no TLS yet.
        false
    }

    fn is_merge_section(&self) -> bool {
        false
    }

    fn is_strings(&self) -> bool {
        false
    }

    fn should_retain(&self) -> bool {
        false
    }

    fn should_exclude(&self) -> bool {
        false
    }

    fn is_group(&self) -> bool {
        false
    }

    fn is_note(&self) -> bool {
        false
    }

    fn is_prog_bits(&self) -> bool {
        true
    }

    fn is_no_bits(&self) -> bool {
        false
    }

    fn is_null(&self) -> bool {
        false
    }
}

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct SectionType {}

impl platform::SectionType for SectionType {
    fn is_rela(&self) -> bool {
        false
    }

    fn is_rel(&self) -> bool {
        false
    }

    fn is_symtab(&self) -> bool {
        false
    }

    fn is_strtab(&self) -> bool {
        false
    }
}

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct SectionFlags {}

impl platform::SectionFlags for SectionFlags {
    fn is_alloc(self) -> bool {
        // All Wasm sections are conceptually loaded.
        true
    }
}

impl platform::Symbol for WasmSymbol {
    fn as_common(&self) -> Option<platform::CommonSymbol> {
        // Wasm has no COMMON symbols.
        None
    }

    fn is_undefined(&self) -> bool {
        WasmSymbol::is_undefined(self)
    }

    fn is_local(&self) -> bool {
        WasmSymbol::is_local(self)
    }

    fn is_absolute(&self) -> bool {
        self.flags.contains(object::wasm::SYM_ABSOLUTE)
    }

    fn is_weak(&self) -> bool {
        WasmSymbol::is_weak(self)
    }

    fn visibility(&self) -> crate::symbol_db::Visibility {
        if self.is_hidden() {
            crate::symbol_db::Visibility::Hidden
        } else {
            crate::symbol_db::Visibility::Default
        }
    }

    fn value(&self) -> u64 {
        match self.kind {
            object::wasm::SYM_TYPE_DATA => u64::from(self.offset),
            _ => u64::from(self.index),
        }
    }

    fn size(&self) -> u64 {
        u64::from(self.size)
    }

    fn has_name(&self) -> bool {
        WasmSymbol::has_name(self)
    }

    fn is_default_strippable(&self, _name: &[u8]) -> bool {
        // No equivalent of ELF's `.L` local symbol convention.
        false
    }

    fn debug_string(&self) -> String {
        format!("<Wasm symbol kind={:?} index={}>", self.kind, self.index)
    }

    fn is_tls(&self) -> bool {
        self.flags.contains(object::wasm::SYM_TLS)
    }

    fn is_interposable(&self) -> bool {
        // No dynamic linking yet; symbols can't be interposed at runtime.
        false
    }

    fn is_func(&self) -> bool {
        self.kind == object::wasm::SYM_TYPE_FUNCTION
    }

    fn is_ifunc(&self) -> bool {
        false
    }

    fn is_hidden(&self) -> bool {
        WasmSymbol::is_hidden(self)
    }

    fn is_gnu_unique(&self) -> bool {
        false
    }

    fn with_hidden(mut self, hidden: bool) -> Self {
        self.flags = self.flags.with_visibility(if hidden {
            object::wasm::SYM_VISIBILITY_HIDDEN
        } else {
            object::wasm::SYM_VISIBILITY_DEFAULT
        });
        self
    }
}

#[derive(Debug, Copy, Clone, Default)]
pub(crate) struct SectionAttributes {}

impl platform::SectionAttributes for SectionAttributes {
    const SECTION_FLAGS_PROPAGATION_MASK: SectionFlags = SectionFlags {};
    type Platform = Wasm;

    fn merge(&mut self, _rhs: Self) {
        // No per-section attributes to merge yet.
    }

    fn apply(
        &self,
        _output_sections: &mut crate::output_section_id::OutputSections<Self::Platform>,
        _section_id: crate::output_section_id::OutputSectionId,
    ) {
        // No-op: Wasm output sections inherit their attributes from `SECTION_DEFINITIONS`.
    }

    fn is_null(&self) -> bool {
        false
    }

    fn is_alloc(&self) -> bool {
        true
    }

    fn is_executable(&self) -> bool {
        false
    }

    fn is_tls(&self) -> bool {
        false
    }

    fn occupies_only_tls_address_space(&self) -> bool {
        false
    }

    fn is_writable(&self) -> bool {
        false
    }

    fn is_no_bits(&self) -> bool {
        false
    }

    fn flags(&self) -> <Self::Platform as platform::Platform>::SectionFlags {
        SectionFlags::default()
    }

    fn ty(&self) -> <Self::Platform as platform::Platform>::SectionType {
        SectionType::default()
    }

    fn set_to_default_type(&mut self) {
        // Wasm has no per-section type to reset.
    }
}

#[derive(Debug)]
pub(crate) struct NonAddressableIndexes {}

impl platform::NonAddressableIndexes for NonAddressableIndexes {
    fn new<P: platform::Platform>(_symbol_db: &crate::symbol_db::SymbolDb<P>) -> Self {
        Self {}
    }
}

/// Segment kinds used purely to drive output ordering. Wasm has no loadable program segments. These
/// variants are just a way to group the output sections in the canonical module layout.
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub(crate) enum SegmentType {
    /// Holds the 8-byte module preamble.
    Header,
    /// Holds all standard Wasm sections in canonical order.
    Module,
    /// Anything not explicitly placed.
    #[default]
    Unused,
}

impl platform::SegmentType for SegmentType {}

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub(crate) struct ProgramSegmentDef {
    pub(crate) segment_type: SegmentType,
}

impl std::fmt::Display for ProgramSegmentDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.segment_type)
    }
}

impl platform::ProgramSegmentDef for ProgramSegmentDef {
    fn is_writable(self) -> bool {
        false
    }

    fn is_executable(self) -> bool {
        false
    }

    fn always_keep(self) -> bool {
        true
    }

    fn is_loadable(self) -> bool {
        false
    }

    fn is_stack(self) -> bool {
        false
    }

    fn is_tls(self) -> bool {
        false
    }

    fn order_key(self) -> usize {
        self.segment_type as usize
    }
}

pub(crate) struct BuiltInSectionDetails {
    pub(crate) kind: SectionKind<'static, Wasm>,
}

impl platform::BuiltInSectionDetails for BuiltInSectionDetails {}

const DEFAULT_DEFS: BuiltInSectionDetails = BuiltInSectionDetails {
    kind: SectionKind::Primary(SectionIdentity::new(SectionName(&[]), ())),
};

const NUM_BUILT_IN_SECTIONS: usize = crate::output_section_id::num_built_in_sections::<Wasm>();

const SECTION_DEFINITIONS: [BuiltInSectionDetails; NUM_BUILT_IN_SECTIONS] = {
    use crate::layout_rules::SectionKind;
    use crate::output_section_id::SectionName;
    use crate::wasm::output_section_id as osid;

    let mut defs = [DEFAULT_DEFS; NUM_BUILT_IN_SECTIONS];

    // The module preamble.
    defs[crate::output_section_id::FILE_HEADER.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"WASM_HEADER"), ())),
    };

    // Standard Wasm sections.
    defs[osid::WASM_TYPE.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"type"), ())),
    };
    defs[osid::WASM_IMPORT.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"import"), ())),
    };
    defs[osid::WASM_FUNCTION.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"function"), ())),
    };
    defs[osid::WASM_TABLE.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"table"), ())),
    };
    defs[osid::WASM_MEMORY.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"memory"), ())),
    };
    defs[osid::WASM_GLOBAL.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"global"), ())),
    };
    defs[osid::WASM_TAG.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"tag"), ())),
    };
    defs[osid::WASM_EXPORT.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"export"), ())),
    };
    defs[osid::WASM_START.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"start"), ())),
    };
    defs[osid::WASM_ELEMENT.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"element"), ())),
    };
    defs[osid::WASM_DATA_COUNT.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"data_count"), ())),
    };
    defs[osid::WASM_CODE.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"code"), ())),
    };
    defs[osid::WASM_DATA.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"data"), ())),
    };
    defs[osid::WASM_NAME.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"name"), ())),
    };
    defs[osid::WASM_TARGET_FEATURES.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"target_features"), ())),
    };
    defs[osid::WASM_DEBUG.as_usize()] = BuiltInSectionDetails {
        kind: SectionKind::Primary(SectionIdentity::new(SectionName(b"WASM_DEBUG"), ())),
    };

    defs
};

const PROGRAM_SEGMENT_DEFS: &[ProgramSegmentDef] = &[
    ProgramSegmentDef {
        segment_type: SegmentType::Header,
    },
    ProgramSegmentDef {
        segment_type: SegmentType::Module,
    },
    ProgramSegmentDef {
        segment_type: SegmentType::Unused,
    },
];

const DEFAULT_SECTION_RULES: &[SectionRule<'static>] = &[
    SectionRule::exact(b"type", SectionRuleOutcome::Discard),
    SectionRule::exact(b"import", SectionRuleOutcome::Discard),
    SectionRule::exact(b"function", SectionRuleOutcome::Discard),
    SectionRule::exact(b"table", SectionRuleOutcome::Discard),
    SectionRule::exact(b"memory", SectionRuleOutcome::Discard),
    SectionRule::exact(b"global", SectionRuleOutcome::Discard),
    SectionRule::exact(b"tag", SectionRuleOutcome::Discard),
    SectionRule::exact(b"export", SectionRuleOutcome::Discard),
    SectionRule::exact(b"start", SectionRuleOutcome::Discard),
    SectionRule::exact(b"element", SectionRuleOutcome::Discard),
    SectionRule::exact(b"data_count", SectionRuleOutcome::Discard),
    SectionRule::exact(b"code", SectionRuleOutcome::Discard),
    SectionRule::exact(b"data", SectionRuleOutcome::Discard),
    SectionRule::exact(b"linking", SectionRuleOutcome::Discard),
    SectionRule::prefix(b"reloc.", SectionRuleOutcome::Discard),
    SectionRule::exact(b"name", SectionRuleOutcome::Discard),
    SectionRule::exact(b"target_features", SectionRuleOutcome::Discard),
    SectionRule::prefix(b".debug_", SectionRuleOutcome::Debug),
];

#[derive(Default, Debug, Clone, Copy)]
pub(crate) struct DynamicTagValues<'data> {
    _phantom: std::marker::PhantomData<&'data [u8]>,
}

impl<'data> platform::DynamicTagValues<'data> for DynamicTagValues<'data> {
    fn lib_name(&self, input: &crate::input_data::InputRef<'data>) -> &'data [u8] {
        input.lib_name()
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
        true
    }
}

impl std::fmt::Display for RawSymbolName<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&String::from_utf8_lossy(self.name), f)
    }
}

pub(crate) struct VerneedTable<'data> {
    _phantom: &'data [u8],
}

impl<'data> platform::VerneedTable<'data> for VerneedTable<'data> {
    fn version_name(&self, _local_symbol_index: object::SymbolIndex) -> Option<&'data [u8]> {
        None
    }
}

#[derive(Debug, Default)]
pub(crate) struct RelocationList<'data> {
    pub(crate) entries: Vec<object::wasm::Relocation>,
    _phantom: std::marker::PhantomData<&'data ()>,
}

impl<'data> platform::RelocationList<'data> for RelocationList<'data> {
    fn num_relocations(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Debug, Default)]
pub(crate) struct WasmLayout<'data> {
    pub(crate) output_types: Vec<wasmparser::FuncType>,
    pub(crate) imports: Vec<OutputImport<'data>>,
    pub(crate) function_type_indices: Vec<u32>,
    pub(crate) globals: Vec<OutputGlobal<'data>>,
    pub(crate) tags: Vec<wasm_encoder::TagType>,
    pub(crate) exports: Vec<OutputExport<'data>>,
    pub(crate) function_bodies: Vec<WasmFunctionBody<'data>>,
    pub(crate) memories: Vec<MemoryType>,
    pub(crate) tables: Vec<wasmparser::TableType>,
    pub(crate) element_functions: Vec<u32>,
    pub(crate) function_table_slots: Vec<u32>,
    pub(crate) memory_base: u32,
    pub(crate) table_base: u32,
    pub(crate) tls_base: u32,
    pub(crate) shared_memory_tls: bool,
    pub(crate) tls_size: u32,
    pub(crate) tls_align: u32,
    /// With shared-memory TLS, the main thread's TLS block in static memory, which
    /// `__wasm_init_memory` initializes. Other threads' blocks are set up by whatever starts them.
    pub(crate) main_thread_tls: Option<u32>,
    /// Start-function index. Set only for `__wasm_init_memory`.
    pub(crate) start_function: Option<u32>,
    pub(crate) data_end: u32,
    pub(crate) unsupported_output: Vec<&'static str>,
    pub(crate) object_index_maps: Vec<WasmObjectIndexMap>,
    pub(crate) object_data_layouts: Vec<Vec<WasmDataSegmentLayout<'data>>>,
    pub(crate) object_code_relocations: Vec<Vec<object::wasm::Relocation>>,
    pub(crate) object_data_relocations: Vec<Vec<object::wasm::Relocation>>,
    pub(crate) per_object_symbols: Vec<&'data [WasmSymbol]>,
    pub(crate) per_object_data: Vec<&'data [u8]>,
    pub(crate) code_section_size: u64,
    pub(crate) data_section_size: u64,
    pub(crate) encoded_metadata: EncodedMetadata,
    pub(crate) name_inputs: WasmNameInputs<'data>,
    pub(crate) target_feature_inputs: Vec<WasmInputTargetFeature<'data>>,
    pub(crate) debug_sections: Vec<DebugSectionInput<'data>>,
    pub(crate) extra_features: &'data [String],
    pub(crate) features: Option<&'data [String]>,
    pub(crate) check_features: bool,
    /// A live function contains `memory.init` or `data.drop`.
    pub(crate) code_references_data_segment: bool,
    /// Linker-synthesized `{export}.command_export` wrappers and their name-section names.
    pub(crate) command_export_wrapper_names: Vec<(u32, String)>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum WasmGotMemSource<'data> {
    Symbol(Option<&'data str>),
    LinkerDefined(WasmLinkerSymbol),
}

#[derive(Debug, Default)]
pub(crate) struct WasmNameInputs<'data> {
    // `--soname` when set, otherwise the output filename.
    pub(crate) module_name: String,
    pub(crate) demangle: bool,
    pub(crate) memory_base_global: Option<u32>,
    pub(crate) table_base_global: Option<u32>,
    pub(crate) stack_pointer_global: Option<u32>,
    pub(crate) tls_base_global: Option<u32>,
    pub(crate) tls_size_global: Option<u32>,
    pub(crate) tls_align_global: Option<u32>,
    pub(crate) call_ctors_func: Option<u32>,
    pub(crate) init_tls_func: Option<u32>,
    pub(crate) init_memory_func: Option<u32>,
    pub(crate) data_address_globals: Vec<(WasmLinkerSymbol, u32)>,
    pub(crate) got_mem_global_base: Option<u32>,
    pub(crate) got_func_global_base: Option<u32>,
    pub(crate) got_mem: Vec<WasmGotMemSource<'data>>,
    pub(crate) got_func_names: Vec<Option<&'data str>>,
}

/// One `target_features` entry together with the input file that declared it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WasmInputTargetFeature<'data> {
    pub(crate) file_id: crate::input_data::FileId,
    pub(crate) feature: WasmTargetFeature<'data>,
}

pub(crate) fn demangle_symbol_name(name: &str, demangle: bool) -> Cow<'_, str> {
    use symbolic_demangle::Demangle as _;

    if !demangle {
        return Cow::Borrowed(name);
    }
    if let Some(demangled) = itanium_demangle::demangle_owned(name) {
        return Cow::Owned(demangled);
    }
    let parsed = symbolic_common::Name::from(name);
    match parsed.try_demangle(symbolic_demangle::DemangleOptions::name_only()) {
        Cow::Owned(demangled) => Cow::Owned(demangled),
        Cow::Borrowed(_) => Cow::Borrowed(name),
    }
}

pub(crate) fn count_output_imports(layout: &WasmLayout<'_>) -> (usize, usize) {
    let mut functions = 0usize;
    let mut globals = 0usize;
    for import in &layout.imports {
        match import.entity {
            OutputImportEntity::Function { .. } => functions += 1,
            OutputImportEntity::Global(_) => globals += 1,
            OutputImportEntity::Memory(_)
            | OutputImportEntity::Table(_)
            | OutputImportEntity::Tag(_) => {}
        }
    }
    (functions, globals)
}

pub(crate) fn wasm_symbol_name_str<'data>(
    data: &'data [u8],
    sym: &WasmSymbol,
) -> Option<&'data str> {
    if !sym.has_name() {
        return None;
    }
    let bytes = data.get(sym.name_range())?;
    core::str::from_utf8(bytes).ok()
}

/// Collect used / disallowed `target_features` entries from all objects.
fn collect_target_feature_sets<'data>(
    layout_inputs: &[WasmObjectLayoutInput<'data>],
) -> Result<(
    HashSet<&'data str>,
    HashMap<&'data str, crate::input_data::FileId>,
)> {
    let mut used: HashSet<&'data str> = HashSet::new();
    // First file that disallowed each feature.
    let mut disallowed: HashMap<&'data str, crate::input_data::FileId> = HashMap::new();

    for input in layout_inputs {
        for feature in input.target_features {
            match feature.prefix {
                object::wasm::FEATURE_PREFIX_USED => {
                    used.insert(feature.name);
                }
                object::wasm::FEATURE_PREFIX_DISALLOWED => {
                    disallowed.entry(feature.name).or_insert(input.file_id);
                }
                other => {
                    bail!(
                        "unrecognized target_features prefix 0x{other:02x} for feature `{}`",
                        feature.name
                    );
                }
            }
        }
    }

    Ok((used, disallowed))
}

pub(crate) fn apply_explicit_features<'a>(
    used: &mut HashSet<&'a str>,
    extra_features: &'a [String],
    explicit_features: Option<&'a [String]>,
) {
    if let Some(explicit) = explicit_features {
        used.clear();
        used.extend(explicit.iter().map(String::as_str));
    }
    used.extend(extra_features.iter().map(String::as_str));
}

/// Shared memory requires `atomics` and `bulk-memory`.
fn validate_shared_memory_features(
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    symbol_db: &SymbolDb<'_, Wasm>,
) -> Result {
    if !symbol_db.args.check_features {
        return Ok(());
    }
    let (mut used, disallowed) = collect_target_feature_sets(layout_inputs)?;
    if let Some(&file_id) = disallowed.get("shared-mem") {
        bail!(
            "--shared-memory is disallowed by {} because it was not compiled with 'atomics' or 'bulk-memory' features.",
            symbol_db.file(file_id)
        );
    }

    apply_explicit_features(
        &mut used,
        &symbol_db.args.extra_features,
        symbol_db.args.features.as_deref(),
    );
    for feature in ["atomics", "bulk-memory"] {
        if !used.contains(feature) {
            bail!("'{feature}' feature must be used in order to use shared memory");
        }
    }
    Ok(())
}

fn parse_target_features_payload<'data>(
    data: &'data [u8],
) -> Result<Vec<WasmTargetFeature<'data>>> {
    let mut reader = BinaryReader::new(data, 0);
    let count = reader
        .read_var_u32()
        .context("invalid target_features feature count")?;
    let mut features = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let prefix = reader
            .read_u8()
            .context("truncated target_features feature prefix")?;
        let name = reader
            .read_string()
            .context("invalid target_features feature name")?;
        features.push(WasmTargetFeature { prefix, name });
    }
    ensure!(
        reader.eof(),
        "trailing bytes in target_features section after {} features",
        features.len()
    );
    Ok(features)
}

impl<'data> WasmLayout<'data> {
    fn add_code_section_size(
        &self,
        sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) {
        if self.code_section_size > 0 {
            sizes.increment(part_id::WASM_CODE, self.code_section_size);
        }
    }

    fn add_data_section_size(
        &self,
        sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) {
        if self.data_section_size > 0 {
            sizes.increment(part_id::WASM_DATA, self.data_section_size);
        }
    }
}

fn const_expr_encoded_size(expr: &ConstExpr<'_>) -> Result<u32> {
    let body = crate::wasm_writer::const_expr_body(expr)
        .context("Wasm const expression is missing end opcode")?;
    // instruction bytes plus the trailing `end` (0x0B) opcode
    u32::try_from(body.len() + 1).context("Wasm const expression too large")
}

/// Encoded size of one segment in the data section payload. See `data` in
/// <https://webassembly.github.io/spec/core/binary/modules.html#data-section>.
fn wasm_data_segment_encoded_size(kind: &DataKind<'_>, data_len: usize) -> Result<u32> {
    let data_len = u32::try_from(data_len).context("Wasm data segment too large")?;
    let payload_len = uleb128_size(u64::from(data_len)) as u32 + data_len;
    match kind {
        DataKind::Passive => Ok(1 + payload_len),
        DataKind::Active {
            memory_index,
            offset_expr,
        } => {
            let init_len = const_expr_encoded_size(offset_expr)?;
            let header = if *memory_index == 0 {
                1
            } else {
                1 + uleb128_size(u64::from(*memory_index)) as u32
            };
            Ok(header
                .checked_add(init_len)
                .and_then(|n| n.checked_add(payload_len))
                .context("Wasm data segment size overflow")?)
        }
    }
}

/// Byte length of the offset `expr` we emit (`i32.const` + SLEB + `end`).
fn output_i32_const_init_expr_size(offset: u32) -> u32 {
    1 + sleb128_size(i64::from(offset)) as u32 + 1
}

fn output_data_segment_encoded_size(
    data_len: usize,
    output_memory_offset: u32,
    output_memory_index: u32,
    passive: bool,
) -> Result<u32> {
    let data_len = u32::try_from(data_len).context("Wasm data segment too large")?;
    let payload_len = uleb128_size(u64::from(data_len)) as u32 + data_len;
    if passive {
        return payload_len
            .checked_add(1)
            .context("Wasm data segment size overflow");
    }
    let init_len = output_i32_const_init_expr_size(output_memory_offset);
    let header = if output_memory_index == 0 {
        1
    } else {
        1 + uleb128_size(u64::from(output_memory_index)) as u32
    };
    header
        .checked_add(init_len)
        .and_then(|n| n.checked_add(payload_len))
        .context("Wasm data segment size overflow")
}

/// Map data-section relocations onto owning segments as ranges into `relocs`.
fn classify_data_reloc_ranges(
    segments: &[WasmDataSegment<'_>],
    relocs: &[object::wasm::Relocation],
) -> Vec<(Range<u32>, u32)> {
    let payload_start_of = |segment: &WasmDataSegment<'_>| -> u32 {
        let data_len = u32::try_from(segment.data.len()).unwrap_or(u32::MAX);
        segment
            .section_offset
            .saturating_add(segment.encoded_size.saturating_sub(data_len))
    };

    let mut out = Vec::with_capacity(segments.len());
    let mut i = 0usize;
    for segment in segments {
        let payload_start = payload_start_of(segment);
        let end = segment.section_offset.saturating_add(segment.encoded_size);
        while i < relocs.len() && relocs[i].r_offset < payload_start {
            i += 1;
        }
        let lo = i;
        while i < relocs.len() && relocs[i].r_offset < end {
            i += 1;
        }
        out.push((
            u32::try_from(lo).unwrap_or(u32::MAX)..u32::try_from(i).unwrap_or(u32::MAX),
            payload_start,
        ));
    }
    out
}

/// Align `data_end` to [`STACK_ALIGNMENT`], then add the stack size.
fn stack_high_after_data(data_end: u32, stack_size: u32) -> Result<u32> {
    let stack_base = u32::try_from(crate::alignment::STACK_ALIGNMENT.align_up(u64::from(data_end)))
        .context("Wasm stack base overflow")?;
    stack_base
        .checked_add(stack_size)
        .context("Wasm stack pointer overflow")
}

/// Align the end of static data for `__heap_base`.
fn heap_base_after_data(data_end: u32) -> Result<u32> {
    u32::try_from(crate::alignment::STACK_ALIGNMENT.align_up(u64::from(data_end)))
        .context("Wasm heap base overflow")
}

fn data_start_address(
    stack_first: bool,
    stack_size: u32,
    global_base: Option<u32>,
    memory_base: u32,
) -> Result<u32> {
    if stack_first {
        if let Some(base) = global_base {
            if base < stack_size {
                bail!("--global-base cannot be less than stack size when --stack-first is used");
            }
            return Ok(base);
        }
        return Ok(stack_size);
    }
    Ok(global_base.unwrap_or(memory_base))
}

/// Initial `__stack_pointer` value for the chosen stack layout.
fn stack_pointer_init(data_end: u32, stack_size: u32, stack_first: bool) -> Result<u32> {
    ensure_stack_size_aligned(stack_size)?;
    if stack_first {
        Ok(stack_size)
    } else {
        stack_high_after_data(data_end, stack_size)
    }
}

fn heap_base_address(data_end: u32, stack_size: u32, stack_first: bool) -> Result<u32> {
    if stack_first {
        heap_base_after_data(data_end)
    } else {
        stack_high_after_data(data_end, stack_size)
    }
}

fn ensure_stack_size_aligned(stack_size: u32) -> Result {
    let align = crate::alignment::STACK_ALIGNMENT.value();
    ensure!(
        u64::from(stack_size).is_multiple_of(align),
        "stack size must be {align}-byte aligned"
    );
    Ok(())
}

fn data_segment_original_index(input: &WasmObjectLayoutInput<'_>, filtered_idx: usize) -> u32 {
    input
        .data_segment_original_indices
        .get(filtered_idx)
        .copied()
        .unwrap_or(filtered_idx as u32)
}

fn data_segment_alignment(input: &WasmObjectLayoutInput<'_>, original_index: u32) -> Alignment {
    input
        .segment_infos
        .get(original_index as usize)
        .map_or(crate::alignment::MIN, |info| info.alignment)
}

fn data_segment_is_tls(input: &WasmObjectLayoutInput<'_>, original_index: u32) -> bool {
    if let Some(info) = input.segment_infos.get(original_index as usize) {
        return info.is_tls();
    }
    input.symbols.iter().any(|sym| {
        sym.kind == object::wasm::SYM_TYPE_DATA
            && !sym.is_undefined()
            && sym.index == original_index
            && sym.flags.contains(object::wasm::SYM_TLS)
    })
}

fn input_has_tls_segments(input: &WasmObjectLayoutInput<'_>) -> bool {
    (0..input.data_segments.len())
        .any(|i| data_segment_is_tls(input, data_segment_original_index(input, i)))
}

// Active non-TLS bytes that must not be reapplied on every shared-memory instantiation.
fn input_has_shared_init_segment(input: &WasmObjectLayoutInput<'_>) -> bool {
    input
        .data_segments
        .iter()
        .enumerate()
        .any(|(filtered_idx, segment)| {
            let original = data_segment_original_index(input, filtered_idx);
            !data_segment_is_tls(input, original)
                && !segment.data.is_empty()
                && matches!(segment.kind, DataKind::Active { .. })
        })
}

fn max_tls_alignment(inputs: &[WasmObjectLayoutInput<'_>]) -> Alignment {
    inputs
        .iter()
        .flat_map(|input| {
            (0..input.data_segments.len()).filter_map(|i| {
                let original_index = data_segment_original_index(input, i);
                data_segment_is_tls(input, original_index)
                    .then(|| data_segment_alignment(input, original_index))
            })
        })
        .max()
        .unwrap_or(crate::alignment::MIN)
}

fn tls_reloc_value(addr: WasmDataAddress, tls_base: u32, addend: i64) -> Result<u32> {
    let offset = match addr {
        WasmDataAddress::Missing => return Ok(0),
        WasmDataAddress::TlsOffset(offset) => offset,
        WasmDataAddress::Placed(abs_addr) => abs_addr.checked_sub(tls_base).with_context(|| {
            format!("TLS relocation address 0x{abs_addr:x} is before TLS base 0x{tls_base:x}")
        })?,
        WasmDataAddress::Passive => bail!("{PASSIVE_DATA_RELOC_ERROR}"),
    };
    let value = i64::from(offset)
        .checked_add(addend)
        .context("Wasm TLS relocation value overflow")?;
    let value = i32::try_from(value).context("Wasm TLS relocation value out of range")?;
    Ok(value as u32)
}

fn layout_object_data<'data>(
    input: &WasmObjectLayoutInput<'data>,
    index_map: &WasmObjectIndexMap,
    memory_cursor: &mut u32,
    want_tls: bool,
    shared_passive_init: bool,
    mut tls_cursor: Option<&mut u32>,
) -> Result<Vec<WasmDataSegmentLayout<'data>>> {
    let segment_reloc_ranges =
        classify_data_reloc_ranges(&input.data_segments, &input.data_relocations);
    let mut segments = Vec::with_capacity(input.data_segments.len());
    for (filtered_idx, segment) in input.data_segments.iter().enumerate() {
        let original_index = data_segment_original_index(input, filtered_idx);
        if data_segment_is_tls(input, original_index) != want_tls {
            continue;
        }
        let (output_memory_index, output_memory_offset, passive, tls_template, shared_init) =
            if let Some(tls_cursor) = tls_cursor.as_deref_mut() {
                let output_memory_offset = if segment.data.is_empty() {
                    *tls_cursor
                } else {
                    let align = data_segment_alignment(input, original_index);
                    *tls_cursor = u32::try_from(align.align_up(u64::from(*tls_cursor)))
                        .context("Wasm TLS alignment overflow")?;
                    let output_memory_offset = *tls_cursor;
                    *tls_cursor = tls_cursor
                        .checked_add(
                            u32::try_from(segment.data.len())
                                .context("Wasm TLS segment too large")?,
                        )
                        .context("Wasm TLS size overflow")?;
                    output_memory_offset
                };
                (0, output_memory_offset, true, true, false)
            } else {
                match segment.kind {
                    DataKind::Passive => (0, 0, true, false, false),
                    DataKind::Active { memory_index, .. } => {
                        let output_memory_index =
                            remap_wasm_index(&index_map.memory_indices, memory_index, "memory")?;
                        // Linking `SegmentInfo.alignment` is a power-of-two exponent.
                        let align = data_segment_alignment(input, original_index);
                        *memory_cursor = u32::try_from(align.align_up(u64::from(*memory_cursor)))
                            .context("Wasm data segment alignment overflow")?;
                        let output_memory_offset = *memory_cursor;
                        *memory_cursor = memory_cursor
                            .checked_add(
                                u32::try_from(segment.data.len())
                                    .context("Wasm data segment too large")?,
                            )
                            .context("Wasm output memory offset overflow")?;
                        let shared_init = shared_passive_init && !segment.data.is_empty();
                        (
                            output_memory_index,
                            output_memory_offset,
                            shared_init,
                            false,
                            shared_init,
                        )
                    }
                }
            };
        let encoded_output_size = output_data_segment_encoded_size(
            segment.data.len(),
            output_memory_offset,
            output_memory_index,
            passive,
        )?;
        let (reloc_range, payload_start) = segment_reloc_ranges
            .get(filtered_idx)
            .cloned()
            .unwrap_or((0..0, 0));
        segments.push(WasmDataSegmentLayout {
            segment_index: original_index,
            data: segment.data,
            reloc_range,
            payload_start,
            output_memory_index,
            output_memory_offset,
            encoded_output_size,
            passive,
            tls_template,
            shared_init,
        });
    }
    Ok(segments)
}

pub(crate) fn output_data_segment_count(
    object_data_layouts: &[Vec<WasmDataSegmentLayout<'_>>],
) -> u32 {
    object_data_layouts
        .iter()
        .map(|obj| u32::try_from(obj.len()).unwrap_or(u32::MAX))
        .sum()
}

pub(crate) fn output_data_has_passive(
    object_data_layouts: &[Vec<WasmDataSegmentLayout<'_>>],
) -> bool {
    object_data_layouts
        .iter()
        .flatten()
        .any(|segment| segment.passive)
}

/// Original data-segment index to output index. Missing entries were removed by GC.
fn output_data_segment_indices(
    object_data_layouts: &[Vec<WasmDataSegmentLayout<'_>>],
) -> Result<Vec<Vec<Option<u32>>>> {
    let mut next = 0u32;
    let mut maps = Vec::with_capacity(object_data_layouts.len());
    for segments in object_data_layouts {
        let mut by_original = Vec::new();
        for segment in segments {
            let slot = segment.segment_index as usize;
            if slot >= by_original.len() {
                by_original.resize(slot + 1, None);
            }
            ensure!(
                by_original[slot].is_none(),
                "duplicate Wasm data segment index {}",
                segment.segment_index
            );
            by_original[slot] = Some(next);
            next = next
                .checked_add(1)
                .ok_or_else(|| crate::error!("Wasm data segment count overflow"))?;
        }
        maps.push(by_original);
    }
    Ok(maps)
}

struct DataIndexImm {
    offset: usize,
    len: usize,
    index: u32,
}

/// `memory.init` and `data.drop` carry a data-segment index immediate. No relocation type names it.
fn data_index_immediates(body: &[u8]) -> Result<Vec<DataIndexImm>> {
    // `memory.init` is `0xfc 0x08` and `data.drop` is `0xfc 0x09`, with a minimal ULEB opcode.
    // Skip the decode when neither sequence is present.
    static MEMORY_INIT: std::sync::LazyLock<memchr::memmem::Finder<'static>> =
        std::sync::LazyLock::new(|| memchr::memmem::Finder::new(b"\xfc\x08"));
    static DATA_DROP: std::sync::LazyLock<memchr::memmem::Finder<'static>> =
        std::sync::LazyLock::new(|| memchr::memmem::Finder::new(b"\xfc\x09"));
    if MEMORY_INIT.find(body).is_none() && DATA_DROP.find(body).is_none() {
        return Ok(Vec::new());
    }

    let reader = BinaryReader::new(body, 0);
    let mut ops = wasmparser::FunctionBody::new(reader)
        .get_operators_reader()
        .map_err(crate::error::Error::from)
        .context("failed to parse Wasm function body")?;
    let mut imms = Vec::new();
    while !ops.eof() {
        let pos = ops.original_position();
        let op = ops
            .read()
            .map_err(crate::error::Error::from)
            .context("failed to parse Wasm function body")?;

        let (wasmparser::Operator::MemoryInit {
            data_index: index, ..
        }
        | wasmparser::Operator::DataDrop { data_index: index }) = op
        else {
            continue;
        };

        let at = data_index_leb_offset(body, pos as usize)?;
        imms.push(DataIndexImm {
            offset: at,
            len: uleb128_len(body.get(at..).unwrap_or_default())?,
            index,
        });
    }
    Ok(imms)
}

fn data_index_leb_offset(body: &[u8], op_pos: usize) -> Result<usize> {
    ensure!(
        body.get(op_pos) == Some(&0xfc),
        "expected bulk-memory prefix at function byte {op_pos}"
    );
    let mut cursor = op_pos + 1;
    cursor += uleb128_len(body.get(cursor..).unwrap_or_default())?;
    Ok(cursor)
}

fn uleb128_len(bytes: &[u8]) -> Result<usize> {
    let mut cursor = bytes;
    let before = cursor.len();
    leb128::read::unsigned(&mut cursor)
        .map_err(|err| crate::error!("invalid Wasm LEB128: {err}"))?;
    Ok(before - cursor.len())
}

fn remap_body_data_indices(
    body: &mut WasmFunctionBody<'_>,
    output_indices: &[Option<u32>],
    relocs: &mut [object::wasm::Relocation],
) -> Result<bool> {
    let mut imms = data_index_immediates(&body.bytes)?;
    if imms.is_empty() {
        return Ok(false);
    }
    for imm in &mut imms {
        imm.index = output_indices
            .get(imm.index as usize)
            .copied()
            .flatten()
            .ok_or_else(|| {
                crate::error!(
                    "memory.init/data.drop references data segment {}, which is not in the output",
                    imm.index
                )
            })?;
    }
    apply_data_index_fixups(body, &imms, relocs)?;
    Ok(true)
}

fn apply_data_index_fixups(
    body: &mut WasmFunctionBody<'_>,
    imms: &[DataIndexImm],
    relocs: &mut [object::wasm::Relocation],
) -> Result {
    let resize = imms
        .iter()
        .any(|imm| uleb128_size(u64::from(imm.index)) != imm.len);
    if !resize {
        let bytes = body.bytes.to_mut();
        for imm in imms {
            let written =
                crate::wasm_writer::write_uleb128(&mut bytes[imm.offset..], u64::from(imm.index));
            ensure!(
                written == imm.len,
                "Wasm data index LEB width changed unexpectedly"
            );
        }
        return Ok(());
    }

    let old = body.bytes.as_ref();
    let mut new_bytes = Vec::with_capacity(old.len());
    let mut cursor = 0usize;
    for imm in imms {
        ensure!(
            imm.offset >= cursor && imm.offset + imm.len <= old.len(),
            "Wasm data index fixup is outside the function body"
        );
        new_bytes.extend_from_slice(&old[cursor..imm.offset]);
        let mut buf = [0u8; 5];
        let written = crate::wasm_writer::write_uleb128(&mut buf, u64::from(imm.index));
        new_bytes.extend_from_slice(&buf[..written]);
        cursor = imm.offset + imm.len;
    }
    new_bytes.extend_from_slice(&old[cursor..]);

    // `code_offset` stays the input payload offset. Shift later relocations by the
    // bytes inserted or removed so that `offset - code_offset` still indexes the rewritten body.
    let code_offset = i64::from(body.code_offset);
    for reloc in relocs.iter_mut() {
        let rel = i64::from(reloc.r_offset) - code_offset;
        let mut shift = 0i64;
        for imm in imms {
            let new_len = uleb128_size(u64::from(imm.index)) as i64;
            if rel >= (imm.offset + imm.len) as i64 {
                shift += new_len - imm.len as i64;
            }
        }
        if shift != 0 {
            let updated = i64::from(reloc.r_offset)
                .checked_add(shift)
                .ok_or_else(|| crate::error!("Wasm relocation offset overflow"))?;
            reloc.r_offset = u32::try_from(updated)
                .map_err(|_| crate::error!("Wasm relocation offset overflow"))?;
        }
    }
    body.bytes = Cow::Owned(new_bytes);
    Ok(())
}

fn remap_data_segment_immediates(
    bodies: &mut [WasmFunctionBody<'_>],
    object_code_relocations: &mut [Vec<object::wasm::Relocation>],
    object_data_layouts: &[Vec<WasmDataSegmentLayout<'_>>],
) -> Result<bool> {
    let output_indices = output_data_segment_indices(object_data_layouts)?;
    let mut referenced = false;
    for body in bodies.iter_mut() {
        let object_index = body.object_index;
        let reloc_range = body.reloc_range.clone();
        let indices = output_indices.get(object_index).ok_or_else(|| {
            crate::error!("Wasm function body object index {object_index} out of range")
        })?;
        let relocs = object_code_relocations
            .get_mut(object_index)
            .ok_or_else(|| {
                crate::error!("Wasm code relocations for object {object_index} missing")
            })?;
        let start = reloc_range.start as usize;
        let end = reloc_range.end as usize;
        let body_relocs = relocs.get_mut(start..end).ok_or_else(|| {
            crate::error!("Wasm function relocation range {start}..{end} is out of range")
        })?;
        if remap_body_data_indices(body, indices, body_relocs)? {
            referenced = true;
        }
    }
    Ok(referenced)
}

fn compute_data_section_size(object_data_layouts: &[Vec<WasmDataSegmentLayout<'_>>]) -> u64 {
    let segment_count = output_data_segment_count(object_data_layouts);
    if segment_count == 0 {
        return 0;
    }
    let count_leb_size = uleb128_size(u64::from(segment_count)) as u64;
    let segments_total: u64 = object_data_layouts
        .iter()
        .flatten()
        .map(|segment| u64::from(segment.encoded_output_size))
        .sum();
    let payload_size = count_leb_size + segments_total;
    let payload_size_leb_size = uleb128_size(payload_size) as u64;

    // `section` envelope. See <https://webassembly.github.io/spec/core/binary/modules.html#binary-section>
    1 + payload_size_leb_size + payload_size
}

fn compute_code_section_size(bodies: &[WasmFunctionBody<'_>]) -> u64 {
    if bodies.is_empty() {
        return 0;
    }
    let count = bodies.len() as u32;
    let count_leb_size = uleb128_size(u64::from(count)) as u64;
    let bodies_with_prefix_total: u64 = bodies
        .iter()
        .map(|b| {
            let body_len = b.bytes.len() as u64;
            uleb128_size(body_len) as u64 + body_len
        })
        .sum();
    let payload_size = count_leb_size + bodies_with_prefix_total;
    let payload_size_leb_size = uleb128_size(payload_size) as u64;

    // section id (1 byte) + payload size LEB + payload
    1 + payload_size_leb_size + payload_size
}

#[derive(Debug, Default)]
pub(crate) struct WasmObjectIndexMap {
    /// Maps this object's local type index to the final output type index.
    pub(crate) type_indices: Vec<u32>,
    pub(crate) function_indices: Vec<u32>,
    pub(crate) global_indices: Vec<u32>,
    pub(crate) tag_indices: Vec<u32>,
    pub(crate) memory_indices: Vec<u32>,
    pub(crate) table_indices: Vec<u32>,
    pub(crate) data_addresses: Vec<WasmDataAddress>,
    pub(crate) got_mem_globals: Vec<Option<u32>>,
    pub(crate) got_func_globals: Vec<Option<u32>>,
    pub(crate) function_symbol_redirects: Vec<Option<u32>>,
}

impl WasmObjectIndexMap {
    /// Resolve a code/data relocation to its output value using the symbol table from the same
    /// object.
    pub(crate) fn resolve_reloc(
        &self,
        reloc: &object::wasm::Relocation,
        symbols: &[WasmSymbol],
        function_table_slots: &[u32],
        memory_base: u32,
        table_base: u32,
        tls_base: u32,
    ) -> Result<u32> {
        if reloc.r_type == object::wasm::R_WASM_TYPE_INDEX_LEB {
            return remap_wasm_index(&self.type_indices, reloc.r_index, "type");
        }

        let sym = symbols
            .get(reloc.r_index as usize)
            .with_context(|| format!("relocation symbol index {} out of range", reloc.r_index))?;

        match reloc.r_type {
            object::wasm::R_WASM_FUNCTION_INDEX_LEB | object::wasm::R_WASM_FUNCTION_INDEX_I32 => {
                ensure!(
                    sym.kind == object::wasm::SYM_TYPE_FUNCTION,
                    "R_WASM_FUNCTION_INDEX_* references non-function symbol"
                );
                self.output_function_index(reloc.r_index as usize, sym)
            }
            object::wasm::R_WASM_GLOBAL_INDEX_LEB | object::wasm::R_WASM_GLOBAL_INDEX_I32 => {
                match sym.kind {
                    object::wasm::SYM_TYPE_GLOBAL => {
                        remap_wasm_index(&self.global_indices, sym.index, "global")
                    }
                    object::wasm::SYM_TYPE_DATA => self
                        .got_mem_globals
                        .get(reloc.r_index as usize)
                        .copied()
                        .flatten()
                        .with_context(|| {
                            format!(
                                "missing GOT.mem global for data symbol index {}",
                                reloc.r_index
                            )
                        }),
                    object::wasm::SYM_TYPE_FUNCTION => self
                        .got_func_globals
                        .get(reloc.r_index as usize)
                        .copied()
                        .flatten()
                        .with_context(|| {
                            format!(
                                "missing GOT.func global for function symbol index {}",
                                reloc.r_index
                            )
                        }),
                    other => {
                        bail!("R_WASM_GLOBAL_INDEX_* references unsupported symbol kind {other:?}")
                    }
                }
            }
            object::wasm::R_WASM_TABLE_NUMBER_LEB => {
                ensure!(
                    sym.kind == object::wasm::SYM_TYPE_TABLE,
                    "R_WASM_TABLE_NUMBER_LEB references non-table symbol"
                );
                remap_wasm_index(&self.table_indices, sym.index, "table")
            }
            object::wasm::R_WASM_MEMORY_ADDR_LEB
            | object::wasm::R_WASM_MEMORY_ADDR_SLEB
            | object::wasm::R_WASM_MEMORY_ADDR_I32
            | object::wasm::R_WASM_MEMORY_ADDR_REL_SLEB
            | object::wasm::R_WASM_MEMORY_ADDR_TLS_SLEB => {
                ensure!(
                    sym.kind == object::wasm::SYM_TYPE_DATA,
                    "R_WASM_MEMORY_ADDR_* references non-data symbol"
                );
                let addr = self
                    .data_addresses
                    .get(reloc.r_index as usize)
                    .copied()
                    .with_context(|| {
                        format!(
                            "data address for symbol index {} out of range",
                            reloc.r_index
                        )
                    })?;
                if reloc.r_type == object::wasm::R_WASM_MEMORY_ADDR_TLS_SLEB {
                    tls_reloc_value(addr, tls_base, reloc.r_addend)
                } else if reloc.r_type == object::wasm::R_WASM_MEMORY_ADDR_REL_SLEB {
                    let addr = memory_address_base(addr)?;
                    let relative =
                        i64::from(addr.unwrap_or(0)) - i64::from(memory_base) + reloc.r_addend;
                    let relative =
                        i32::try_from(relative).context("Wasm REL_SLEB relocation out of range")?;
                    Ok(relative as u32)
                } else {
                    Ok(memory_address_base(addr)?.unwrap_or(0))
                }
            }
            object::wasm::R_WASM_TABLE_INDEX_SLEB
            | object::wasm::R_WASM_TABLE_INDEX_I32
            | object::wasm::R_WASM_TABLE_INDEX_REL_SLEB => {
                ensure!(
                    sym.kind == object::wasm::SYM_TYPE_FUNCTION,
                    "R_WASM_TABLE_INDEX_* references non-function symbol"
                );
                let func_out = self.output_function_index(reloc.r_index as usize, sym)?;
                let slot = function_table_slots
                    .get(func_out as usize)
                    .copied()
                    .unwrap_or(u32::MAX);
                ensure!(
                    slot != u32::MAX,
                    "function {func_out} has no indirect table slot"
                );
                if reloc.r_type == object::wasm::R_WASM_TABLE_INDEX_REL_SLEB {
                    if slot == 0 {
                        return Ok(0);
                    }
                    let relative = slot
                        .checked_sub(table_base)
                        .context("Wasm TABLE_INDEX_REL_SLEB relocation out of range")?;
                    Ok(relative)
                } else {
                    Ok(slot)
                }
            }
            object::wasm::R_WASM_EVENT_INDEX_LEB => {
                ensure!(
                    sym.kind == object::wasm::SYM_TYPE_EVENT,
                    "R_WASM_EVENT_INDEX_LEB references non-tag symbol"
                );
                remap_wasm_index(&self.tag_indices, sym.index, "tag")
            }
            object::wasm::R_WASM_FUNCTION_OFFSET_I32 => {
                bail!("function offset relocations are not supported yet");
            }
            object::wasm::R_WASM_SECTION_OFFSET_I32 => {
                bail!("section offset relocations are not supported yet");
            }
            other => bail!(
                "unsupported Wasm relocation type {}",
                other.name().unwrap_or("unknown")
            ),
        }
    }

    /// Output function index for a linking-section symbol.
    fn output_function_index(&self, symbol_offset: usize, sym: &WasmSymbol) -> Result<u32> {
        if let Some(out) = self
            .function_symbol_redirects
            .get(symbol_offset)
            .copied()
            .flatten()
        {
            return Ok(out);
        }
        remap_wasm_index(&self.function_indices, sym.index, "function")
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum WasmGcUnit {
    DefinedFunction(u32),
    DefinedGlobal(u32),
    DataSegment(u32),
    FunctionImport(u32),
    GlobalImport(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
enum WasmGcUnitState {
    #[default]
    Dead = 0,
    Live = 1,
}

impl WasmGcUnitState {
    fn is_live(self) -> bool {
        self == Self::Live
    }
}

#[derive(Debug, Default)]
pub(crate) struct WasmObjectLayout<'data> {
    pub(crate) symbol_id_range: crate::symbol_db::SymbolIdRange,
    pub(crate) file_id: crate::input_data::FileId,
    // Set once per-unit GC states have been allocated at object activate.
    gc_states_ready: bool,
    gc_defined_functions: Vec<WasmGcUnitState>,
    gc_defined_globals: Vec<WasmGcUnitState>,
    gc_data_segments: Vec<WasmGcUnitState>,
    gc_function_imports: Vec<WasmGcUnitState>,
    gc_global_imports: Vec<WasmGcUnitState>,
    func_import_symbol_offsets: Vec<Vec<usize>>,
    global_import_symbol_offsets: Vec<Vec<usize>>,
    relocs_ready: bool,
    code_relocations: Vec<object::wasm::Relocation>,
    data_relocations: Vec<object::wasm::Relocation>,
    function_bodies: Vec<WasmFunctionBody<'data>>,
    data_segments: Vec<WasmDataSegment<'data>>,
    function_body_spans: Vec<(u32, u32)>,
    data_segment_spans: Vec<(u32, u32)>,
    defined_function_live_ordinal: Vec<u32>,
    defined_global_live_ordinal: Vec<u32>,
}

struct DecodedCodeData<'data> {
    ready: bool,
    code_relocations: Vec<object::wasm::Relocation>,
    data_relocations: Vec<object::wasm::Relocation>,
    function_bodies: Vec<WasmFunctionBody<'data>>,
    data_segments: Vec<WasmDataSegment<'data>>,
}

impl<'data> WasmObjectLayout<'data> {
    /// Allocate per-unit GC states from the object's unit counts.
    fn ensure_gc_states(&mut self, file: &File<'_>) {
        if self.gc_states_ready {
            return;
        }
        self.gc_defined_functions =
            vec![WasmGcUnitState::Dead; file.num_defined_functions as usize];
        self.gc_defined_globals = vec![WasmGcUnitState::Dead; file.num_defined_globals as usize];
        self.gc_data_segments = vec![WasmGcUnitState::Dead; file.num_data_segments as usize];
        self.gc_function_imports = vec![WasmGcUnitState::Dead; file.num_function_imports as usize];
        self.gc_global_imports = vec![WasmGcUnitState::Dead; file.num_global_imports as usize];

        let mut func_import_symbol_offsets = vec![Vec::new(); file.num_function_imports as usize];
        let mut global_import_symbol_offsets = vec![Vec::new(); file.num_global_imports as usize];
        for (sym_offset, sym) in file.symbols.iter().enumerate() {
            if !sym.is_undefined() {
                continue;
            }
            match sym.kind {
                object::wasm::SYM_TYPE_FUNCTION => {
                    if let Some(slots) = func_import_symbol_offsets.get_mut(sym.index as usize) {
                        slots.push(sym_offset);
                    }
                }
                object::wasm::SYM_TYPE_GLOBAL => {
                    if let Some(slots) = global_import_symbol_offsets.get_mut(sym.index as usize) {
                        slots.push(sym_offset);
                    }
                }
                _ => {}
            }
        }
        self.func_import_symbol_offsets = func_import_symbol_offsets;
        self.global_import_symbol_offsets = global_import_symbol_offsets;
        self.gc_states_ready = true;
    }

    fn state(&self, unit: WasmGcUnit) -> Option<WasmGcUnitState> {
        match unit {
            WasmGcUnit::DefinedFunction(i) => self.gc_defined_functions.get(i as usize).copied(),
            WasmGcUnit::DefinedGlobal(i) => self.gc_defined_globals.get(i as usize).copied(),
            WasmGcUnit::DataSegment(i) => self.gc_data_segments.get(i as usize).copied(),
            WasmGcUnit::FunctionImport(i) => self.gc_function_imports.get(i as usize).copied(),
            WasmGcUnit::GlobalImport(i) => self.gc_global_imports.get(i as usize).copied(),
        }
    }

    fn state_mut(&mut self, unit: WasmGcUnit) -> Option<&mut WasmGcUnitState> {
        match unit {
            WasmGcUnit::DefinedFunction(i) => self.gc_defined_functions.get_mut(i as usize),
            WasmGcUnit::DefinedGlobal(i) => self.gc_defined_globals.get_mut(i as usize),
            WasmGcUnit::DataSegment(i) => self.gc_data_segments.get_mut(i as usize),
            WasmGcUnit::FunctionImport(i) => self.gc_function_imports.get_mut(i as usize),
            WasmGcUnit::GlobalImport(i) => self.gc_global_imports.get_mut(i as usize),
        }
    }

    fn is_dead(&self, unit: WasmGcUnit) -> bool {
        self.state(unit) == Some(WasmGcUnitState::Dead)
    }

    fn mark_live(&mut self, unit: WasmGcUnit) -> bool {
        match self.state_mut(unit) {
            Some(state) if *state == WasmGcUnitState::Dead => {
                *state = WasmGcUnitState::Live;
                true
            }
            _ => false,
        }
    }

    /// Decode code/data reloc sections and keep borrowed bodies/segments once per object.
    fn ensure_relocs_decoded(&mut self, file: &File<'data>) -> Result {
        if self.relocs_ready {
            return Ok(());
        }

        let code_relocations = decode_sorted_relocs_for(
            file,
            file.standard_section_index[object::wasm::SEC_CODE.0 as usize],
        );
        let data_relocations = decode_sorted_relocs_for(
            file,
            file.standard_section_index[object::wasm::SEC_DATA.0 as usize],
        );

        let function_bodies = file.function_bodies()?;
        let function_body_spans = function_bodies
            .iter()
            .map(function_body_span)
            .collect::<Result<Vec<_>>>()?;
        let data_segments = file.data_segments()?;
        let data_segment_spans = data_segments
            .iter()
            .map(data_segment_span)
            .collect::<Result<Vec<_>>>()?;

        self.function_bodies = function_bodies;
        self.data_segments = data_segments;
        self.function_body_spans = function_body_spans;
        self.data_segment_spans = data_segment_spans;
        self.code_relocations = code_relocations;
        self.data_relocations = data_relocations;
        self.relocs_ready = true;
        Ok(())
    }

    /// Pack live defined function/global ordinals into dense 0..n maps after the GC walk.
    fn compute_live_ordinals(&mut self) {
        self.defined_function_live_ordinal = pack_live_ordinals(&self.gc_defined_functions);
        self.defined_global_live_ordinal = pack_live_ordinals(&self.gc_defined_globals);
    }

    fn take_decoded_code_data(&mut self) -> DecodedCodeData<'data> {
        let ready = self.relocs_ready;
        self.relocs_ready = false;
        self.function_body_spans.clear();
        self.data_segment_spans.clear();
        DecodedCodeData {
            ready,
            code_relocations: std::mem::take(&mut self.code_relocations),
            data_relocations: std::mem::take(&mut self.data_relocations),
            function_bodies: std::mem::take(&mut self.function_bodies),
            data_segments: std::mem::take(&mut self.data_segments),
        }
    }

    fn is_data_segment_live(&self, index: usize) -> bool {
        gc_index_is_live(&self.gc_data_segments, index)
    }

    fn is_defined_function_live(&self, index: usize) -> bool {
        gc_index_is_live(&self.gc_defined_functions, index)
    }

    fn is_defined_global_live(&self, index: usize) -> bool {
        gc_index_is_live(&self.gc_defined_globals, index)
    }

    fn live_function_import_bits(&self) -> Vec<bool> {
        gc_live_bits(&self.gc_function_imports)
    }

    fn live_global_import_bits(&self) -> Vec<bool> {
        gc_live_bits(&self.gc_global_imports)
    }

    /// True when GC state was never allocated (object not activated) or every unit is live.
    fn all_units_live(&self) -> bool {
        !self.gc_states_ready
            || [
                self.gc_defined_functions.as_slice(),
                self.gc_defined_globals.as_slice(),
                self.gc_data_segments.as_slice(),
                self.gc_function_imports.as_slice(),
                self.gc_global_imports.as_slice(),
            ]
            .into_iter()
            .all(gc_all_live)
    }

    fn all_defined_functions_live(&self) -> bool {
        !self.gc_states_ready || gc_all_live(&self.gc_defined_functions)
    }

    fn all_defined_globals_live(&self) -> bool {
        !self.gc_states_ready || gc_all_live(&self.gc_defined_globals)
    }

    fn all_data_segments_live(&self) -> bool {
        !self.gc_states_ready || gc_all_live(&self.gc_data_segments)
    }

    fn mark_all_units_live(&mut self) {
        for states in [
            &mut self.gc_defined_functions,
            &mut self.gc_defined_globals,
            &mut self.gc_data_segments,
            &mut self.gc_function_imports,
            &mut self.gc_global_imports,
        ] {
            states.fill(WasmGcUnitState::Live);
        }
    }
}

fn gc_index_is_live(states: &[WasmGcUnitState], index: usize) -> bool {
    states.get(index).is_some_and(|s| s.is_live())
}

fn gc_all_live(states: &[WasmGcUnitState]) -> bool {
    states.iter().copied().all(WasmGcUnitState::is_live)
}

fn gc_live_bits(states: &[WasmGcUnitState]) -> Vec<bool> {
    states.iter().map(|s| s.is_live()).collect()
}

fn pack_live_ordinals(states: &[WasmGcUnitState]) -> Vec<u32> {
    let mut next = 0u32;
    states
        .iter()
        .map(|state| {
            if state.is_live() {
                let ordinal = next;
                next += 1;
                ordinal
            } else {
                WASM_DEAD_INDEX
            }
        })
        .collect()
}

fn identity_ordinals(n: usize) -> Vec<u32> {
    (0..n as u32).collect()
}

fn sort_relocations_by_offset(relocs: &mut [object::wasm::Relocation]) {
    if relocs.windows(2).any(|w| w[0].r_offset > w[1].r_offset) {
        relocs.sort_unstable_by_key(|r| r.r_offset);
    }
}

fn decode_relocs_for(
    file: &File<'_>,
    target_section_index: Option<u32>,
) -> Vec<object::wasm::Relocation> {
    let Some(target) = target_section_index else {
        return Vec::new();
    };
    file.sections
        .get(target as usize)
        .map(|section| section.relocations.clone())
        .unwrap_or_default()
}

fn decode_sorted_relocs_for(
    file: &File<'_>,
    target_section_index: Option<u32>,
) -> Vec<object::wasm::Relocation> {
    let mut relocs = decode_relocs_for(file, target_section_index);
    sort_relocations_by_offset(&mut relocs);
    relocs
}

fn reloc_index_range(relocs: &[object::wasm::Relocation], start: u32, end: u32) -> Range<usize> {
    let lo = relocs.partition_point(|r| r.r_offset < start);
    let hi = relocs.partition_point(|r| r.r_offset < end);
    lo..hi
}

fn relocs_in_offset_range(
    relocs: &[object::wasm::Relocation],
    start: u32,
    end: u32,
) -> &[object::wasm::Relocation] {
    &relocs[reloc_index_range(relocs, start, end)]
}

fn function_body_span(body: &WasmFunctionBody<'_>) -> Result<(u32, u32)> {
    let start = body.code_offset;
    let len = u32::try_from(body.bytes.len()).context("Wasm function body too large")?;
    let end = start
        .checked_add(len)
        .context("Wasm function body span overflow")?;
    Ok((start, end))
}

fn data_segment_span(segment: &WasmDataSegment<'_>) -> Result<(u32, u32)> {
    let start = segment.section_offset;
    let end = start
        .checked_add(segment.encoded_size)
        .context("Wasm data segment span overflow")?;
    Ok((start, end))
}

/// Map a linking symbol to its file-local GC unit, if any.
fn wasm_gc_unit_for_symbol(file: &File<'_>, symbol: &WasmSymbol) -> Option<WasmGcUnit> {
    match symbol.kind {
        object::wasm::SYM_TYPE_FUNCTION if symbol.is_undefined() => {
            Some(WasmGcUnit::FunctionImport(symbol.index))
        }
        object::wasm::SYM_TYPE_FUNCTION => symbol
            .index
            .checked_sub(file.num_function_imports)
            .map(WasmGcUnit::DefinedFunction),
        object::wasm::SYM_TYPE_GLOBAL if symbol.is_undefined() => {
            Some(WasmGcUnit::GlobalImport(symbol.index))
        }
        object::wasm::SYM_TYPE_GLOBAL => symbol
            .index
            .checked_sub(file.num_global_imports)
            .map(WasmGcUnit::DefinedGlobal),
        object::wasm::SYM_TYPE_DATA if !symbol.is_undefined() => {
            Some(WasmGcUnit::DataSegment(symbol.index))
        }
        _ => None,
    }
}

#[derive(Debug)]
struct WasmObjectLayoutInput<'data> {
    /// Input module bytes.
    data: &'data [u8],
    types: Vec<wasmparser::FuncType>,
    function_imports: Vec<WasmFunctionImport<'data>>,
    global_imports: Vec<WasmGlobalImport<'data>>,
    tag_imports: Vec<WasmTagImport<'data>>,
    live_function_imports: Vec<bool>,
    live_global_imports: Vec<bool>,
    memory_imports: Vec<MemoryType>,
    table_imports: Vec<wasmparser::TableType>,
    module_functions: Vec<u32>,
    globals: Vec<OutputGlobal<'data>>,
    tags: Vec<wasmparser::TagType>,
    exports: Vec<OutputExport<'data>>,
    function_bodies: Vec<WasmFunctionBody<'data>>,
    memories: Vec<MemoryType>,
    unsupported_output: Vec<&'static str>,
    code_relocations: Vec<object::wasm::Relocation>,
    data_segments: Vec<WasmDataSegment<'data>>,
    data_segment_original_indices: Vec<u32>,
    segment_infos: &'data [WasmSegmentInfo<'data>],
    data_relocations: Vec<object::wasm::Relocation>,
    symbols: &'data [WasmSymbol],
    tag_symbol_indices: Vec<usize>,
    init_funcs: &'data [object::wasm::InitFunc],
    target_features: &'data [WasmTargetFeature<'data>],
    symbol_id_range: crate::symbol_db::SymbolIdRange,
    file_id: crate::input_data::FileId,
    defined_function_live_ordinal: Vec<u32>,
    defined_global_live_ordinal: Vec<u32>,
    debug_sections: Vec<DebugSectionInput<'data>>,
}

#[derive(Debug, Clone, Copy)]
struct WasmObjectIndexBases {
    defined_function_base: u32,
    defined_global_base: u32,
}

impl<'data> WasmObjectLayoutInput<'data> {
    fn from_file(
        file: &'data File<'data>,
        layout: &WasmObjectLayout<'data>,
        decoded: DecodedCodeData<'data>,
    ) -> Result<Self> {
        let symbol_id_range = layout.symbol_id_range;
        let file_id = layout.file_id;

        let all_live = layout.all_units_live();
        let keep_all_functions = layout.all_defined_functions_live();
        let keep_all_globals = layout.all_defined_globals_live();
        let keep_all_data_segments = layout.all_data_segments_live();

        let mut types = Vec::new();
        if let Some(type_section) = file.type_section_reader()? {
            for group in type_section {
                for ty in group?.into_types() {
                    let wasmparser::CompositeInnerType::Func(func) = ty.composite_type.inner else {
                        bail!("Wasm non-function types are not emitted")
                    };
                    types.push(func);
                }
            }
        }

        let mut tags = Vec::new();
        if let Some(reader) = file.tag_section_reader()? {
            for tag in reader {
                tags.push(tag?);
            }
        }

        let mut function_imports = Vec::new();
        let mut global_imports = Vec::new();
        let mut memory_imports = Vec::new();
        let mut table_imports = Vec::new();
        let mut tag_imports = Vec::new();
        if let Some(imports) = file.import_section_reader()? {
            for import in imports.into_imports() {
                let import = import?;
                match import.ty {
                    TypeRef::Func(type_index) | TypeRef::FuncExact(type_index) => {
                        function_imports.push(WasmFunctionImport {
                            module: import.module,
                            name: import.name,
                            type_index,
                        });
                    }
                    TypeRef::Global(ty) => {
                        global_imports.push(WasmGlobalImport {
                            module: import.module,
                            name: import.name,
                            ty,
                        });
                    }
                    TypeRef::Table(ty) => {
                        table_imports.push(ty);
                    }
                    TypeRef::Memory(memory) => {
                        memory_imports.push(memory);
                    }
                    TypeRef::Tag(ty) => tag_imports.push(WasmTagImport {
                        module: import.module,
                        name: import.name,
                        ty,
                    }),
                }
            }
        }

        let live_function_imports = if all_live {
            vec![true; function_imports.len()]
        } else {
            layout.live_function_import_bits()
        };
        let live_global_imports = if all_live {
            vec![true; global_imports.len()]
        } else {
            layout.live_global_import_bits()
        };

        let code_section_index = file.standard_section_index[object::wasm::SEC_CODE.0 as usize];
        let data_section_index = file.standard_section_index[object::wasm::SEC_DATA.0 as usize];

        let (code_relocations_all, data_relocations_all) = if decoded.ready {
            (decoded.code_relocations, decoded.data_relocations)
        } else {
            (
                decode_sorted_relocs_for(file, code_section_index),
                decode_sorted_relocs_for(file, data_section_index),
            )
        };

        // TODO(wasm): Relocations targeting `.debug*` are not applied yet. The sections are
        // emitted (see `build_debug_section`), but until their relocations are resolved, the
        // emitted debug info points at stale offsets.
        let has_unsupported_non_code_relocs =
            file.sections.iter().enumerate().any(|(index, section)| {
                if section.relocations.is_empty() {
                    return false;
                }
                let target = Some(index as u32);
                if target == code_section_index || target == data_section_index {
                    return false;
                }
                !file.section_is_debug(index as u32)
            });

        let mut unsupported_output = Vec::new();
        if has_unsupported_non_code_relocs {
            unsupported_output.push("non-code relocation");
        }
        if !data_relocations_all.is_empty()
            && !data_relocations_are_supported(&data_relocations_all)
        {
            unsupported_output.push("data relocation");
        }
        if file.standard_section_index[object::wasm::SEC_TABLE.0 as usize].is_some() {
            unsupported_output.push("table definition");
        }
        if file.standard_section_index[object::wasm::SEC_START.0 as usize].is_some() {
            unsupported_output.push("start");
        }
        let all_data_segments = if decoded.ready {
            decoded.data_segments
        } else {
            file.data_segments()?
        };
        let all_module_functions = file.module_functions()?;
        let all_function_bodies = if decoded.ready {
            decoded.function_bodies
        } else {
            file.function_bodies()?
        };
        ensure!(
            all_module_functions.len() == all_function_bodies.len(),
            "Wasm function and code section counts differ"
        );
        let memories = file.memories()?;

        let all_globals = file
            .module_globals()?
            .into_iter()
            .map(|global| {
                let init_expr_body = crate::wasm_writer::const_expr_body(&global.init_expr)
                    .context("Wasm global initializer is missing end opcode")?;
                Ok(OutputGlobal {
                    ty: global.ty,
                    init_expr_body: Cow::Borrowed(init_expr_body),
                })
            })
            .collect::<Result<Vec<_>>>()?;

        let defined_function_live_ordinal = if keep_all_functions {
            identity_ordinals(all_module_functions.len())
        } else {
            layout.defined_function_live_ordinal.clone()
        };
        let defined_global_live_ordinal = if keep_all_globals {
            identity_ordinals(all_globals.len())
        } else {
            layout.defined_global_live_ordinal.clone()
        };

        let (module_functions, function_bodies, code_relocations) = if keep_all_functions {
            // All defined functions live.
            (
                all_module_functions,
                all_function_bodies,
                code_relocations_all,
            )
        } else {
            let mut module_functions = Vec::new();
            let mut function_bodies = Vec::new();
            let mut code_relocations = Vec::new();
            for (i, (ty, body)) in all_module_functions
                .into_iter()
                .zip(all_function_bodies)
                .enumerate()
            {
                if !layout.is_defined_function_live(i) {
                    continue;
                }
                let body_start = body.code_offset;
                let body_end = body_start + body.bytes.len() as u32;
                code_relocations.extend_from_slice(relocs_in_offset_range(
                    &code_relocations_all,
                    body_start,
                    body_end,
                ));
                module_functions.push(ty);
                function_bodies.push(body);
            }
            sort_relocations_by_offset(&mut code_relocations);
            (module_functions, function_bodies, code_relocations)
        };

        let globals = if keep_all_globals {
            all_globals
        } else {
            all_globals
                .into_iter()
                .enumerate()
                .filter_map(|(i, global)| layout.is_defined_global_live(i).then_some(global))
                .collect()
        };

        let (data_segments, data_segment_original_indices, data_relocations) =
            if keep_all_data_segments {
                let n = all_data_segments.len();
                let original_indices = (0..n as u32).collect();
                (all_data_segments, original_indices, data_relocations_all)
            } else {
                let mut data_segments = Vec::new();
                let mut data_segment_original_indices = Vec::new();
                let mut data_relocations = Vec::new();
                for (i, segment) in all_data_segments.into_iter().enumerate() {
                    if !layout.is_data_segment_live(i) {
                        continue;
                    }
                    let (start, end) = data_segment_span(&segment)?;
                    data_relocations.extend_from_slice(relocs_in_offset_range(
                        &data_relocations_all,
                        start,
                        end,
                    ));
                    data_segment_original_indices
                        .push(u32::try_from(i).context("too many data segments")?);
                    data_segments.push(segment);
                }
                sort_relocations_by_offset(&mut data_relocations);
                (
                    data_segments,
                    data_segment_original_indices,
                    data_relocations,
                )
            };

        let mut exports = Vec::new();
        if let Some(export_section) = file.export_section_reader()? {
            for export in export_section {
                let export = export?;
                exports.push(OutputExport {
                    name: export.name,
                    kind: export.kind,
                    index: export.index,
                });
            }
        }

        Ok(Self {
            data: file.data,
            types,
            function_imports,
            global_imports,
            tag_imports,
            live_function_imports,
            live_global_imports,
            memory_imports,
            table_imports,
            module_functions,
            globals,
            tags,
            exports,
            function_bodies,
            memories,
            unsupported_output,
            code_relocations,
            data_segments,
            data_segment_original_indices,
            segment_infos: file.segment_infos.as_slice(),
            data_relocations,
            symbols: file.symbols.as_slice(),
            tag_symbol_indices: file
                .symbols
                .iter()
                .enumerate()
                .filter_map(|(index, sym)| {
                    (sym.kind == object::wasm::SYM_TYPE_EVENT).then_some(index)
                })
                .collect(),
            init_funcs: file.init_funcs.as_slice(),
            target_features: file.target_features.as_slice(),
            symbol_id_range,
            file_id,
            defined_function_live_ordinal,
            defined_global_live_ordinal,
            debug_sections: file.debug_sections().collect(),
        })
    }

    fn build_object_index_map(
        &self,
        object_index: usize,
        index_bases: WasmObjectIndexBases,
        resolutions: &ObjectImportResolutions,
        all_index_bases: &[WasmObjectIndexBases],
        indices: &LinkerDefinedIndices,
        shared_imports: &SharedUnresolvedImports<'data>,
        type_indices: &[u32],
    ) -> Result<WasmObjectIndexMap> {
        ensure!(
            resolutions.function_resolutions.len() == self.function_imports.len(),
            "Wasm function import resolution count mismatch"
        );
        ensure!(
            resolutions.global_resolutions.len() == self.global_imports.len(),
            "Wasm global import resolution count mismatch"
        );
        ensure!(
            type_indices.len() == self.types.len(),
            "Wasm type index map length {} does not match type section length {}",
            type_indices.len(),
            self.types.len()
        );

        let mut index_map = WasmObjectIndexMap {
            type_indices: type_indices.to_vec(),
            function_indices: Vec::with_capacity(
                self.function_imports.len() + self.defined_function_live_ordinal.len(),
            ),
            global_indices: Vec::with_capacity(
                self.global_imports.len() + self.defined_global_live_ordinal.len(),
            ),
            tag_indices: Vec::new(),
            memory_indices: Vec::with_capacity(self.memory_imports.len() + self.memories.len()),
            table_indices: vec![0; self.table_imports.len()],
            data_addresses: Vec::new(),
            got_mem_globals: Vec::new(),
            got_func_globals: Vec::new(),
            function_symbol_redirects: Vec::new(),
        };

        for (i, resolution) in resolutions.function_resolutions.iter().enumerate() {
            if !self.live_function_imports.get(i).copied().unwrap_or(false) {
                index_map.function_indices.push(WASM_DEAD_INDEX);
                continue;
            }
            match *resolution {
                ImportResolution::Unresolved => {
                    let output_function_index = shared_imports
                        .function_index(object_index, i)
                        .with_context(|| {
                            format!(
                                "missing shared function import index for object {object_index} \
                                 import {i}"
                            )
                        })?;
                    index_map.function_indices.push(output_function_index);
                }
                ImportResolution::LinkerDefined(known) => {
                    let index = indices
                        .function_index(known)
                        .with_context(|| format!("missing reserved Wasm function for {known:?}"))?;
                    index_map.function_indices.push(index);
                }
                ImportResolution::WeakUndefStub { stub_index } => {
                    let index = indices
                        .weak_undef_stubs
                        .get(stub_index as usize)
                        .map(|s| s.function_index)
                        .with_context(|| {
                            format!("Wasm weak-undef stub index {stub_index} out of range")
                        })?;
                    index_map.function_indices.push(index);
                }
                ImportResolution::ResolvedFunction {
                    object_index: def_object_index,
                    local_defined_index,
                } => {
                    ensure!(
                        def_object_index < all_index_bases.len(),
                        "Wasm function import resolution references object index \
                         {def_object_index} out of range"
                    );
                    ensure!(
                        local_defined_index != WASM_DEAD_INDEX,
                        "Wasm function import resolved to a GC'd definition"
                    );
                    let target_bases = &all_index_bases[def_object_index];
                    let output_function_index = target_bases
                        .defined_function_base
                        .checked_add(local_defined_index)
                        .context("Wasm function index overflow")?;
                    index_map.function_indices.push(output_function_index);
                }
                ImportResolution::ResolvedGlobal { .. }
                | ImportResolution::DirectGlobal { .. }
                | ImportResolution::GotMemSlot(_)
                | ImportResolution::GotFuncSlot(_) => {
                    bail!("function import resolved as global");
                }
            }
        }

        for (i, resolution) in resolutions.global_resolutions.iter().enumerate() {
            if !self.live_global_imports.get(i).copied().unwrap_or(false) {
                index_map.global_indices.push(WASM_DEAD_INDEX);
                continue;
            }
            match *resolution {
                ImportResolution::Unresolved => {
                    let output_global_index = shared_imports
                        .global_index(object_index, i)
                        .with_context(|| {
                            format!(
                                "missing shared global import index for object {object_index} \
                                 import {i}"
                            )
                        })?;
                    index_map.global_indices.push(output_global_index);
                }
                ImportResolution::LinkerDefined(known) => {
                    let index = indices
                        .global_index(known)
                        .with_context(|| format!("missing reserved Wasm global for {known:?}"))?;
                    index_map.global_indices.push(index);
                }
                ImportResolution::DirectGlobal { output_index } => {
                    index_map.global_indices.push(output_index);
                }
                ImportResolution::GotMemSlot(_) => {
                    bail!("GOT.mem slot was not converted to a module global index");
                }
                ImportResolution::GotFuncSlot(_) => {
                    bail!("GOT.func slot was not converted to a module global index");
                }
                ImportResolution::ResolvedGlobal {
                    object_index,
                    local_defined_index,
                } => {
                    ensure!(
                        object_index < all_index_bases.len(),
                        "Wasm global import resolution references object index {object_index} out \
                         of range"
                    );
                    ensure!(
                        local_defined_index != WASM_DEAD_INDEX,
                        "Wasm global import resolved to a GC'd definition"
                    );
                    let target_bases = &all_index_bases[object_index];
                    let output_global_index = target_bases
                        .defined_global_base
                        .checked_add(local_defined_index)
                        .context("Wasm global index overflow")?;
                    index_map.global_indices.push(output_global_index);
                }
                ImportResolution::ResolvedFunction { .. }
                | ImportResolution::WeakUndefStub { .. } => {
                    bail!("global import resolved as function");
                }
            }
        }

        // Full function index space: imports (above) + original defined ordinals.
        let push_defined =
            |ordinals: &[u32], base: u32, overflow: &'static str, dst: &mut Vec<u32>| -> Result {
                for &dense_or_dead in ordinals {
                    let output_index = if dense_or_dead == WASM_DEAD_INDEX {
                        WASM_DEAD_INDEX
                    } else {
                        base.checked_add(dense_or_dead).context(overflow)?
                    };
                    dst.push(output_index);
                }
                Ok(())
            };
        push_defined(
            &self.defined_function_live_ordinal,
            index_bases.defined_function_base,
            "Wasm function index overflow",
            &mut index_map.function_indices,
        )?;
        push_defined(
            &self.defined_global_live_ordinal,
            index_bases.defined_global_base,
            "Wasm global index overflow",
            &mut index_map.global_indices,
        )?;

        // Imported and defined memories are merged into a single output memory.
        let memory_slot_count = self.memory_imports.len() + self.memories.len();
        index_map.memory_indices = vec![0; memory_slot_count];

        Ok(index_map)
    }

    fn remapped_exports(&self, index_map: &WasmObjectIndexMap) -> Result<Vec<OutputExport<'data>>> {
        self.exports
            .iter()
            .map(|export| {
                let index = match export.kind {
                    wasmparser::ExternalKind::Func | wasmparser::ExternalKind::FuncExact => {
                        remap_wasm_index(&index_map.function_indices, export.index, "function")?
                    }
                    wasmparser::ExternalKind::Global => {
                        remap_wasm_index(&index_map.global_indices, export.index, "global")?
                    }
                    wasmparser::ExternalKind::Memory => {
                        remap_wasm_index(&index_map.memory_indices, export.index, "memory")?
                    }
                    wasmparser::ExternalKind::Table => 0, // single output table
                    wasmparser::ExternalKind::Tag => {
                        remap_wasm_index(&index_map.tag_indices, export.index, "tag")?
                    }
                };
                Ok(OutputExport { index, ..*export })
            })
            .collect()
    }
}

/// Describes how a single import was resolved during cross-object linking.
#[derive(Debug, Clone, Copy)]
enum ImportResolution {
    /// The import was not resolved; keep it in the output import section.
    Unresolved,
    /// The import was resolved to a defined function in `object_index` at local defined-function
    /// position `local_defined_index`.
    ResolvedFunction {
        object_index: usize,
        local_defined_index: u32,
    },
    /// The import was resolved to a defined global in `object_index` at local defined-global
    /// position `local_defined_index`.
    ResolvedGlobal {
        object_index: usize,
        local_defined_index: u32,
    },
    /// Resolved to a linker-synthesized function or global.
    LinkerDefined(WasmLinkerSymbol),
    /// Undefined weak function absorbed into a shared `unreachable` stub.
    WeakUndefStub { stub_index: u32 },
    /// Fixed module global index (GOT.mem / GOT.func entry).
    DirectGlobal { output_index: u32 },
    /// GOT.mem slot pending final module global index.
    GotMemSlot(usize),
    /// GOT.func slot pending final module global index.
    GotFuncSlot(usize),
}

#[derive(Debug, Default)]
struct ObjectImportResolutions {
    function_resolutions: Vec<ImportResolution>,
    global_resolutions: Vec<ImportResolution>,
}

#[derive(Debug, Clone)]
struct SharedFunctionImport<'data> {
    module: &'data str,
    name: &'data str,
    first_object: usize,
    local_type_index: u32,
}

#[derive(Debug, Clone)]
struct SharedGlobalImport<'data> {
    module: &'data str,
    name: &'data str,
    ty: GlobalType,
}

/// Unresolved host imports coalesced by `(module, name)` across objects.
#[derive(Debug, Default)]
struct SharedUnresolvedImports<'data> {
    functions: Vec<SharedFunctionImport<'data>>,
    globals: Vec<SharedGlobalImport<'data>>,
    function_indices: Vec<Vec<Option<u32>>>,
    global_indices: Vec<Vec<Option<u32>>>,
}

impl<'data> SharedUnresolvedImports<'data> {
    fn function_count(&self) -> u32 {
        self.functions.len() as u32
    }

    fn global_count(&self) -> u32 {
        self.globals.len() as u32
    }

    fn function_index(&self, object_index: usize, local_import: usize) -> Option<u32> {
        self.function_indices
            .get(object_index)?
            .get(local_import)
            .copied()
            .flatten()
    }

    fn global_index(&self, object_index: usize, local_import: usize) -> Option<u32> {
        self.global_indices
            .get(object_index)?
            .get(local_import)
            .copied()
            .flatten()
    }

    fn to_output_imports(
        &self,
        object_type_indices: &[Vec<u32>],
    ) -> Result<Vec<OutputImport<'data>>> {
        let mut imports = Vec::with_capacity(self.functions.len() + self.globals.len());
        for imp in &self.functions {
            let type_indices = object_type_indices
                .get(imp.first_object)
                .context("Wasm shared import object index out of range")?;
            let type_index = remap_wasm_index(type_indices, imp.local_type_index, "type")?;
            imports.push(OutputImport {
                module: imp.module,
                name: imp.name,
                entity: OutputImportEntity::Function { type_index },
            });
        }
        for imp in &self.globals {
            imports.push(OutputImport {
                module: imp.module,
                name: imp.name,
                entity: OutputImportEntity::Global(imp.ty),
            });
        }
        Ok(imports)
    }
}

fn report_disallowed_unresolved_imports<'data>(
    inputs: &[WasmObjectLayoutInput<'data>],
    resolutions: &[ObjectImportResolutions],
    symbol_db: &SymbolDb<'data, Wasm>,
) -> Result {
    if symbol_db.args.allow_undefined {
        return Ok(());
    }

    let mut errors: Vec<String> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();

    for (input, res) in inputs.iter().zip(resolutions.iter()) {
        let file_display = symbol_db.file(input.file_id).to_string();
        for (sym_offset, sym) in input.symbols.iter().enumerate() {
            if !sym.is_undefined() || sym.is_weak() || sym.is_explicit_name() {
                continue;
            }

            let is_unresolved = match sym.kind {
                object::wasm::SYM_TYPE_FUNCTION if symbol_db.args.import_undefined => false,
                object::wasm::SYM_TYPE_FUNCTION => {
                    let idx = sym.index as usize;
                    input
                        .live_function_imports
                        .get(idx)
                        .copied()
                        .unwrap_or(false)
                        && res
                            .function_resolutions
                            .get(idx)
                            .is_some_and(|r| matches!(r, ImportResolution::Unresolved))
                }
                object::wasm::SYM_TYPE_GLOBAL => {
                    let idx = sym.index as usize;
                    input.live_global_imports.get(idx).copied().unwrap_or(false)
                        && res
                            .global_resolutions
                            .get(idx)
                            .is_some_and(|r| matches!(r, ImportResolution::Unresolved))
                }
                _ => false,
            };
            if !is_unresolved {
                continue;
            }
            let Some(name) = wasm_symbol_name_str(input.data, sym) else {
                bail!(
                    "{file_display}: undefined symbol with no name (linking symbol index {sym_offset})"
                );
            };
            if !seen.insert((file_display.clone(), name.to_owned())) {
                continue;
            }
            let name = demangle_symbol_name(name, symbol_db.args.common().demangle);
            errors.push(format!("{file_display}: undefined symbol: {name}"));
        }
    }

    if errors.is_empty() {
        return Ok(());
    }
    bail!("{}", errors.join("\n"));
}

fn collect_shared_unresolved_imports<'data>(
    inputs: &[WasmObjectLayoutInput<'data>],
    resolutions: &[ObjectImportResolutions],
) -> Result<SharedUnresolvedImports<'data>> {
    timing_phase!("Collect shared unresolved Wasm imports");

    let mut functions: Vec<SharedFunctionImport<'data>> = Vec::new();
    let mut globals: Vec<SharedGlobalImport<'data>> = Vec::new();
    let mut func_key_to_idx: HashMap<(&str, &str), u32> = HashMap::new();
    let mut global_key_to_idx: HashMap<(&str, &str), u32> = HashMap::new();
    let mut function_indices = Vec::with_capacity(inputs.len());
    let mut global_indices = Vec::with_capacity(inputs.len());

    for (obj_idx, (input, res)) in inputs.iter().zip(resolutions.iter()).enumerate() {
        let mut func_map = vec![None; input.function_imports.len()];
        for (i, import) in input.function_imports.iter().enumerate() {
            if !input.live_function_imports.get(i).copied().unwrap_or(false) {
                continue;
            }
            if !matches!(
                res.function_resolutions.get(i),
                Some(ImportResolution::Unresolved)
            ) {
                continue;
            }
            let local_type_index = import.type_index;
            ensure!(
                (local_type_index as usize) < input.types.len(),
                "Wasm type index {local_type_index} out of range for import `{}`.`{}`",
                import.module,
                import.name
            );
            let key = (import.module, import.name);
            let shared_idx = if let Some(&idx) = func_key_to_idx.get(&key) {
                let existing = &functions[idx as usize];
                let existing_ty =
                    &inputs[existing.first_object].types[existing.local_type_index as usize];
                let this_ty = &input.types[local_type_index as usize];
                ensure!(
                    existing_ty == this_ty,
                    "conflicting types for import `{}`.`{}`",
                    import.module,
                    import.name
                );
                idx
            } else {
                let idx =
                    u32::try_from(functions.len()).context("too many Wasm function imports")?;
                functions.push(SharedFunctionImport {
                    module: import.module,
                    name: import.name,
                    first_object: obj_idx,
                    local_type_index,
                });
                func_key_to_idx.insert(key, idx);
                idx
            };
            func_map[i] = Some(shared_idx);
        }
        function_indices.push(func_map);

        let mut global_map = vec![None; input.global_imports.len()];
        for (i, import) in input.global_imports.iter().enumerate() {
            if !input.live_global_imports.get(i).copied().unwrap_or(false) {
                continue;
            }
            if !matches!(
                res.global_resolutions.get(i),
                Some(ImportResolution::Unresolved)
            ) {
                continue;
            }
            let key = (import.module, import.name);
            let shared_idx = if let Some(&idx) = global_key_to_idx.get(&key) {
                let existing = &globals[idx as usize];
                ensure!(
                    existing.ty == import.ty,
                    "conflicting types for import `{}`.`{}`",
                    import.module,
                    import.name
                );
                idx
            } else {
                let idx = u32::try_from(globals.len()).context("too many Wasm global imports")?;
                globals.push(SharedGlobalImport {
                    module: import.module,
                    name: import.name,
                    ty: import.ty,
                });
                global_key_to_idx.insert(key, idx);
                idx
            };
            global_map[i] = Some(shared_idx);
        }
        global_indices.push(global_map);
    }

    Ok(SharedUnresolvedImports {
        functions,
        globals,
        function_indices,
        global_indices,
    })
}

fn local_defined_function_index(
    input: &WasmObjectLayoutInput<'_>,
    sym: &WasmSymbol,
) -> Result<u32> {
    let original = sym.index - input.function_imports.len() as u32;
    let dense = input
        .defined_function_live_ordinal
        .get(original as usize)
        .copied()
        .unwrap_or(WASM_DEAD_INDEX);
    ensure!(
        dense != WASM_DEAD_INDEX,
        "reference to GC'd Wasm defined function {original}"
    );
    Ok(dense)
}

fn local_defined_global_index(input: &WasmObjectLayoutInput<'_>, sym: &WasmSymbol) -> Result<u32> {
    let original = sym.index - input.global_imports.len() as u32;
    let dense = input
        .defined_global_live_ordinal
        .get(original as usize)
        .copied()
        .unwrap_or(WASM_DEAD_INDEX);
    ensure!(
        dense != WASM_DEAD_INDEX,
        "reference to GC'd Wasm defined global {original}"
    );
    Ok(dense)
}

/// Resolve cross-object imports. For each object's undefined function/global symbol, checks whether
/// `SymbolDb::definition()` points to a defined symbol. Resolutions are keyed by import ordinal
/// (`sym.index`), not symbol-table order.
fn resolve_cross_object_imports<'data>(
    inputs: &[WasmObjectLayoutInput<'data>],
    symbol_db: &crate::symbol_db::SymbolDb<'data, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
) -> Result<Vec<ObjectImportResolutions>> {
    timing_phase!("Resolve Wasm cross-object imports");

    inputs
        .par_iter()
        .map(|input| {
            verbose_timing_phase!("Resolve Wasm object imports");
            let function_resolutions = resolve_import_symbols(
                input.function_imports.len(),
                object::wasm::SYM_TYPE_FUNCTION,
                input,
                inputs,
                symbol_db,
                file_id_to_index,
            )?;
            let global_resolutions = resolve_import_symbols(
                input.global_imports.len(),
                object::wasm::SYM_TYPE_GLOBAL,
                input,
                inputs,
                symbol_db,
                file_id_to_index,
            )?;
            Ok(ObjectImportResolutions {
                function_resolutions,
                global_resolutions,
            })
        })
        .collect()
}

fn resolve_import_symbols<'data>(
    import_count: usize,
    kind: object::wasm::SymbolKind,
    input: &WasmObjectLayoutInput<'data>,
    all_inputs: &[WasmObjectLayoutInput<'data>],
    symbol_db: &crate::symbol_db::SymbolDb<'data, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
) -> Result<Vec<ImportResolution>> {
    ensure!(u32::try_from(import_count).is_ok(), "too many Wasm imports");
    let mut resolutions = vec![ImportResolution::Unresolved; import_count];

    let live_imports = match kind {
        object::wasm::SYM_TYPE_FUNCTION => input.live_function_imports.as_slice(),
        object::wasm::SYM_TYPE_GLOBAL => input.live_global_imports.as_slice(),
        _ => &[],
    };

    for (sym_offset, sym) in input.symbols.iter().enumerate() {
        if !sym.is_undefined() || sym.kind != kind {
            continue;
        }
        let import_idx = sym.index as usize;
        if import_idx >= import_count {
            continue;
        }
        // Dead import slots are not emitted.
        if !live_imports.get(import_idx).copied().unwrap_or(false) {
            continue;
        }
        let resolution = resolve_one_import(
            sym_offset,
            kind,
            input,
            all_inputs,
            symbol_db,
            file_id_to_index,
        )?;
        if matches!(resolutions[import_idx], ImportResolution::Unresolved)
            && !matches!(resolution, ImportResolution::Unresolved)
        {
            resolutions[import_idx] = resolution;
        }
    }

    let import_names: Vec<&str> = match kind {
        object::wasm::SYM_TYPE_FUNCTION => input.function_imports.iter().map(|i| i.name).collect(),
        object::wasm::SYM_TYPE_GLOBAL => input.global_imports.iter().map(|i| i.name).collect(),
        _ => Vec::new(),
    };
    for (import_idx, name) in import_names.iter().enumerate() {
        if !live_imports.get(import_idx).copied().unwrap_or(false) {
            continue;
        }
        if !matches!(resolutions[import_idx], ImportResolution::Unresolved) {
            continue;
        }
        if let Some(resolution) = linker_defined_import_resolution(name, kind, symbol_db) {
            resolutions[import_idx] = resolution;
        }
    }

    Ok(resolutions)
}

/// Try to resolve a single undefined import symbol.
fn resolve_one_import<'data>(
    sym_offset: usize,
    expected_kind: object::wasm::SymbolKind,
    input: &WasmObjectLayoutInput<'data>,
    all_inputs: &[WasmObjectLayoutInput<'data>],
    symbol_db: &crate::symbol_db::SymbolDb<'data, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
) -> Result<ImportResolution> {
    let symbol_id = input.symbol_id_range.offset_to_id(sym_offset);
    let def_id = symbol_db.definition(symbol_id);
    if def_id == symbol_id {
        return Ok(ImportResolution::Unresolved);
    }
    let def_file_id = symbol_db.file_id_for_symbol(def_id);

    if def_file_id == PRELUDE_FILE_ID {
        return Ok(
            linker_defined_from_prelude_def(def_id, expected_kind, symbol_db)
                .unwrap_or(ImportResolution::Unresolved),
        );
    }

    let Some(&def_obj_idx) = file_id_to_index.get(&def_file_id) else {
        return Ok(ImportResolution::Unresolved);
    };
    let def_input = &all_inputs[def_obj_idx];
    let def_sym = &def_input.symbols[def_input.symbol_id_range.id_to_offset(def_id)];
    if def_sym.is_undefined() || def_sym.kind != expected_kind {
        return Ok(ImportResolution::Unresolved);
    }
    match expected_kind {
        object::wasm::SYM_TYPE_FUNCTION => {
            ensure!(
                def_sym.index >= def_input.function_imports.len() as u32,
                "defined Wasm function symbol index {} is within import range",
                def_sym.index
            );
            Ok(ImportResolution::ResolvedFunction {
                object_index: def_obj_idx,
                local_defined_index: local_defined_function_index(def_input, def_sym)?,
            })
        }
        object::wasm::SYM_TYPE_GLOBAL => {
            ensure!(
                def_sym.index >= def_input.global_imports.len() as u32,
                "defined Wasm global symbol index {} is within import range",
                def_sym.index
            );
            Ok(ImportResolution::ResolvedGlobal {
                object_index: def_obj_idx,
                local_defined_index: local_defined_global_index(def_input, def_sym)?,
            })
        }
        _ => Ok(ImportResolution::Unresolved),
    }
}

fn linker_defined_from_prelude_def(
    def_id: crate::symbol_db::SymbolId,
    expected_kind: object::wasm::SymbolKind,
    symbol_db: &SymbolDb<'_, Wasm>,
) -> Option<ImportResolution> {
    let def_info = symbol_db.prelude_symbol_def(def_id)?;
    let crate::parsing::SymbolPlacement::PlatformSpecific(known) = &def_info.placement else {
        return None;
    };
    known
        .matches_import_kind(expected_kind)
        .then_some(ImportResolution::LinkerDefined(*known))
}

/// Resolve an import name to a prelude platform-specific definition, if present in `SymbolDb`.
fn linker_defined_import_resolution(
    import_name: &str,
    expected_kind: object::wasm::SymbolKind,
    symbol_db: &SymbolDb<'_, Wasm>,
) -> Option<ImportResolution> {
    let symbol_id =
        symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(import_name.as_bytes()))?;
    let def_id = symbol_db.definition(symbol_id);
    linker_defined_from_prelude_def(def_id, expected_kind, symbol_db)
}

#[derive(Debug, Clone, Copy, Default)]
struct LinkerImportAbsorption {
    needs_memory_base: bool,
    needs_table_base: bool,
    needs_tls_base: bool,
    needs_tls_size: bool,
    needs_tls_align: bool,
    needs_init_tls: bool,
    needs_ctors: bool,
}

impl LinkerImportAbsorption {
    fn need(&mut self, known: WasmLinkerSymbol) {
        match known {
            WasmLinkerSymbol::CallCtors => self.needs_ctors = true,
            WasmLinkerSymbol::MemoryBase => self.needs_memory_base = true,
            WasmLinkerSymbol::TableBase => self.needs_table_base = true,
            // Single-thread `__tls_base` is immutable. Shared-memory TLS forces the mutable base
            // plus `__tls_size`, `__tls_align`, and `__wasm_init_tls`.
            WasmLinkerSymbol::TlsBase => self.needs_tls_base = true,
            WasmLinkerSymbol::TlsSize => self.needs_tls_size = true,
            WasmLinkerSymbol::TlsAlign => self.needs_tls_align = true,
            WasmLinkerSymbol::InitTls => self.needs_init_tls = true,
            _ => {}
        }
    }

    fn from_resolutions(
        resolutions: &ObjectImportResolutions,
        live_function_imports: &[bool],
        live_global_imports: &[bool],
    ) -> Self {
        let mut absorption = Self::default();
        for (i, resolution) in resolutions.function_resolutions.iter().enumerate() {
            if !live_function_imports.get(i).copied().unwrap_or(false) {
                continue;
            }
            if let ImportResolution::LinkerDefined(known) = *resolution {
                absorption.need(known);
            }
        }
        for (i, resolution) in resolutions.global_resolutions.iter().enumerate() {
            if !live_global_imports.get(i).copied().unwrap_or(false) {
                continue;
            }
            if let ImportResolution::LinkerDefined(known) = *resolution {
                absorption.need(known);
            }
        }
        absorption
    }
}

/// Synthetic function produced for an unresolved weak function import.
#[derive(Debug, Clone)]
struct WeakUndefFunctionStub {
    ty: wasmparser::FuncType,
    function_index: u32,
}

/// Reserved Wasm index-space slots for linker-defined globals/functions.
#[derive(Debug, Clone, Default)]
struct LinkerDefinedIndices {
    memory_base_global: Option<u32>,
    table_base_global: Option<u32>,
    stack_pointer_global: Option<u32>,
    tls_base_global: Option<u32>,
    tls_size_global: Option<u32>,
    tls_align_global: Option<u32>,
    /// Index of `__stack_pointer` among the defined globals prepended by
    /// `emit_reserved_linker_definitions` (not the Wasm module global index).
    stack_pointer_defined_slot: Option<u32>,
    call_ctors_func: Option<u32>,
    init_tls_func: Option<u32>,
    init_memory_func: Option<u32>,
    shared_memory_tls: bool,
    weak_undef_stubs: Vec<WeakUndefFunctionStub>,
    /// Linker-defined globals including GOT.mem.
    num_defined_globals: u32,
    num_defined_functions: u32,
    /// Unresolved host global imports.
    global_import_count: u32,
    /// First module global index for GOT.mem entries.
    got_mem_global_base: Option<u32>,
    got_mem_count: u32,
    /// First module global index for GOT.func entries.
    got_func_global_base: Option<u32>,
    got_func_count: u32,
    /// First module global index for `--export-dynamic` data address globals.
    dynamic_data_global_base: Option<u32>,
    dynamic_data_count: u32,
    /// First module global index for `--export` data address globals.
    force_data_global_base: Option<u32>,
    force_data_count: u32,
    data_address_globals: Vec<(WasmLinkerSymbol, u32)>,
    // Linker symbols named by `--export` / `--export-if-defined`.
    requested_exports: Vec<WasmLinkerSymbol>,
    // `i32.const` for `__memory_base` when `memory_base_global` is set.
    memory_base_init: u32,
}

/// Where a GOT.mem slot's final linear-memory address comes from.
#[derive(Debug, Clone, Copy)]
enum GotMemDef {
    Object {
        object_index: usize,
        symbol_offset: usize,
    },
    LinkerDefined(WasmLinkerSymbol),
}

#[derive(Debug, Clone, Copy)]
struct GotMemEntry {
    def_symbol_id: SymbolId,
    def: GotMemDef,
}

#[derive(Debug, Clone, Copy)]
struct GotFuncEntry {
    def_symbol_id: SymbolId,
    object_index: usize,
    symbol_offset: usize,
}

#[derive(Debug, Default)]
struct GotSlots<E> {
    entries: Vec<E>,
    per_object_global_indices: Vec<Vec<Option<u32>>>,
}

impl<E> GotSlots<E> {
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn len(&self) -> u32 {
        self.entries.len() as u32
    }
}

type GotMem = GotSlots<GotMemEntry>;
type GotFunc = GotSlots<GotFuncEntry>;

fn layout_file_id_to_index(
    layout_inputs: &[WasmObjectLayoutInput<'_>],
) -> HashMap<crate::input_data::FileId, usize> {
    layout_inputs
        .iter()
        .enumerate()
        .map(|(i, input)| (input.file_id, i))
        .collect()
}

/// Per-object map of linking symbol index to provisional GOT slot.
type GotSlotMap = Vec<Vec<Option<usize>>>;

struct LayoutRelocScan {
    got_mem: GotMem,
    got_func: GotFunc,
    per_object_got_mem_slots: GotSlotMap,
    per_object_got_func_slots: GotSlotMap,
    needs_memory_base: bool,
    needs_table_base: bool,
    needs_table: bool,
    table_index_symbol_indices: Vec<Vec<usize>>,
}

/// Scan relocations, absorb GOT.mem / GOT.func / weak-undef imports, and reserve indices.
fn setup_got_mem_and_indices<'data>(
    layout_inputs: &[WasmObjectLayoutInput<'data>],
    resolutions: &mut [ObjectImportResolutions],
    symbol_db: &SymbolDb<'data, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
    has_init_funcs: bool,
    dynamic_data_count: u32,
    force_data_count: u32,
) -> Result<(
    LinkerDefinedIndices,
    LayoutRelocScan,
    SharedUnresolvedImports<'data>,
)> {
    timing_phase!("Setup Wasm GOT and indices");

    let mut scan = scan_layout_relocations(layout_inputs, symbol_db, file_id_to_index)?;

    let weak_undef_stubs = {
        timing_phase!("Absorb Wasm GOT and weak-undef imports");
        absorb_got_imports(
            &scan.got_mem,
            "GOT.mem",
            |e| e.def_symbol_id,
            ImportResolution::GotMemSlot,
            layout_inputs,
            resolutions,
            symbol_db,
        )?;
        let weak_undef_stubs = absorb_weak_undef_function_imports(layout_inputs, resolutions)?;
        absorb_got_imports(
            &scan.got_func,
            "GOT.func",
            |e| e.def_symbol_id,
            ImportResolution::GotFuncSlot,
            layout_inputs,
            resolutions,
            symbol_db,
        )?;
        weak_undef_stubs
    };
    report_disallowed_unresolved_imports(layout_inputs, resolutions, symbol_db)?;
    let shared_imports = collect_shared_unresolved_imports(layout_inputs, resolutions)?;

    let indices =
        {
            timing_phase!("Reserve linker-defined Wasm indices");
            let has_tls = layout_inputs.iter().any(input_has_tls_segments);
            let indices = LinkerDefinedIndices::compute(
                layout_inputs,
                resolutions,
                shared_imports.function_count(),
                shared_imports.global_count(),
                weak_undef_stubs,
                &LinkerDefinedIndexRequest {
                    has_init_funcs,
                    export_symbols: requested_linker_export_symbols(symbol_db.args),
                    // Executables always get a defined linear memory.
                    has_memory: true,
                    got_mem_count: scan.got_mem.len(),
                    got_func_count: scan.got_func.len(),
                    dynamic_data_count,
                    force_data_count,
                    needs_memory_base: scan.needs_memory_base,
                    needs_table_base: scan.needs_table_base,
                    shared_memory: symbol_db.args.shared_memory,
                    has_tls,
                    needs_init_memory: symbol_db.args.shared_memory
                        && (has_tls || layout_inputs.iter().any(input_has_shared_init_segment)),
                },
            )?;

            if !scan.got_mem.is_empty() {
                let first_got = indices
                    .got_mem_global_base
                    .context("GOT.mem entries present but no global base reserved")?;
                scan.got_mem.per_object_global_indices =
                    assign_got_slot_global_indices(&scan.per_object_got_mem_slots, first_got)?;
                finalize_got_import_resolutions(resolutions, first_got, |resolution| {
                    match resolution {
                        ImportResolution::GotMemSlot(slot) => Some(slot),
                        _ => None,
                    }
                })?;
            }

            if !scan.got_func.is_empty() {
                let first_got = indices
                    .got_func_global_base
                    .context("GOT.func entries present but no global base reserved")?;
                scan.got_func.per_object_global_indices =
                    assign_got_slot_global_indices(&scan.per_object_got_func_slots, first_got)?;
                finalize_got_import_resolutions(resolutions, first_got, |resolution| {
                    match resolution {
                        ImportResolution::GotFuncSlot(slot) => Some(slot),
                        _ => None,
                    }
                })?;
            }

            indices
        };

    Ok((indices, scan, shared_imports))
}

/// True when every undefined Func symbol for that ordinal is weak.
fn pure_weak_function_import_flags(input: &WasmObjectLayoutInput<'_>) -> Vec<bool> {
    let n = input.function_imports.len();
    let mut saw_weak = vec![false; n];
    let mut saw_non_weak = vec![false; n];
    for sym in input.symbols {
        if sym.kind != object::wasm::SYM_TYPE_FUNCTION || !sym.is_undefined() {
            continue;
        }
        let idx = sym.index as usize;
        if idx >= n {
            continue;
        }
        if sym.is_weak() {
            saw_weak[idx] = true;
        } else {
            saw_non_weak[idx] = true;
        }
    }
    saw_weak
        .into_iter()
        .zip(saw_non_weak)
        .map(|(weak, non_weak)| weak && !non_weak)
        .collect()
}

/// Absorb pure undefined-weak function imports into shared `unreachable` stubs.
fn absorb_weak_undef_function_imports<'data>(
    inputs: &[WasmObjectLayoutInput<'data>],
    resolutions: &mut [ObjectImportResolutions],
) -> Result<Vec<WeakUndefFunctionStub>> {
    let pure_weak_flags: Vec<Vec<bool>> =
        inputs.iter().map(pure_weak_function_import_flags).collect();

    let mut non_weak_names = HashSet::new();
    for (input, (res, flags)) in inputs
        .iter()
        .zip(resolutions.iter().zip(pure_weak_flags.iter()))
    {
        for (i, import) in input.function_imports.iter().enumerate() {
            if !input.live_function_imports.get(i).copied().unwrap_or(false) {
                continue;
            }
            if !matches!(
                res.function_resolutions.get(i),
                Some(ImportResolution::Unresolved)
            ) {
                continue;
            }
            if !flags.get(i).copied().unwrap_or(false) {
                non_weak_names.insert(import.name);
            }
        }
    }

    let mut stubs: Vec<WeakUndefFunctionStub> = Vec::new();
    let mut name_to_stub: HashMap<&str, u32> = HashMap::new();

    for (input, (res, flags)) in inputs
        .iter()
        .zip(resolutions.iter_mut().zip(pure_weak_flags.iter()))
    {
        for (i, import) in input.function_imports.iter().enumerate() {
            if !input.live_function_imports.get(i).copied().unwrap_or(false) {
                continue;
            }
            if !matches!(
                res.function_resolutions.get(i),
                Some(ImportResolution::Unresolved)
            ) {
                continue;
            }
            if !flags.get(i).copied().unwrap_or(false) {
                continue;
            }
            if non_weak_names.contains(import.name) {
                continue;
            }
            let ty = input
                .types
                .get(import.type_index as usize)
                .with_context(|| {
                    format!(
                        "Wasm type index {} out of range for weak import `{}`",
                        import.type_index, import.name
                    )
                })?
                .clone();
            let stub_index = if let Some(&idx) = name_to_stub.get(import.name) {
                ensure!(
                    stubs[idx as usize].ty == ty,
                    "conflicting types for undefined weak function `{}`",
                    import.name
                );
                idx
            } else {
                let idx = u32::try_from(stubs.len()).context("too many Wasm weak-undef stubs")?;
                name_to_stub.insert(import.name, idx);
                stubs.push(WeakUndefFunctionStub {
                    ty,
                    function_index: 0,
                });
                idx
            };
            res.function_resolutions[i] = ImportResolution::WeakUndefStub { stub_index };
        }
    }

    Ok(stubs)
}

fn resolve_got_mem_def(
    def_id: SymbolId,
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    symbol_db: &SymbolDb<'_, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
) -> Result<GotMemDef> {
    let def_file_id = symbol_db.file_id_for_symbol(def_id);
    if let Some(&def_obj_idx) = file_id_to_index.get(&def_file_id) {
        let def_input = &layout_inputs[def_obj_idx];
        let def_off = def_id.to_offset(def_input.symbol_id_range);
        let def_ok = def_input
            .symbols
            .get(def_off)
            .is_some_and(|s| s.kind == object::wasm::SYM_TYPE_DATA);
        ensure!(
            def_ok,
            "GOT.mem for `{}` requires a data symbol in the link",
            symbol_db.symbol_name_for_display(def_id)
        );
        return Ok(GotMemDef::Object {
            object_index: def_obj_idx,
            symbol_offset: def_off,
        });
    }

    // Linker-defined data live on the prelude file, not in `layout_inputs`.
    if let Some(def_info) = symbol_db.prelude_symbol_def(def_id)
        && let crate::parsing::SymbolPlacement::PlatformSpecific(known) = def_info.placement
        && matches!(
            known,
            WasmLinkerSymbol::DataEnd
                | WasmLinkerSymbol::GlobalBase
                | WasmLinkerSymbol::HeapBase
                | WasmLinkerSymbol::HeapEnd
                | WasmLinkerSymbol::WasmFirstPageEnd
                | WasmLinkerSymbol::DsoHandle
        )
    {
        return Ok(GotMemDef::LinkerDefined(known));
    }

    bail!(
        "GOT.mem for `{}` requires a defined data symbol in the link",
        symbol_db.symbol_name_for_display(def_id)
    )
}

fn note_undefined_data_from_reloc(
    input: &WasmObjectLayoutInput<'_>,
    symbol_db: &SymbolDb<'_, Wasm>,
    reloc: &object::wasm::Relocation,
    seen: &mut HashSet<(String, String)>,
    errors: &mut Vec<(String, String)>,
) -> Result {
    if reloc.r_type == object::wasm::R_WASM_TYPE_INDEX_LEB {
        return Ok(());
    }
    let Some(sym) = input.symbols.get(reloc.r_index as usize) else {
        return Ok(());
    };
    if sym.kind != object::wasm::SYM_TYPE_DATA
        || !sym.is_undefined()
        || sym.is_weak()
        || sym.is_explicit_name()
    {
        return Ok(());
    }
    let symbol_id = input.symbol_id_range.offset_to_id(reloc.r_index as usize);
    if !symbol_db.is_undefined(symbol_db.definition(symbol_id)) {
        return Ok(());
    }

    let file_display = symbol_db.file(input.file_id).to_string();
    let Some(name) = wasm_symbol_name_str(input.data, sym) else {
        bail!(
            "{file_display}: undefined symbol with no name (linking symbol index {})",
            reloc.r_index
        );
    };
    if seen.insert((file_display.clone(), name.to_owned())) {
        errors.push((file_display, name.to_owned()));
    }
    Ok(())
}

/// Per-object scan of layout relocations.
struct ObjectRelocScan {
    got_mem_first: Vec<SymbolId>,
    got_mem_hits: Vec<(usize, SymbolId)>,
    got_func_first: Vec<(SymbolId, usize)>,
    got_func_hits: Vec<(usize, SymbolId)>,
    table_syms: Vec<usize>,
    needs_memory_base: bool,
    needs_table_base: bool,
    needs_table: bool,
    undefined_data_errors: Vec<(String, String)>,
}

fn scan_object_layout_relocations(
    input: &WasmObjectLayoutInput<'_>,
    symbol_db: &SymbolDb<'_, Wasm>,
    check_undefined_data: bool,
) -> Result<ObjectRelocScan> {
    verbose_timing_phase!("Scan Wasm object layout relocations");

    let mut got_mem_first = Vec::new();
    let mut got_mem_seen = HashSet::new();
    let mut got_mem_hits = Vec::new();
    let mut got_func_first = Vec::new();
    let mut got_func_seen = HashSet::new();
    let mut got_func_hits = Vec::new();
    let mut table_syms = Vec::new();
    let mut table_sym_seen = HashSet::new();
    let mut needs_memory_base = false;
    let mut needs_table_base = false;
    let mut needs_table = !input.table_imports.is_empty();
    let mut undefined_data_errors = Vec::new();
    let mut seen_undefined_data = HashSet::new();

    for reloc in input
        .code_relocations
        .iter()
        .chain(input.data_relocations.iter())
    {
        if check_undefined_data {
            note_undefined_data_from_reloc(
                input,
                symbol_db,
                reloc,
                &mut seen_undefined_data,
                &mut undefined_data_errors,
            )?;
        }
        match reloc.r_type {
            object::wasm::R_WASM_MEMORY_ADDR_REL_SLEB => {
                needs_memory_base = true;
            }
            object::wasm::R_WASM_TABLE_NUMBER_LEB => {
                needs_table = true;
            }
            object::wasm::R_WASM_TABLE_INDEX_SLEB
            | object::wasm::R_WASM_TABLE_INDEX_I32
            | object::wasm::R_WASM_TABLE_INDEX_REL_SLEB => {
                if reloc.r_type == object::wasm::R_WASM_TABLE_INDEX_REL_SLEB {
                    needs_table_base = true;
                }
                needs_table = true;
                let sym_idx = reloc.r_index as usize;
                let Some(sym) = input.symbols.get(sym_idx) else {
                    bail!(
                        "table index relocation symbol {} out of range",
                        reloc.r_index
                    );
                };
                ensure!(
                    sym.kind == object::wasm::SYM_TYPE_FUNCTION,
                    "R_WASM_TABLE_INDEX_* references non-function symbol"
                );
                if table_sym_seen.insert(sym_idx) {
                    table_syms.push(sym_idx);
                }
            }
            object::wasm::R_WASM_GLOBAL_INDEX_LEB | object::wasm::R_WASM_GLOBAL_INDEX_I32 => {
                let sym_idx = reloc.r_index as usize;
                let Some(sym) = input.symbols.get(sym_idx) else {
                    bail!(
                        "GLOBAL_INDEX relocation symbol index {} out of range",
                        reloc.r_index
                    );
                };
                match sym.kind {
                    object::wasm::SYM_TYPE_DATA => {
                        let symbol_id = input.symbol_id_range.offset_to_id(sym_idx);
                        let def_id = symbol_db.definition(symbol_id);
                        if got_mem_seen.insert(def_id) {
                            got_mem_first.push(def_id);
                        }
                        got_mem_hits.push((sym_idx, def_id));
                    }
                    object::wasm::SYM_TYPE_FUNCTION => {
                        let symbol_id = input.symbol_id_range.offset_to_id(sym_idx);
                        let def_id = symbol_db.definition(symbol_id);
                        if got_func_seen.insert(def_id) {
                            got_func_first.push((def_id, sym_idx));
                        }
                        got_func_hits.push((sym_idx, def_id));
                        // Ensure the function appears in the indirect table (null weak stubs
                        // are skipped later when assigning slots).
                        needs_table = true;
                        if table_sym_seen.insert(sym_idx) {
                            table_syms.push(sym_idx);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    Ok(ObjectRelocScan {
        got_mem_first,
        got_mem_hits,
        got_func_first,
        got_func_hits,
        table_syms,
        needs_memory_base,
        needs_table_base,
        needs_table,
        undefined_data_errors,
    })
}

fn scan_layout_relocations(
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    symbol_db: &SymbolDb<'_, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
) -> Result<LayoutRelocScan> {
    timing_phase!("Scan Wasm layout relocations");

    let check_undefined_data = !symbol_db.args.allow_undefined;
    let object_scans: Vec<Result<ObjectRelocScan>> = layout_inputs
        .par_iter()
        .map(|input| scan_object_layout_relocations(input, symbol_db, check_undefined_data))
        .collect();

    let mut mem_def_to_slot: HashMap<SymbolId, usize> = HashMap::new();
    let mut mem_entries = Vec::new();
    let mut per_object_got_mem_slots = vec![Vec::new(); layout_inputs.len()];
    let mut func_def_to_slot: HashMap<SymbolId, usize> = HashMap::new();
    let mut func_entries = Vec::new();
    let mut per_object_got_func_slots = vec![Vec::new(); layout_inputs.len()];
    let mut needs_memory_base = false;
    let mut needs_table_base = false;
    let mut needs_table = false;
    let mut table_index_symbol_indices = vec![Vec::new(); layout_inputs.len()];
    let mut undefined_data_errors: Vec<String> = Vec::new();
    let mut seen_undefined_data: HashSet<(String, String)> = HashSet::new();

    for (obj_idx, scan) in object_scans.into_iter().enumerate() {
        let scan = scan?;
        needs_memory_base |= scan.needs_memory_base;
        needs_table_base |= scan.needs_table_base;
        needs_table |= scan.needs_table;
        for key in scan.undefined_data_errors {
            if seen_undefined_data.insert(key.clone()) {
                let name = demangle_symbol_name(&key.1, symbol_db.args.common().demangle);
                undefined_data_errors.push(format!("{}: undefined symbol: {name}", key.0));
            }
        }
        table_index_symbol_indices[obj_idx] = scan.table_syms;

        for def_id in scan.got_mem_first {
            if let hashbrown::hash_map::Entry::Vacant(entry) = mem_def_to_slot.entry(def_id) {
                let def = resolve_got_mem_def(def_id, layout_inputs, symbol_db, file_id_to_index)?;
                let slot = mem_entries.len();
                entry.insert(slot);
                mem_entries.push(GotMemEntry {
                    def_symbol_id: def_id,
                    def,
                });
            }
        }
        for (def_id, symbol_offset) in scan.got_func_first {
            if let hashbrown::hash_map::Entry::Vacant(entry) = func_def_to_slot.entry(def_id) {
                let slot = func_entries.len();
                entry.insert(slot);
                func_entries.push(GotFuncEntry {
                    def_symbol_id: def_id,
                    object_index: obj_idx,
                    symbol_offset,
                });
            }
        }

        let got_mem_hits = scan
            .got_mem_hits
            .into_iter()
            .map(|(sym_idx, def_id)| (sym_idx, mem_def_to_slot[&def_id]))
            .collect();
        let got_func_hits = scan
            .got_func_hits
            .into_iter()
            .map(|(sym_idx, def_id)| (sym_idx, func_def_to_slot[&def_id]))
            .collect();
        assign_got_hits(
            &mut per_object_got_mem_slots,
            obj_idx,
            layout_inputs[obj_idx].symbols.len(),
            got_mem_hits,
        );
        assign_got_hits(
            &mut per_object_got_func_slots,
            obj_idx,
            layout_inputs[obj_idx].symbols.len(),
            got_func_hits,
        );
    }

    if !undefined_data_errors.is_empty() {
        bail!("{}", undefined_data_errors.join("\n"));
    }

    Ok(LayoutRelocScan {
        got_mem: GotMem {
            entries: mem_entries,
            per_object_global_indices: Vec::new(),
        },
        got_func: GotFunc {
            entries: func_entries,
            per_object_global_indices: Vec::new(),
        },
        per_object_got_mem_slots,
        per_object_got_func_slots,
        needs_memory_base,
        needs_table_base,
        needs_table,
        table_index_symbol_indices,
    })
}

fn assign_got_slot_global_indices(
    per_object_slots: &GotSlotMap,
    first_global_index: u32,
) -> Result<Vec<Vec<Option<u32>>>> {
    let mut per_object = Vec::with_capacity(per_object_slots.len());
    for obj_map in per_object_slots {
        if obj_map.is_empty() {
            per_object.push(Vec::new());
            continue;
        }
        let mut out = Vec::with_capacity(obj_map.len());
        for slot in obj_map {
            out.push(match slot {
                Some(s) => Some(
                    first_global_index
                        .checked_add(*s as u32)
                        .context("Wasm global index overflow")?,
                ),
                None => None,
            });
        }
        per_object.push(out);
    }
    Ok(per_object)
}

fn assign_got_hits(
    dst: &mut [Vec<Option<usize>>],
    obj_idx: usize,
    symbol_count: usize,
    hits: Vec<(usize, usize)>,
) {
    if hits.is_empty() {
        return;
    }
    let mut obj_map = vec![None; symbol_count];
    for (sym_idx, slot) in hits {
        obj_map[sym_idx] = Some(slot);
    }
    dst[obj_idx] = obj_map;
}

fn apply_got_to_index_maps<'a, E>(
    dsts: impl Iterator<Item = &'a mut Vec<Option<u32>>>,
    got: &GotSlots<E>,
) {
    if got.is_empty() {
        return;
    }
    for (dst, src) in dsts.zip(got.per_object_global_indices.iter()) {
        if !src.is_empty() {
            *dst = src.clone();
        }
    }
}

/// Map defined weak functions to the winning definition's output index.
fn fill_function_symbol_redirects(
    object_index_maps: &mut [WasmObjectIndexMap],
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    symbol_db: &SymbolDb<'_, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
) {
    for (obj_idx, input) in layout_inputs.iter().enumerate() {
        let mut redirects = vec![None; input.symbols.len()];
        for (sym_off, sym) in input.symbols.iter().enumerate() {
            if sym.kind != object::wasm::SYM_TYPE_FUNCTION || !sym.is_weak() || sym.is_undefined() {
                continue;
            }
            let local_id = input.symbol_id_range.offset_to_id(sym_off);
            let def_id = symbol_db.definition(local_id);
            if def_id == local_id {
                continue;
            }
            let Some(&def_obj_idx) = file_id_to_index.get(&symbol_db.file_id_for_symbol(def_id))
            else {
                continue;
            };
            let def_input = &layout_inputs[def_obj_idx];
            let def_sym = &def_input.symbols[def_input.symbol_id_range.id_to_offset(def_id)];
            if def_sym.kind != object::wasm::SYM_TYPE_FUNCTION || def_sym.is_undefined() {
                continue;
            }
            let Some(&out) = object_index_maps[def_obj_idx]
                .function_indices
                .get(def_sym.index as usize)
            else {
                continue;
            };
            if out != WASM_DEAD_INDEX {
                redirects[sym_off] = Some(out);
            }
        }
        object_index_maps[obj_idx].function_symbol_redirects = redirects;
    }
}

fn absorb_got_imports<E>(
    got: &GotSlots<E>,
    module: &str,
    def_symbol_id: impl Fn(&E) -> SymbolId,
    to_resolution: impl Fn(usize) -> ImportResolution,
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    resolutions: &mut [ObjectImportResolutions],
    symbol_db: &SymbolDb<'_, Wasm>,
) -> Result {
    if got.is_empty() {
        return Ok(());
    }

    let names: Vec<UnversionedSymbolName<'_>> = got
        .entries
        .iter()
        .map(|entry| {
            let id = def_symbol_id(entry);
            symbol_db.symbol_name(id).with_context(|| {
                format!(
                    "{module} entry missing symbol name for `{}`",
                    symbol_db.symbol_name_for_display(id)
                )
            })
        })
        .collect::<Result<_>>()?;

    let mut name_to_slot: HashMap<&[u8], usize> = HashMap::new();
    for (slot, name) in names.iter().enumerate() {
        name_to_slot.entry(name.bytes()).or_insert(slot);
    }

    for (input, res) in layout_inputs.iter().zip(resolutions.iter_mut()) {
        for (i, import) in input.global_imports.iter().enumerate() {
            if import.module != module {
                continue;
            }
            if !matches!(res.global_resolutions[i], ImportResolution::Unresolved) {
                continue;
            }
            let Some(&slot) = name_to_slot.get(import.name.as_bytes()) else {
                continue;
            };
            res.global_resolutions[i] = to_resolution(slot);
        }
    }
    Ok(())
}

fn finalize_got_import_resolutions(
    resolutions: &mut [ObjectImportResolutions],
    first_got: u32,
    take_slot: impl Fn(ImportResolution) -> Option<usize>,
) -> Result {
    for res in resolutions.iter_mut() {
        for resolution in &mut res.global_resolutions {
            let Some(slot) = take_slot(*resolution) else {
                continue;
            };
            let output_index = first_got
                .checked_add(slot as u32)
                .context("Wasm global index overflow")?;
            *resolution = ImportResolution::DirectGlobal { output_index };
        }
    }
    Ok(())
}

fn fill_got_mem_inits(
    layout: &mut WasmLayout<'_>,
    indices: &LinkerDefinedIndices,
    got_mem: &GotMem,
    data_start: u32,
    data_end: u32,
    stack_size: u32,
    heap_end: Option<u32>,
    stack_first: bool,
) -> Result {
    let Some(got_base) = indices.got_mem_global_base else {
        return Ok(());
    };
    let defined_slot = (got_base - indices.global_import_count) as usize;

    for (i, entry) in got_mem.entries.iter().enumerate() {
        let global_slot = defined_slot + i;
        let global = layout
            .globals
            .get_mut(global_slot)
            .with_context(|| format!("GOT.mem global slot {global_slot} out of range"))?;
        let addr = match entry.def {
            GotMemDef::Object {
                object_index,
                symbol_offset,
            } => layout.object_index_maps[object_index]
                .data_addresses
                .get(symbol_offset)
                .copied()
                .context("GOT.mem missing data address for definition")?,
            GotMemDef::LinkerDefined(known) => WasmDataAddress::Placed(
                known
                    .data_address(data_start, data_end, stack_size, heap_end, stack_first)?
                    .with_context(|| {
                        format!(
                            "GOT.mem linker-defined symbol `{}` has no data address",
                            std::str::from_utf8(known.name()).unwrap_or("?")
                        )
                    })?,
            ),
        };
        // Shared-memory TLS has no single address. `__wasm_init_tls` writes this mutable slot.
        if matches!(addr, WasmDataAddress::TlsOffset(_)) {
            global.ty.mutable = true;
            global.init_expr_body = Cow::Borrowed(ZERO_I32_INIT_EXPR);
            continue;
        }
        global.init_expr_body = Cow::Owned(encode_i32_const_u32(
            memory_address_base(addr)?.unwrap_or(0),
        ));
    }
    Ok(())
}

fn fill_exported_data_global_inits(
    layout: &mut WasmLayout<'_>,
    indices: &LinkerDefinedIndices,
    data_start: u32,
    data_end: u32,
    stack_size: u32,
    heap_end: Option<u32>,
    stack_first: bool,
) -> Result {
    for &(known, global_index) in &indices.data_address_globals {
        let addr = known
            .data_address(data_start, data_end, stack_size, heap_end, stack_first)?
            .with_context(|| {
                format!(
                    "linker-defined symbol `{}` has no address to export",
                    std::str::from_utf8(known.name()).unwrap_or("?")
                )
            })?;
        let defined_slot = (global_index - indices.global_import_count) as usize;
        let global = layout
            .globals
            .get_mut(defined_slot)
            .with_context(|| format!("exported data global slot {defined_slot} out of range"))?;
        global.init_expr_body = Cow::Owned(encode_i32_const_u32(addr));
    }
    Ok(())
}

/// Fill GOT.func globals with table indices. Requires the indirect function table first. Undefined
/// weak targets resolve through `function_indices` to unreachable stubs.
fn fill_got_func_inits(
    layout: &mut WasmLayout<'_>,
    indices: &LinkerDefinedIndices,
    got_func: &GotFunc,
    layout_inputs: &[WasmObjectLayoutInput<'_>],
) -> Result {
    let Some(got_base) = indices.got_func_global_base else {
        return Ok(());
    };
    let defined_slot = (got_base - indices.global_import_count) as usize;

    for (i, entry) in got_func.entries.iter().enumerate() {
        let input = layout_inputs.get(entry.object_index).with_context(|| {
            format!("GOT.func object index {} out of range", entry.object_index)
        })?;
        let sym = input.symbols.get(entry.symbol_offset).with_context(|| {
            format!(
                "GOT.func symbol offset {} out of range",
                entry.symbol_offset
            )
        })?;
        ensure!(
            sym.kind == object::wasm::SYM_TYPE_FUNCTION,
            "GOT.func symbol is not a function"
        );
        let func_out = layout.object_index_maps[entry.object_index]
            .output_function_index(entry.symbol_offset, sym)?;
        let slot = layout
            .function_table_slots
            .get(func_out as usize)
            .copied()
            .unwrap_or(u32::MAX);
        ensure!(
            slot != u32::MAX,
            "GOT.func function {func_out} has no indirect table slot"
        );

        let global_slot = defined_slot + i;
        let global = layout
            .globals
            .get_mut(global_slot)
            .with_context(|| format!("GOT.func global slot {global_slot} out of range"))?;
        let table_i32 = i32::try_from(slot).context("GOT.func table index out of i32 range")?;
        global.init_expr_body = Cow::Owned(encode_i32_const_body(table_i32));
    }
    Ok(())
}

/// True if inputs import or export `__wasm_call_ctors`.
fn call_ctors_used_in_objects(inputs: &[WasmObjectLayoutInput<'_>]) -> bool {
    inputs.iter().any(|input| {
        input.function_imports.iter().any(|imp| {
            matches!(
                WasmLinkerSymbol::parse(imp.name),
                Some(WasmLinkerSymbol::CallCtors)
            )
        }) || input.exports.iter().any(|exp| {
            matches!(
                WasmLinkerSymbol::parse(exp.name),
                Some(WasmLinkerSymbol::CallCtors)
            )
        })
    })
}

struct LinkerDefinedIndexRequest {
    has_init_funcs: bool,
    // Linker symbols named by `--export` / `--export-if-defined`.
    export_symbols: Vec<WasmLinkerSymbol>,
    has_memory: bool,
    got_mem_count: u32,
    got_func_count: u32,
    dynamic_data_count: u32,
    force_data_count: u32,
    needs_memory_base: bool,
    needs_table_base: bool,
    shared_memory: bool,
    has_tls: bool,
    needs_init_memory: bool,
}

impl LinkerDefinedIndices {
    fn compute(
        layout_inputs: &[WasmObjectLayoutInput<'_>],
        import_resolutions: &[ObjectImportResolutions],
        function_import_count: u32,
        global_import_count: u32,
        mut weak_undef_stubs: Vec<WeakUndefFunctionStub>,
        request: &LinkerDefinedIndexRequest,
    ) -> Result<Self> {
        let mut needs_memory_base = request.needs_memory_base;
        let mut needs_table_base = request.needs_table_base;
        let mut needs_tls_base = false;
        let mut needs_tls_size = false;
        let mut needs_tls_align = false;
        let mut needs_init_tls = false;
        let mut needs_ctors = request.has_init_funcs;
        let mut export_data = Vec::new();
        let mut export_needs = LinkerImportAbsorption::default();
        for &sym in &request.export_symbols {
            if !sym.materialize_on_export() {
                continue;
            }
            if sym.exported_as_data_global(request.has_memory) {
                if !export_data.contains(&sym) {
                    export_data.push(sym);
                }
            } else {
                export_needs.need(sym);
            }
        }
        needs_ctors |= export_needs.needs_ctors;
        needs_table_base |= export_needs.needs_table_base;
        let export_memory_base = export_needs.needs_memory_base;

        for (input, resolutions) in layout_inputs.iter().zip(import_resolutions.iter()) {
            let absorption = LinkerImportAbsorption::from_resolutions(
                resolutions,
                &input.live_function_imports,
                &input.live_global_imports,
            );
            needs_ctors |= absorption.needs_ctors;
            needs_memory_base |= absorption.needs_memory_base;
            needs_table_base |= absorption.needs_table_base;
            needs_tls_base |= absorption.needs_tls_base;
            needs_tls_size |= absorption.needs_tls_size;
            needs_tls_align |= absorption.needs_tls_align;
            needs_init_tls |= absorption.needs_init_tls;
        }
        // Imported `__tls_size` / `__tls_align` / `__wasm_init_tls` only exist in the prelude when
        // shared memory is on, so a single-thread `__tls_base` import does not create them.
        let shared_memory_tls = request.shared_memory
            && (request.has_tls || needs_tls_size || needs_tls_align || needs_init_tls);
        if shared_memory_tls {
            needs_tls_base = true;
            needs_tls_size = true;
            needs_tls_align = true;
            needs_init_tls = true;
        }
        let memory_base_init = if needs_memory_base {
            LINKER_MEMORY_BASE
        } else {
            0
        };
        needs_memory_base |= export_memory_base;

        fn take_index(next: &mut u32, needed: bool) -> Option<u32> {
            needed.then(|| {
                let idx = *next;
                *next += 1;
                idx
            })
        }
        fn take_index_count(next: &mut u32, count: u32) -> Result<Option<u32>> {
            if count == 0 {
                return Ok(None);
            }
            let base = *next;
            *next = next
                .checked_add(count)
                .context("Wasm global index overflow")?;
            Ok(Some(base))
        }

        let mut next_global = global_import_count;
        // Defined-global slot before `__stack_pointer` (used for its init expression).
        let stack_pointer_defined_slot =
            Some(u32::from(needs_memory_base) + u32::from(needs_table_base));
        let memory_base_global = take_index(&mut next_global, needs_memory_base);
        let table_base_global = take_index(&mut next_global, needs_table_base);
        let stack_pointer_global = take_index(&mut next_global, true);
        let tls_base_global = take_index(&mut next_global, needs_tls_base);
        let tls_size_global = take_index(&mut next_global, needs_tls_size);
        let tls_align_global = take_index(&mut next_global, needs_tls_align);
        let mut data_address_globals = Vec::with_capacity(export_data.len());
        for known in export_data {
            data_address_globals.push((known, next_global));
            next_global = next_global
                .checked_add(1)
                .context("Wasm global index overflow")?;
        }
        let got_mem_global_base = take_index_count(&mut next_global, request.got_mem_count)?;
        let got_func_global_base = take_index_count(&mut next_global, request.got_func_count)?;
        let dynamic_data_global_base =
            take_index_count(&mut next_global, request.dynamic_data_count)?;
        let force_data_global_base = take_index_count(&mut next_global, request.force_data_count)?;
        let num_defined_globals = next_global - global_import_count;

        let mut next_func = function_import_count;
        let call_ctors_func = take_index(&mut next_func, needs_ctors);
        let init_tls_func = take_index(&mut next_func, needs_init_tls);
        let init_memory_func = take_index(&mut next_func, request.needs_init_memory);
        for stub in &mut weak_undef_stubs {
            stub.function_index = next_func;
            next_func = next_func
                .checked_add(1)
                .context("Wasm function index overflow")?;
        }
        let num_defined_functions = next_func - function_import_count;

        Ok(Self {
            memory_base_global,
            table_base_global,
            stack_pointer_global,
            tls_base_global,
            tls_size_global,
            tls_align_global,
            stack_pointer_defined_slot,
            call_ctors_func,
            init_tls_func,
            init_memory_func,
            shared_memory_tls,
            weak_undef_stubs,
            num_defined_globals,
            num_defined_functions,
            global_import_count,
            got_mem_global_base,
            got_mem_count: request.got_mem_count,
            got_func_global_base,
            got_func_count: request.got_func_count,
            dynamic_data_global_base,
            dynamic_data_count: request.dynamic_data_count,
            force_data_global_base,
            force_data_count: request.force_data_count,
            data_address_globals,
            requested_exports: request.export_symbols.clone(),
            memory_base_init,
        })
    }

    fn global_index(&self, known: WasmLinkerSymbol) -> Option<u32> {
        match known {
            WasmLinkerSymbol::MemoryBase => self.memory_base_global,
            WasmLinkerSymbol::TableBase => self.table_base_global,
            WasmLinkerSymbol::StackPointer => self.stack_pointer_global,
            WasmLinkerSymbol::TlsBase => self.tls_base_global,
            WasmLinkerSymbol::TlsSize => self.tls_size_global,
            WasmLinkerSymbol::TlsAlign => self.tls_align_global,
            other => self
                .data_address_globals
                .iter()
                .find(|(sym, _)| *sym == other)
                .map(|(_, idx)| *idx),
        }
    }

    fn function_index(&self, known: WasmLinkerSymbol) -> Option<u32> {
        match known {
            WasmLinkerSymbol::CallCtors => self.call_ctors_func,
            WasmLinkerSymbol::InitTls => self.init_tls_func,
            _ => None,
        }
    }
}

fn encode_i32_const_body(value: i32) -> Vec<u8> {
    let mut bytes = vec![0x41];
    leb128::write::signed(&mut bytes, i64::from(value)).unwrap();
    bytes
}

/// Encode a linear-memory address as Wasm `i32.const`.
fn encode_i32_const_u32(value: u32) -> Vec<u8> {
    encode_i32_const_body(value as i32)
}

#[derive(Default)]
struct TypeMerger {
    types: Vec<FuncType>,
    index_by_type: HashMap<FuncType, u32>,
}

impl TypeMerger {
    /// Adds `ty`, reusing the existing output index if an identical type is already present.
    fn add(&mut self, ty: &FuncType) -> Result<u32> {
        if let Some(&idx) = self.index_by_type.get(ty) {
            return Ok(idx);
        }
        let idx = u32::try_from(self.types.len()).context("too many Wasm types")?;
        self.index_by_type.insert(ty.clone(), idx);
        self.types.push(ty.clone());
        Ok(idx)
    }
}

struct MergedOutputTypes {
    types: Vec<FuncType>,
    object_type_indices: Vec<Vec<u32>>,
}

fn merge_live_output_types(
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    resolutions: &[ObjectImportResolutions],
    indices: &LinkerDefinedIndices,
) -> Result<MergedOutputTypes> {
    timing_phase!("Merge live Wasm types");

    let mut merger = TypeMerger::default();
    let mut object_type_indices = Vec::with_capacity(layout_inputs.len());

    for (input, res) in layout_inputs.iter().zip(resolutions.iter()) {
        let live = live_local_types(input, res)?;
        let mut type_indices = vec![WASM_DEAD_INDEX; input.types.len()];
        for (local, ty) in input.types.iter().enumerate() {
            if live.get(local).copied().unwrap_or(false) {
                type_indices[local] = merger.add(ty)?;
            }
        }
        object_type_indices.push(type_indices);
    }

    if indices.call_ctors_func.is_some() {
        merger.add(&FuncType::new([], []))?;
    }
    if indices.init_tls_func.is_some() {
        merger.add(&FuncType::new([wasmparser::ValType::I32], []))?;
    }
    if indices.init_memory_func.is_some() {
        merger.add(&FuncType::new([], []))?;
    }
    for stub in &indices.weak_undef_stubs {
        merger.add(&stub.ty)?;
    }

    Ok(MergedOutputTypes {
        types: merger.types,
        object_type_indices,
    })
}

fn live_local_types(
    input: &WasmObjectLayoutInput<'_>,
    resolutions: &ObjectImportResolutions,
) -> Result<Vec<bool>> {
    let mut live = vec![false; input.types.len()];
    for tag in &input.tags {
        mark_local_type_live(&mut live, tag.func_type_idx)?;
    }
    for import in &input.tag_imports {
        mark_local_type_live(&mut live, import.ty.func_type_idx)?;
    }
    for &type_index in &input.module_functions {
        mark_local_type_live(&mut live, type_index)?;
    }
    for (i, import) in input.function_imports.iter().enumerate() {
        if !input.live_function_imports.get(i).copied().unwrap_or(false) {
            continue;
        }
        if matches!(
            resolutions.function_resolutions.get(i),
            Some(ImportResolution::Unresolved)
        ) {
            mark_local_type_live(&mut live, import.type_index)?;
        }
    }
    for reloc in input
        .code_relocations
        .iter()
        .chain(input.data_relocations.iter())
    {
        if reloc.r_type == object::wasm::R_WASM_TYPE_INDEX_LEB {
            mark_local_type_live(&mut live, reloc.r_index)?;
        }
    }
    Ok(live)
}

fn mark_local_type_live(live: &mut [bool], index: u32) -> Result {
    let slot = live.get_mut(index as usize).ok_or_else(|| {
        crate::error!("Wasm type index {index} out of range while marking live types")
    })?;
    *slot = true;
    Ok(())
}

fn merged_type_index(types: &[FuncType], ty: &FuncType) -> Result<u32> {
    types
        .iter()
        .position(|existing| existing == ty)
        .map(|idx| idx as u32)
        .ok_or_else(|| {
            crate::error!("live Wasm linker type is missing from the merged type section")
        })
}

fn borrowed_linker_function_body(bytes: &'static [u8]) -> WasmFunctionBody<'static> {
    WasmFunctionBody {
        bytes: Cow::Borrowed(bytes),
        code_offset: 0,
        reloc_range: 0..0,
        object_index: 0,
    }
}

fn owned_linker_function_body(bytes: Vec<u8>) -> WasmFunctionBody<'static> {
    WasmFunctionBody {
        bytes: Cow::Owned(bytes),
        code_offset: 0,
        reloc_range: 0..0,
        object_index: 0,
    }
}

/// Encode a body that calls each function in order.
///
/// `calls` is `(function_index, result_count)`. Result values are dropped so that
/// `__wasm_call_ctors` can stay `() -> ()` even when a constructor returns a value.
fn encode_call_sequence_body(calls: &[(u32, usize)]) -> Vec<u8> {
    let mut bytes = vec![0x00]; // 0 locals
    for &(func_index, result_count) in calls {
        bytes.push(0x10); // call
        leb128::write::unsigned(&mut bytes, u64::from(func_index))
            .expect("leb128 write to Vec cannot fail");
        bytes.extend(std::iter::repeat_n(0x1a, result_count)); // drop each result
    }
    bytes.push(0x0b); // end
    bytes
}

fn encode_command_export_wrapper_body(call_ctors: u32, original: u32, n_params: usize) -> Vec<u8> {
    let mut bytes = vec![0x00]; // 0 locals
    bytes.push(0x10); // call
    leb128::write::unsigned(&mut bytes, u64::from(call_ctors))
        .expect("leb128 write to Vec cannot fail");
    for i in 0..n_params {
        bytes.push(0x20); // local.get
        leb128::write::unsigned(&mut bytes, i as u64).expect("leb128 write to Vec cannot fail");
    }
    bytes.push(0x10); // call
    leb128::write::unsigned(&mut bytes, u64::from(original))
        .expect("leb128 write to Vec cannot fail");
    bytes.push(0x0b); // end
    bytes
}

/// Like wasm-ld, wrap defined function exports when InitFuncs exist and crt / `--export` does not
/// already take care of `__wasm_call_ctors`.
fn should_wrap_command_exports(
    has_init_funcs: bool,
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    exports: &[OutputExport<'_>],
) -> bool {
    has_init_funcs
        && !call_ctors_used_in_objects(layout_inputs)
        && !export_name_exists(exports, "__wasm_call_ctors")
}

fn wrap_command_exports(layout: &mut WasmLayout<'_>, call_ctors: u32) -> Result<()> {
    let (n_func_imports, _) = count_output_imports(layout);
    let n_func_imports = u32::try_from(n_func_imports).context("too many Wasm function imports")?;

    struct PendingWrap {
        export_index: usize,
        original: u32,
        type_index: u32,
        n_params: usize,
        export_name: String,
    }

    let mut pending = Vec::new();
    for (export_index, export) in layout.exports.iter().enumerate() {
        if !matches!(
            export.kind,
            wasmparser::ExternalKind::Func | wasmparser::ExternalKind::FuncExact
        ) {
            continue;
        }
        if export.name == "__wasm_call_ctors" || export.name == "__wasm_init_tls" {
            continue;
        }
        if export.index < n_func_imports {
            continue;
        }
        let defined_idx = (export.index - n_func_imports) as usize;
        let type_index = *layout
            .function_type_indices
            .get(defined_idx)
            .with_context(|| {
                format!(
                    "export `{}` function index {} has no type",
                    export.name, export.index
                )
            })?;
        let n_params = layout
            .output_types
            .get(type_index as usize)
            .with_context(|| format!("missing Wasm type {type_index}"))?
            .params()
            .len();
        pending.push(PendingWrap {
            export_index,
            original: export.index,
            type_index,
            n_params,
            export_name: export.name.to_owned(),
        });
    }

    if pending.is_empty() {
        return Ok(());
    }

    layout.function_type_indices.reserve(pending.len());
    layout.function_bodies.reserve(pending.len());
    layout.command_export_wrapper_names.reserve(pending.len());

    for wrap in pending {
        let wrapper_index = n_func_imports
            .checked_add(
                u32::try_from(layout.function_type_indices.len())
                    .context("too many Wasm functions")?,
            )
            .context("Wasm function index overflow")?;
        layout.function_type_indices.push(wrap.type_index);
        layout.function_bodies.push(owned_linker_function_body(
            encode_command_export_wrapper_body(call_ctors, wrap.original, wrap.n_params),
        ));
        layout.command_export_wrapper_names.push((
            wrapper_index,
            format!("{}.command_export", wrap.export_name),
        ));
        layout.exports[wrap.export_index].index = wrapper_index;
    }
    Ok(())
}

fn function_type_for_symbol<'a>(
    input: &'a WasmObjectLayoutInput<'_>,
    sym: &WasmSymbol,
) -> Result<&'a wasmparser::FuncType> {
    let sym_index = sym.index as usize;
    let n_imports = input.function_imports.len();
    let type_index = if sym_index < n_imports {
        input.function_imports[sym_index].type_index
    } else {
        let dense = local_defined_function_index(input, sym)?;
        *input
            .module_functions
            .get(dense as usize)
            .with_context(|| {
                format!(
                    "Wasm function index {} out of range (dense {dense}, live len {})",
                    sym.index,
                    input.module_functions.len()
                )
            })?
    };
    input
        .types
        .get(type_index as usize)
        .with_context(|| format!("Wasm type index {type_index} out of range"))
}

/// From InitFuncs to `(output function index, result count)`, sorted by ascending priority.
fn collect_sorted_init_function_calls(
    inputs: &[WasmObjectLayoutInput<'_>],
    object_index_maps: &[WasmObjectIndexMap],
) -> Result<Vec<(u32, usize)>> {
    let mut items = Vec::new();
    for (obj_idx, input) in inputs.iter().enumerate() {
        let index_map = &object_index_maps[obj_idx];
        for init in input.init_funcs {
            let sym = &input.symbols[init.symbol_index as usize];
            ensure!(
                sym.kind == object::wasm::SYM_TYPE_FUNCTION && !sym.is_undefined(),
                "Wasm init function must be a defined function symbol"
            );
            let ty = function_type_for_symbol(input, sym)?;
            ensure!(
                ty.params().is_empty(),
                "Wasm constructor must take no parameters (got {} param(s))",
                ty.params().len()
            );
            let output_index = index_map.output_function_index(init.symbol_index as usize, sym)?;
            items.push((init.priority, output_index, ty.results().len()));
        }
    }
    items.sort_by_key(|(priority, _, _)| *priority);
    Ok(items
        .into_iter()
        .map(|(_, index, n_results)| (index, n_results))
        .collect())
}

fn push_i32_global<'data>(
    dst: &mut Vec<OutputGlobal<'data>>,
    mutable: bool,
    init_expr_body: Cow<'data, [u8]>,
) {
    dst.push(OutputGlobal {
        ty: GlobalType {
            content_type: wasmparser::ValType::I32,
            mutable,
            shared: false,
        },
        init_expr_body,
    });
}

fn emit_reserved_linker_definitions(
    layout: &mut WasmLayout<'_>,
    indices: &LinkerDefinedIndices,
    call_ctors_body: Option<Vec<u8>>,
    init_memory_flag: Option<u32>,
    tls_pointer_fixups: &[TlsPointerFixup],
    tls_got_fixups: &[TlsGotFixup],
) -> Result {
    let mut linker_globals = Vec::with_capacity(indices.num_defined_globals as usize);
    if indices.memory_base_global.is_some() {
        push_i32_global(
            &mut linker_globals,
            false,
            Cow::Owned(encode_i32_const_u32(indices.memory_base_init)),
        );
    }
    if indices.table_base_global.is_some() {
        push_i32_global(
            &mut linker_globals,
            false,
            Cow::Owned(encode_i32_const_u32(layout.table_base)),
        );
    }
    if indices.stack_pointer_global.is_some() {
        push_i32_global(
            &mut linker_globals,
            true,
            Cow::Borrowed(LINKER_MEMORY_BASE_INIT_EXPR),
        );
    }
    if indices.tls_base_global.is_some() {
        if layout.shared_memory_tls {
            push_i32_global(&mut linker_globals, true, Cow::Borrowed(ZERO_I32_INIT_EXPR));
        } else {
            push_i32_global(
                &mut linker_globals,
                false,
                Cow::Owned(encode_i32_const_u32(layout.tls_base)),
            );
        }
    }
    if indices.tls_size_global.is_some() {
        push_i32_global(
            &mut linker_globals,
            false,
            Cow::Owned(i32_const_for_u32(layout.tls_size)?),
        );
    }
    if indices.tls_align_global.is_some() {
        push_i32_global(
            &mut linker_globals,
            false,
            Cow::Owned(i32_const_for_u32(layout.tls_align)?),
        );
    }
    // Immutable i32 placeholders, as wasm-ld does for static GOT.data.internal.*.
    // Exported data addresses, GOT.mem, GOT.func, and data symbols exported by
    // `--export` / `--export-dynamic` are filled once their addresses or table slots are known.
    let placeholder_globals = indices.data_address_globals.len()
        + indices.got_mem_count as usize
        + indices.got_func_count as usize
        + indices.dynamic_data_count as usize
        + indices.force_data_count as usize;
    for _ in 0..placeholder_globals {
        push_i32_global(
            &mut linker_globals,
            false,
            Cow::Borrowed(ZERO_I32_INIT_EXPR),
        );
    }
    if !linker_globals.is_empty() {
        let mut rest = std::mem::take(&mut layout.globals);
        linker_globals.append(&mut rest);
        layout.globals = linker_globals;
    }

    if indices.num_defined_functions > 0 {
        let void_void = FuncType::new([], []);
        let mut type_indices = Vec::with_capacity(indices.num_defined_functions as usize);
        let mut bodies = Vec::with_capacity(indices.num_defined_functions as usize);
        if indices.call_ctors_func.is_some() {
            type_indices.push(merged_type_index(&layout.output_types, &void_void)?);
            bodies.push(match call_ctors_body {
                Some(bytes) => owned_linker_function_body(bytes),
                None => borrowed_linker_function_body(EMPTY_FUNCTION_BODY),
            });
        }
        if indices.init_tls_func.is_some() || indices.init_memory_func.is_some() {
            let copies = passive_init_copies(&layout.object_data_layouts)?;
            if indices.init_tls_func.is_some() {
                let tls_base_global = indices
                    .tls_base_global
                    .context("shared-memory TLS is missing __tls_base")?;
                let init_tls_ty = FuncType::new([wasmparser::ValType::I32], []);
                type_indices.push(merged_type_index(&layout.output_types, &init_tls_ty)?);
                bodies.push(owned_linker_function_body(encode_init_tls_body(
                    tls_base_global,
                    layout.tls_size,
                    &copies.tls,
                    tls_pointer_fixups,
                    tls_got_fixups,
                )?));
            }
            if let Some(init_memory_func) = indices.init_memory_func {
                let flag =
                    init_memory_flag.context("shared-memory data init is missing its flag")?;
                let main_tls = match (indices.init_tls_func, layout.main_thread_tls) {
                    (Some(init_tls_func), Some(block_address)) => Some(MainThreadTls {
                        init_tls_func,
                        block_address,
                    }),
                    _ => None,
                };
                type_indices.push(merged_type_index(&layout.output_types, &void_void)?);
                bodies.push(owned_linker_function_body(encode_init_memory_body(
                    flag,
                    &copies.shared,
                    main_tls,
                )?));
                layout.start_function = Some(init_memory_func);
            }
        }

        for stub in &indices.weak_undef_stubs {
            type_indices.push(merged_type_index(&layout.output_types, &stub.ty)?);
            bodies.push(borrowed_linker_function_body(UNREACHABLE_FUNCTION_BODY));
        }
        type_indices.append(&mut layout.function_type_indices);

        let mut object_bodies = std::mem::take(&mut layout.function_bodies);
        bodies.append(&mut object_bodies);
        layout.function_type_indices = type_indices;
        layout.function_bodies = bodies;
    }
    Ok(())
}

const fn wasm_page_size() -> u64 {
    crate::args::wasm::WASM_PAGE_SIZE
}

/// Size of the wasm32 linear-memory address space.
const WASM32_ADDRESS_SPACE_BYTES: u64 = 1u64 << 32;

/// Largest initial memory size.
const WASM32_MAX_INITIAL_MEMORY_BYTES: u64 = WASM32_ADDRESS_SPACE_BYTES - wasm_page_size();

fn ensure_memory_covers(
    layout: &mut WasmLayout<'_>,
    stack_size: u32,
    stack_first: bool,
    initial_heap: u64,
    initial_memory: Option<u64>,
    max_memory: Option<u64>,
    no_growable_memory: bool,
    shared_memory: bool,
) -> Result<u64> {
    if no_growable_memory && max_memory.is_some_and(|max| max != 0) {
        bail!("--max-memory is incompatible with --no-growable-memory");
    }

    let page = wasm_page_size();
    let mut bytes_needed = u64::from(layout.data_end.max(layout.memory_base));
    if !stack_first && stack_size > 0 {
        bytes_needed = bytes_needed.max(u64::from(stack_high_after_data(
            layout.data_end,
            stack_size,
        )?));
    }

    if initial_heap != 0 {
        ensure!(
            initial_heap.is_multiple_of(page),
            "initial heap must be aligned to the page size ({page} bytes)"
        );
        let heap_base = u64::from(heap_base_address(layout.data_end, stack_size, stack_first)?);
        bytes_needed = bytes_needed
            .max(heap_base)
            .checked_add(initial_heap)
            .filter(|bytes| *bytes <= WASM32_MAX_INITIAL_MEMORY_BYTES)
            .context("initial heap too large")?;
    }

    if let Some(requested) = initial_memory {
        ensure!(
            requested.is_multiple_of(page),
            "initial memory must be aligned to the page size ({page} bytes)"
        );
        ensure!(
            requested <= WASM32_MAX_INITIAL_MEMORY_BYTES,
            "initial memory too large, cannot be greater than {WASM32_MAX_INITIAL_MEMORY_BYTES}"
        );
        ensure!(
            bytes_needed <= requested,
            "initial memory too small, {bytes_needed} bytes needed"
        );
        bytes_needed = requested;
    }

    if !layout.memories.is_empty() && bytes_needed > 0 {
        let pages_needed = bytes_needed.div_ceil(page).max(1);
        for memory in &mut layout.memories {
            memory.initial = memory.initial.max(pages_needed);
        }
    }

    let initial_pages = layout.memories.iter().map(|m| m.initial).max().unwrap_or(0);
    let initial_bytes = initial_pages.saturating_mul(page);

    if no_growable_memory {
        for memory in &mut layout.memories {
            memory.maximum = Some(memory.initial);
        }
    } else if let Some(requested) = max_memory {
        ensure!(
            requested.is_multiple_of(page),
            "maximum memory must be aligned to the page size ({page} bytes)"
        );
        ensure!(
            requested <= WASM32_ADDRESS_SPACE_BYTES,
            "maximum memory too large, cannot be greater than {WASM32_ADDRESS_SPACE_BYTES}"
        );
        ensure!(
            initial_bytes <= requested,
            "maximum memory too small, {initial_bytes} bytes needed"
        );
        let max_pages = requested / page;
        for memory in &mut layout.memories {
            memory.maximum = Some(max_pages);
        }
    }

    if shared_memory {
        for memory in &mut layout.memories {
            memory.shared = true;
            // Shared memories must declare a maximum. Default to the final initial size.
            let max = memory.maximum.unwrap_or(memory.initial).max(memory.initial);
            memory.maximum = Some(max);
        }
    }

    Ok(initial_pages)
}

/// `__heap_end` = end of initial linear memory (`memory.initial * page_size`).
fn heap_end_from_initial_pages(initial_pages: u64) -> Result<u32> {
    u32::try_from(initial_pages.saturating_mul(wasm_page_size()))
        .context("Wasm initial memory size overflow")
}

/// Write stack-pointer init after static data layout.
fn fill_stack_pointer_init(
    layout: &mut WasmLayout<'_>,
    indices: &LinkerDefinedIndices,
    stack_size: u32,
    stack_first: bool,
) -> Result {
    let Some(defined_slot) = indices.stack_pointer_defined_slot else {
        return Ok(());
    };
    let sp = stack_pointer_init(layout.data_end, stack_size, stack_first)?;
    let global = layout
        .globals
        .get_mut(defined_slot as usize)
        .context("Wasm stack pointer global missing")?;
    ensure!(
        global.ty.mutable && global.ty.content_type == wasmparser::ValType::I32,
        "Wasm stack pointer global has unexpected type"
    );
    global.init_expr_body = Cow::Owned(encode_i32_const_u32(sp));
    Ok(())
}

fn i32_const_for_u32(value: u32) -> Result<Vec<u8>> {
    let value = i32::try_from(value).context("Wasm i32.const value out of range")?;
    Ok(encode_i32_const_body(value))
}

struct PassiveSegmentCopy {
    segment_index: u32,
    // `memory.init` destination. Absolute for shared data, TLS-block-relative for templates.
    offset: u32,
    len: u32,
}

struct PassiveInitCopies {
    tls: Vec<PassiveSegmentCopy>,
    shared: Vec<PassiveSegmentCopy>,
}

fn passive_init_copies(
    object_data_layouts: &[Vec<WasmDataSegmentLayout<'_>>],
) -> Result<PassiveInitCopies> {
    let mut tls = Vec::new();
    let mut shared = Vec::new();
    let mut index = 0u32;
    for segments in object_data_layouts {
        for segment in segments {
            if !segment.data.is_empty() {
                let len =
                    u32::try_from(segment.data.len()).context("Wasm data segment too large")?;
                let copy = PassiveSegmentCopy {
                    segment_index: index,
                    offset: segment.output_memory_offset,
                    len,
                };
                if segment.tls_template {
                    tls.push(copy);
                } else if segment.shared_init {
                    shared.push(copy);
                }
            }
            index = index
                .checked_add(1)
                .context("Wasm data segment count overflow")?;
        }
    }
    Ok(PassiveInitCopies { tls, shared })
}

/// One `R_WASM_MEMORY_ADDR_I32` in a shared-memory TLS template whose target is a TLS symbol.
struct TlsPointerFixup {
    dest: u32,
    offset: i32,
}

/// One `sym@GOT@TLS` slot. The global is mutable and holds `__tls_base + offset` after init.
struct TlsGotFixup {
    global: u32,
    offset: i32,
}

fn encode_init_tls_body(
    tls_base_global: u32,
    tls_size: u32,
    copies: &[PassiveSegmentCopy],
    fixups: &[TlsPointerFixup],
    got_fixups: &[TlsGotFixup],
) -> Result<Vec<u8>> {
    let memarg = wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    };
    let mut func = wasm_encoder::Function::new([]);
    let mut ins = func.instructions();
    ins.local_get(0);
    ins.global_set(tls_base_global);
    if tls_size > 0 {
        let tls_size = i32::try_from(tls_size).context("Wasm TLS size out of range")?;
        ins.local_get(0);
        ins.i32_const(0);
        ins.i32_const(tls_size);
        ins.memory_fill(0);
    }
    for copy in copies {
        let len = i32::try_from(copy.len).context("Wasm data segment too large")?;
        ins.local_get(0);
        if copy.offset != 0 {
            let offset =
                i32::try_from(copy.offset).context("Wasm TLS template offset out of range")?;
            ins.i32_const(offset);
            ins.i32_add();
        }
        ins.i32_const(0);
        ins.i32_const(len);
        ins.memory_init(0, copy.segment_index);
    }
    // After the copy. `memory.init` would overwrite a store into the thread's block.
    for fixup in fixups {
        let dest = i32::try_from(fixup.dest).context("Wasm TLS relocation offset out of range")?;
        ins.i32_const(dest);
        ins.global_get(tls_base_global);
        ins.i32_add();
        ins.global_get(tls_base_global);
        ins.i32_const(fixup.offset);
        ins.i32_add();
        ins.i32_store(memarg);
    }
    for got in got_fixups {
        ins.global_get(tls_base_global);
        ins.i32_const(got.offset);
        ins.i32_add();
        ins.global_set(got.global);
    }
    ins.end();
    Ok(func.into_raw_body())
}

/// Main thread TLS initialization performed by `__wasm_init_memory`.
struct MainThreadTls {
    init_tls_func: u32,
    block_address: u32,
}

fn encode_init_memory_body(
    flag: u32,
    copies: &[PassiveSegmentCopy],
    main_tls: Option<MainThreadTls>,
) -> Result<Vec<u8>> {
    let flag = i32::try_from(flag).context("Wasm init-memory flag out of range")?;
    let memarg = wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    };
    let mut func = wasm_encoder::Function::new([]);
    let mut ins = func.instructions();
    // (block $drop
    //   (block $wait
    //     (block $init
    //       (br_table $init $wait $drop (i32.atomic.rmw.cmpxchg flag 0 1)))))
    // 0 falls through and copies. 1 waits. Any other value joins the drop.
    ins.block(wasm_encoder::BlockType::Empty);
    ins.block(wasm_encoder::BlockType::Empty);
    ins.block(wasm_encoder::BlockType::Empty);
    ins.i32_const(flag);
    ins.i32_const(0);
    ins.i32_const(1);
    ins.i32_atomic_rmw_cmpxchg(memarg);
    ins.br_table([0, 1], 2);
    ins.end();

    for copy in copies {
        let dest = i32::try_from(copy.offset).context("Wasm data address out of range")?;
        let len = i32::try_from(copy.len).context("Wasm data segment too large")?;
        ins.i32_const(dest);
        ins.i32_const(0);
        ins.i32_const(len);
        ins.memory_init(0, copy.segment_index);
    }

    // Only the main thread runs this. Set up its TLS block if needed.
    if let Some(tls) = main_tls {
        ins.i32_const(
            i32::try_from(tls.block_address).context("Wasm TLS block address out of range")?,
        );
        ins.call(tls.init_tls_func);
    }

    ins.i32_const(flag);
    ins.i32_const(2);
    ins.i32_atomic_store(memarg);
    ins.i32_const(flag);
    ins.i32_const(-1);
    ins.memory_atomic_notify(memarg);
    ins.drop();
    // Skip the wait and join $drop. From here, 0 is $wait and 1 is $drop.
    ins.br(1);
    ins.end();

    ins.i32_const(flag);
    ins.i32_const(1);
    ins.i64_const(-1);
    ins.memory_atomic_wait32(memarg);
    ins.drop();
    ins.end();

    for copy in copies {
        ins.data_drop(copy.segment_index);
    }
    ins.end();
    Ok(func.into_raw_body())
}

fn linker_output_memory_type(inputs: &[WasmObjectLayoutInput<'_>], shared: bool) -> MemoryType {
    let mut initial = 2u64;
    for input in inputs {
        for import in &input.memory_imports {
            initial = initial.max(import.initial);
        }
        for memory in &input.memories {
            initial = initial.max(memory.initial);
        }
    }
    MemoryType {
        memory64: false,
        shared,
        initial,
        maximum: None,
        page_size_log2: None,
    }
}

/// Moves the output memory into the import section so that the module imports its memory from
/// the host rather than defining it (`--import-memory`).
fn import_output_memory<'data>(
    layout: &mut WasmLayout<'data>,
    module: &'data str,
    name: &'data str,
) {
    for memory in layout.memories.drain(..) {
        layout.imports.push(OutputImport {
            module,
            name,
            entity: crate::wasm_writer::OutputImportEntity::Memory(memory),
        });
    }
}

fn strip_memory_exports<'data>(exports: &mut Vec<OutputExport<'data>>) {
    exports.retain(|export| !matches!(export.kind, wasmparser::ExternalKind::Memory));
}

fn push_memory_export<'data>(exports: &mut Vec<OutputExport<'data>>, name: &'data str) {
    exports.push(OutputExport {
        name,
        kind: wasmparser::ExternalKind::Memory,
        index: 0,
    });
}

fn export_indirect_function_table<'data>(exports: &mut Vec<OutputExport<'data>>) -> Result {
    if let Some(existing) = exports
        .iter()
        .find(|export| export.name == INDIRECT_FUNCTION_TABLE_NAME)
    {
        ensure!(
            matches!(existing.kind, wasmparser::ExternalKind::Table) && existing.index == 0,
            "duplicate export name: {INDIRECT_FUNCTION_TABLE_NAME}"
        );
        return Ok(());
    }
    exports.push(OutputExport {
        name: INDIRECT_FUNCTION_TABLE_NAME,
        kind: wasmparser::ExternalKind::Table,
        index: 0,
    });
    Ok(())
}

fn export_name_exists(exports: &[OutputExport<'_>], name: &str) -> bool {
    exports.iter().any(|export| export.name == name)
}

fn push_export<'data>(
    exports: &mut Vec<OutputExport<'data>>,
    name: &'data str,
    kind: wasmparser::ExternalKind,
    index: u32,
) {
    if export_name_exists(exports, name) {
        return;
    }
    exports.push(OutputExport { name, kind, index });
}

/// Resolved user entry function, if present among the linked objects.
struct ResolvedEntry<'data> {
    export_name: &'data str,
    function_index: u32,
}

/// Find the defined user entry function (default `_start`) without exporting it yet.
fn resolve_entry_function<'data>(
    layout_inputs: &[WasmObjectLayoutInput<'data>],
    object_index_maps: &[WasmObjectIndexMap],
    symbol_db: &SymbolDb<'data, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
) -> Result<Option<ResolvedEntry<'data>>> {
    let Some(entry_name_bytes) = symbol_db.entry_symbol_name() else {
        return Ok(None);
    };
    let entry_display = String::from_utf8_lossy(entry_name_bytes);
    let not_defined =
        || crate::error!("entry symbol not defined (pass --no-entry to suppress): {entry_display}");

    let Some(symbol_id) =
        symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(entry_name_bytes))
    else {
        return Err(not_defined());
    };
    let def_id = symbol_db.definition(symbol_id);
    let def_file_id = symbol_db.file_id_for_symbol(def_id);

    let Some(&def_obj_idx) = file_id_to_index.get(&def_file_id) else {
        return Err(not_defined());
    };
    let def_input = &layout_inputs[def_obj_idx];
    let def_sym = &def_input.symbols[def_input.symbol_id_range.id_to_offset(def_id)];
    if def_sym.is_undefined() || def_sym.kind != object::wasm::SYM_TYPE_FUNCTION {
        return Err(not_defined());
    }

    let index_map = object_index_maps
        .get(def_obj_idx)
        .context("missing Wasm object index map for entry symbol definition")?;
    let function_index = remap_wasm_index(&index_map.function_indices, def_sym.index, "function")?;
    let export_name = core::str::from_utf8(symbol_db.symbol_name(def_id)?.bytes())
        .context("invalid UTF-8 in Wasm entry symbol name")?;
    Ok(Some(ResolvedEntry {
        export_name,
        function_index,
    }))
}

fn requested_linker_export_symbols(args: &WasmArgs) -> Vec<WasmLinkerSymbol> {
    let mut symbols = Vec::new();
    for name in args.force_export_symbol_names() {
        let Some(sym) = WasmLinkerSymbol::parse(name) else {
            continue;
        };
        if !symbols.contains(&sym) {
            symbols.push(sym);
        }
    }
    symbols
}

fn try_export_linker_defined(
    exports: &mut Vec<OutputExport<'_>>,
    known: WasmLinkerSymbol,
    indices: &LinkerDefinedIndices,
) -> bool {
    let name = <&str>::from(known);
    if let Some(index) = indices.function_index(known) {
        push_export(exports, name, wasmparser::ExternalKind::Func, index);
        return true;
    }
    if let Some(index) = indices.global_index(known) {
        push_export(exports, name, wasmparser::ExternalKind::Global, index);
        return true;
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TagTarget {
    object_index: usize,
    tag_index: usize,
}

/// Resolve and emit all tags without garbage collection.
/// Imported and defined tags share a separate module index space.
fn layout_tags<'data>(
    inputs: &[WasmObjectLayoutInput<'data>],
    maps: &mut [WasmObjectIndexMap],
    symbol_db: &SymbolDb<'data, Wasm>,
    file_indices: &HashMap<crate::input_data::FileId, usize>,
) -> Result<(Vec<wasm_encoder::TagType>, Vec<OutputImport<'data>>)> {
    timing_phase!("Build per-object Wasm tag maps");
    let tag_type =
        |input: &WasmObjectLayoutInput<'_>, index: usize| -> Result<wasmparser::TagType> {
            if index < input.tag_imports.len() {
                Ok(input.tag_imports[index].ty)
            } else {
                input
                    .tags
                    .get(index - input.tag_imports.len())
                    .copied()
                    .context("Wasm tag definition index out of range")
            }
        };

    let convert_tag_ty = |obj: usize, ty: wasmparser::TagType| -> Result<wasm_encoder::TagType> {
        Ok(wasm_encoder::TagType {
            kind: wasm_encoder::TagKind::Exception,
            func_type_idx: remap_wasm_index(&maps[obj].type_indices, ty.func_type_idx, "tag type")?,
        })
    };

    let mut targets = inputs
        .iter()
        .enumerate()
        .map(|(obj, input)| {
            (0..input.tag_imports.len() + input.tags.len())
                .map(|idx| TagTarget {
                    object_index: obj,
                    tag_index: idx,
                })
                .collect_vec()
        })
        .collect_vec();

    // First resolve all the tags based on symbol table.
    for (obj, input) in inputs.iter().enumerate() {
        for &symbol_offset in &input.tag_symbol_indices {
            let sym = &input.symbols[symbol_offset];
            let symbol_id = input.symbol_id_range.offset_to_id(symbol_offset);
            let def_id = symbol_db.definition(symbol_id);
            if let Some(&def_obj) = file_indices.get(&symbol_db.file_id_for_symbol(def_id)) {
                let def_input = &inputs[def_obj];
                let def_sym = &def_input.symbols[def_input.symbol_id_range.id_to_offset(def_id)];
                ensure!(
                    def_sym.kind == object::wasm::SYM_TYPE_EVENT,
                    "Wasm tag symbol type mismatch"
                );
                if !def_sym.is_undefined() {
                    let local_ty = input
                        .types
                        .get(tag_type(input, sym.index as usize)?.func_type_idx as usize);
                    let def_ty = def_input
                        .types
                        .get(tag_type(def_input, def_sym.index as usize)?.func_type_idx as usize);
                    ensure!(local_ty == def_ty, "Wasm tag symbol type mismatch");

                    let slot = targets[obj]
                        .get_mut(sym.index as usize)
                        .context("Wasm tag symbol index out of range")?;
                    *slot = TagTarget {
                        object_index: def_obj,
                        tag_index: def_sym.index as usize,
                    };
                }
            }
        }
    }

    let mut output_indices = targets
        .iter()
        .map(|t| vec![WASM_DEAD_INDEX; t.len()])
        .collect_vec();

    // Then iterate all the imported tags and if not resolved locally, create the output import table.
    let mut imports = Vec::new();
    let mut shared = HashMap::new();
    for (obj, input) in inputs.iter().enumerate() {
        for (idx, &WasmTagImport { module, name, ty }) in input.tag_imports.iter().enumerate() {
            // Imports resolved to a definition are emitted in the tag section instead.
            if targets[obj][idx]
                != (TagTarget {
                    object_index: obj,
                    tag_index: idx,
                })
            {
                continue;
            }
            if !symbol_db.args.allow_undefined {
                for &symbol_offset in &input.tag_symbol_indices {
                    let sym = &input.symbols[symbol_offset];
                    if sym.index as usize == idx
                        && sym.is_undefined()
                        && !sym.is_weak()
                        && !sym.is_explicit_name()
                    {
                        bail!(
                            "{}: undefined symbol: {name}",
                            symbol_db.file(input.file_id)
                        );
                    }
                }
            }
            let ty = convert_tag_ty(obj, ty)?;
            let index = if let Some(&(index, prev_ty)) = shared.get(&(module, name)) {
                ensure!(
                    ty == prev_ty,
                    "Wasm tag import type mismatch for {module}.{name}"
                );
                index
            } else {
                let index = u32::try_from(imports.len()).context("too many Wasm tag imports")?;
                imports.push(OutputImport {
                    module,
                    name,
                    entity: OutputImportEntity::Tag(ty),
                });
                shared.insert((module, name), (index, ty));
                index
            };
            output_indices[obj][idx] = index;
        }
    }

    // Assign output indices for the local tags.
    let mut tags = Vec::new();
    for (obj, input) in inputs.iter().enumerate() {
        for (idx, &ty) in input.tags.iter().enumerate() {
            let local = input.tag_imports.len() + idx;
            output_indices[obj][local] =
                u32::try_from(imports.len() + tags.len()).context("too many Wasm tags")?;
            tags.push(convert_tag_ty(obj, ty)?);
        }
    }

    // Save the built output indices into the input maps.
    for (obj, target_map) in targets.iter().enumerate() {
        maps[obj].tag_indices = target_map
            .iter()
            .map(|target| {
                output_indices[target.object_index]
                    .get(target.tag_index)
                    .copied()
                    .context("Wasm tag definition index out of range")
            })
            .collect::<Result<_>>()?;
    }
    Ok((tags, imports))
}

fn is_requested_linker_export(indices: &LinkerDefinedIndices, name: &str) -> bool {
    indices
        .requested_exports
        .iter()
        .any(|&sym| <&str>::from(sym) == name)
}

/// Export symbols requested via `--export` and `--export-if-defined`.
fn ensure_force_exports<'data>(
    exports: &mut Vec<OutputExport<'data>>,
    layout_inputs: &[WasmObjectLayoutInput<'data>],
    object_index_maps: &[WasmObjectIndexMap],
    symbol_db: &SymbolDb<'data, Wasm>,
    indices: &LinkerDefinedIndices,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
    dynamic_data: &[DynamicExport<'data>],
    force_data: &[DynamicExport<'data>],
) -> Result<()> {
    for &known in &indices.requested_exports {
        if try_export_linker_defined(exports, known, indices) {
            continue;
        }
        let name = <&str>::from(known);
        if symbol_db
            .args
            .required_export_symbols
            .iter()
            .any(|required| required == name)
        {
            bail!("symbol exported via --export not found: {name}");
        }
    }

    for name in symbol_db.args.force_export_symbol_names() {
        if is_requested_linker_export(indices, name) {
            continue;
        }
        let required = symbol_db.args.required_export_symbols.contains(name);
        let Some(symbol_id) =
            symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name.as_bytes()))
        else {
            if required {
                bail!("symbol exported via --export not found: {name}");
            }
            continue;
        };
        let def_id = symbol_db.definition(symbol_id);
        let def_file_id = symbol_db.file_id_for_symbol(def_id);

        let Some(&def_obj_idx) = file_id_to_index.get(&def_file_id) else {
            if required {
                bail!("symbol exported via --export not found: {name}");
            }
            continue;
        };
        let def_input = &layout_inputs[def_obj_idx];
        let symbol_offset = def_input.symbol_id_range.id_to_offset(def_id);
        let def_sym = &def_input.symbols[symbol_offset];
        if def_sym.is_undefined() {
            if required {
                bail!("symbol exported via --export not found: {name}");
            }
            continue;
        }

        let index_map = object_index_maps
            .get(def_obj_idx)
            .context("missing Wasm object index map for --export symbol definition")?;
        let export_name = core::str::from_utf8(symbol_db.symbol_name(def_id)?.bytes())
            .context("invalid UTF-8 in Wasm --export symbol name")?;

        match def_sym.kind {
            object::wasm::SYM_TYPE_FUNCTION => {
                let index =
                    remap_wasm_index(&index_map.function_indices, def_sym.index, "function")?;
                push_export(exports, export_name, wasmparser::ExternalKind::Func, index);
            }
            object::wasm::SYM_TYPE_GLOBAL => {
                let index = remap_wasm_index(&index_map.global_indices, def_sym.index, "global")?;
                push_export(
                    exports,
                    export_name,
                    wasmparser::ExternalKind::Global,
                    index,
                );
            }
            object::wasm::SYM_TYPE_EVENT => {
                let index = remap_wasm_index(&index_map.tag_indices, def_sym.index, "tag")?;
                push_export(exports, export_name, wasmparser::ExternalKind::Tag, index);
            }
            object::wasm::SYM_TYPE_DATA => {
                let index = exported_data_global_index(
                    indices,
                    dynamic_data,
                    force_data,
                    def_obj_idx,
                    symbol_offset,
                )
                .with_context(|| {
                    format!("Wasm --export data symbol `{name}` has no address global")
                })?;
                push_export(
                    exports,
                    export_name,
                    wasmparser::ExternalKind::Global,
                    index,
                );
            }
            _ => {
                bail!(
                    "Wasm --export of non-function/non-global symbols is not yet supported: {name}"
                );
            }
        }
    }
    Ok(())
}

fn wasm_name_inputs<'data>(
    indices: &LinkerDefinedIndices,
    got_mem: &GotMem,
    got_func: &GotFunc,
    layout_inputs: &[WasmObjectLayoutInput<'data>],
    demangle: bool,
    module_name: String,
) -> WasmNameInputs<'data> {
    let got_mem_sources = got_mem
        .entries
        .iter()
        .map(|entry| match entry.def {
            GotMemDef::Object {
                object_index,
                symbol_offset,
            } => {
                let name = layout_inputs.get(object_index).and_then(|input| {
                    input
                        .symbols
                        .get(symbol_offset)
                        .and_then(|sym| wasm_symbol_name_str(input.data, sym))
                });
                WasmGotMemSource::Symbol(name)
            }
            GotMemDef::LinkerDefined(known) => WasmGotMemSource::LinkerDefined(known),
        })
        .collect();
    let got_func_names = got_func
        .entries
        .iter()
        .map(|entry| {
            layout_inputs.get(entry.object_index).and_then(|input| {
                input
                    .symbols
                    .get(entry.symbol_offset)
                    .and_then(|sym| wasm_symbol_name_str(input.data, sym))
            })
        })
        .collect();
    WasmNameInputs {
        module_name,
        demangle,
        memory_base_global: indices.memory_base_global,
        table_base_global: indices.table_base_global,
        stack_pointer_global: indices.stack_pointer_global,
        tls_base_global: indices.tls_base_global,
        tls_size_global: indices.tls_size_global,
        tls_align_global: indices.tls_align_global,
        call_ctors_func: indices.call_ctors_func,
        init_tls_func: indices.init_tls_func,
        init_memory_func: indices.init_memory_func,
        data_address_globals: indices.data_address_globals.clone(),
        got_mem_global_base: indices.got_mem_global_base,
        got_func_global_base: indices.got_func_global_base,
        got_mem: got_mem_sources,
        got_func_names,
    }
}

/// A symbol exported by `--export-dynamic`.
struct DynamicExport<'data> {
    name: &'data str,
    object_index: usize,
    symbol_offset: usize,
}

#[derive(Default)]
struct DynamicExports<'data> {
    /// Functions and globals.
    direct: Vec<DynamicExport<'data>>,
    /// Data symbols. Like wasm-ld, each is exported as an immutable i32 global holding its
    /// address.
    data: Vec<DynamicExport<'data>>,
    /// Like wasm-ld, the mutable `__stack_pointer` is only exported with `mutable-globals`.
    stack_pointer: bool,
}

/// Collect symbols to export for `--export-dynamic`, in input order.
fn collect_dynamic_exports<'data>(
    layout_inputs: &[WasmObjectLayoutInput<'data>],
    symbol_db: &SymbolDb<'data, Wasm>,
) -> Result<DynamicExports<'data>> {
    let mut exports = DynamicExports::default();
    if !symbol_db.args.export_dynamic {
        return Ok(exports);
    }
    let mut used_features = if symbol_db.args.features.is_none() {
        collect_target_feature_sets(layout_inputs)?.0
    } else {
        HashSet::new()
    };
    apply_explicit_features(
        &mut used_features,
        &symbol_db.args.extra_features,
        symbol_db.args.features.as_deref(),
    );
    exports.stack_pointer = used_features.contains("mutable-globals");
    for (object_index, input) in layout_inputs.iter().enumerate() {
        for (symbol_offset, sym) in input.symbols.iter().enumerate() {
            let symbol_id = input.symbol_id_range.offset_to_id(symbol_offset);
            if !is_dynamic_export_candidate(sym, symbol_id, symbol_db) {
                continue;
            }
            let name = core::str::from_utf8(symbol_db.symbol_name(symbol_id)?.bytes())
                .context("invalid UTF-8 in Wasm --export-dynamic symbol name")?;
            if name.is_empty() {
                continue;
            }
            let export = DynamicExport {
                name,
                object_index,
                symbol_offset,
            };
            if sym.kind == object::wasm::SYM_TYPE_DATA {
                exports.data.push(export);
            } else {
                exports.direct.push(export);
            }
        }
    }
    Ok(exports)
}

fn collect_force_data_exports<'data>(
    layout_inputs: &[WasmObjectLayoutInput<'data>],
    symbol_db: &SymbolDb<'data, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
    dynamic_exports: &DynamicExports<'data>,
) -> Result<Vec<DynamicExport<'data>>> {
    let mut exports = Vec::new();
    for name in symbol_db.args.force_export_symbol_names() {
        if WasmLinkerSymbol::parse(name).is_some() {
            continue;
        }
        let Some(symbol_id) =
            symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name.as_bytes()))
        else {
            continue;
        };
        let def_id = symbol_db.definition(symbol_id);
        let def_file_id = symbol_db.file_id_for_symbol(def_id);
        let Some(&object_index) = file_id_to_index.get(&def_file_id) else {
            continue;
        };
        let input = &layout_inputs[object_index];
        let symbol_offset = input.symbol_id_range.id_to_offset(def_id);
        let sym = &input.symbols[symbol_offset];
        if sym.is_undefined() || sym.kind != object::wasm::SYM_TYPE_DATA {
            continue;
        }
        let already = dynamic_exports
            .data
            .iter()
            .chain(exports.iter())
            .any(|export| {
                export.object_index == object_index && export.symbol_offset == symbol_offset
            });
        if already {
            continue;
        }
        let export_name = core::str::from_utf8(symbol_db.symbol_name(def_id)?.bytes())
            .context("invalid UTF-8 in Wasm --export symbol name")?;
        exports.push(DynamicExport {
            name: export_name,
            object_index,
            symbol_offset,
        });
    }
    Ok(exports)
}

fn exported_data_global_index(
    indices: &LinkerDefinedIndices,
    dynamic_data: &[DynamicExport<'_>],
    force_data: &[DynamicExport<'_>],
    object_index: usize,
    symbol_offset: usize,
) -> Option<u32> {
    let find = |exports: &[DynamicExport<'_>], base: Option<u32>| {
        let position = exports.iter().position(|export| {
            export.object_index == object_index && export.symbol_offset == symbol_offset
        })?;
        base.map(|base| base + position as u32)
    };
    find(force_data, indices.force_data_global_base)
        .or_else(|| find(dynamic_data, indices.dynamic_data_global_base))
}

fn fill_data_export_global_inits(
    layout: &mut WasmLayout<'_>,
    global_import_count: u32,
    base: Option<u32>,
    exports: &[DynamicExport<'_>],
    what: &str,
) -> Result {
    let Some(base) = base else {
        return Ok(());
    };
    let defined_slot = (base - global_import_count) as usize;
    for (i, export) in exports.iter().enumerate() {
        let sym = layout.per_object_symbols[export.object_index][export.symbol_offset];
        let addr = layout.object_index_maps[export.object_index]
            .data_addresses
            .get(export.symbol_offset)
            .copied()
            .with_context(|| format!("{what} missing data address for definition"))?;
        ensure!(
            !matches!(addr, WasmDataAddress::Missing),
            "{what} data symbol `{}` has no address",
            export.name
        );
        let value = if sym.flags.contains(object::wasm::SYM_TLS) {
            tls_reloc_value(addr, layout.tls_base, 0)?
        } else {
            memory_address_base(addr)?.unwrap_or(0)
        };
        let global_slot = defined_slot + i;
        let global = layout
            .globals
            .get_mut(global_slot)
            .with_context(|| format!("{what} global slot {global_slot} out of range"))?;
        global.init_expr_body = Cow::Owned(encode_i32_const_u32(value));
    }
    Ok(())
}

/// Export symbols requested via `--export-dynamic`. Runs after the entry and `--export`, which win
/// name clashes.
fn ensure_dynamic_exports<'data>(
    layout: &mut WasmLayout<'data>,
    indices: &LinkerDefinedIndices,
    dynamic_exports: &DynamicExports<'data>,
) -> Result {
    if dynamic_exports.stack_pointer {
        try_export_linker_defined(&mut layout.exports, WasmLinkerSymbol::StackPointer, indices);
    }
    for export in &dynamic_exports.direct {
        let sym = &layout.per_object_symbols[export.object_index][export.symbol_offset];
        let index_map = &layout.object_index_maps[export.object_index];
        let (kind, index) = match sym.kind {
            object::wasm::SYM_TYPE_FUNCTION => (
                wasmparser::ExternalKind::Func,
                index_map.output_function_index(export.symbol_offset, sym)?,
            ),
            object::wasm::SYM_TYPE_GLOBAL => (
                wasmparser::ExternalKind::Global,
                remap_wasm_index(&index_map.global_indices, sym.index, "global")?,
            ),
            object::wasm::SYM_TYPE_EVENT => (
                wasmparser::ExternalKind::Tag,
                remap_wasm_index(&index_map.tag_indices, sym.index, "tag")?,
            ),
            other => bail!("unexpected --export-dynamic symbol kind {other:?}"),
        };
        push_export(&mut layout.exports, export.name, kind, index);
    }
    if let Some(base) = indices.dynamic_data_global_base {
        for (i, export) in dynamic_exports.data.iter().enumerate() {
            push_export(
                &mut layout.exports,
                export.name,
                wasmparser::ExternalKind::Global,
                base + i as u32,
            );
        }
    }
    Ok(())
}

fn build_output_module_layout<'data, 'files>(
    groups: &'files mut [layout::GroupState<'data, Wasm>],
    symbol_db: &crate::symbol_db::SymbolDb<'data, Wasm>,
) -> Result<WasmLayout<'data>>
where
    'data: 'files,
{
    timing_phase!("Build Wasm module layout");

    if symbol_db.args.import_table && symbol_db.args.export_table {
        bail!("--import-table and --export-table may not be used together");
    }

    let mut layout_inputs = {
        timing_phase!("Collect Wasm object layout inputs");
        let handed_off: Vec<_> = groups
            .iter_mut()
            .flat_map(|group| group.files.iter_mut())
            .filter_map(|file| match file {
                layout::FileLayoutState::Object(object) => {
                    Some(object.format_specific.take_decoded_code_data())
                }
                _ => None,
            })
            .collect();

        let objects_and_states: Vec<_> = layout::objects_iter(groups)
            .map(|state| (&state.object, &state.format_specific))
            .collect();
        ensure!(
            objects_and_states.len() == handed_off.len(),
            "Wasm layout input count does not match taken code/data count"
        );
        objects_and_states
            .par_iter()
            .zip(handed_off.into_par_iter())
            .map(|((object, state), decoded)| {
                verbose_timing_phase!("Collect Wasm object layout input");
                WasmObjectLayoutInput::from_file(object, state, decoded)
            })
            .collect::<Result<Vec<_>>>()?
    };

    if symbol_db.args.shared_memory {
        validate_shared_memory_features(&layout_inputs, symbol_db)?;
    }

    let file_id_to_index = layout_file_id_to_index(&layout_inputs);
    let mut import_resolutions =
        resolve_cross_object_imports(&layout_inputs, symbol_db, &file_id_to_index)?;
    let has_init_funcs = layout_inputs
        .iter()
        .any(|input| !input.init_funcs.is_empty());
    let dynamic_exports = collect_dynamic_exports(&layout_inputs, symbol_db)?;
    let force_data_exports = collect_force_data_exports(
        &layout_inputs,
        symbol_db,
        &file_id_to_index,
        &dynamic_exports,
    )?;

    let (indices, reloc_scan, shared_imports) = setup_got_mem_and_indices(
        &layout_inputs,
        &mut import_resolutions,
        symbol_db,
        &file_id_to_index,
        has_init_funcs,
        u32::try_from(dynamic_exports.data.len()).context("too many Wasm data exports")?,
        u32::try_from(force_data_exports.len()).context("too many Wasm --export data symbols")?,
    )?;
    let got_mem = &reloc_scan.got_mem;
    let got_func = &reloc_scan.got_func;
    let merged = merge_live_output_types(&layout_inputs, &import_resolutions, &indices)?;
    let index_bases = allocate_wasm_object_index_bases(&layout_inputs, &shared_imports, &indices)?;
    let mut object_index_maps = {
        timing_phase!("Build per-object Wasm index maps");
        layout_inputs
            .par_iter_mut()
            .zip(import_resolutions.par_iter())
            .enumerate()
            .map(|(obj_idx, (input, resolutions))| {
                verbose_timing_phase!("Build Wasm object index map");
                let index_map = input.build_object_index_map(
                    obj_idx,
                    index_bases[obj_idx],
                    resolutions,
                    &index_bases,
                    &indices,
                    &shared_imports,
                    &merged.object_type_indices[obj_idx],
                )?;
                classify_code_relocations(&mut input.function_bodies, &input.code_relocations);
                for body in &mut input.function_bodies {
                    body.object_index = obj_idx;
                }
                Ok(index_map)
            })
            .collect::<Result<Vec<_>>>()?
    };

    let (tags, tag_imports) = layout_tags(
        &layout_inputs,
        &mut object_index_maps,
        symbol_db,
        &file_id_to_index,
    )?;

    let linker_memory = layout_inputs
        .iter()
        .any(|input| !input.memory_imports.is_empty() || !input.memories.is_empty());
    let stack_size = symbol_db.args.z_stack_size;
    let stack_first = symbol_db.args.stack_first;
    let initial_heap = symbol_db.args.initial_heap;
    let initial_memory = symbol_db.args.initial_memory;
    let max_memory = symbol_db.args.max_memory;
    let no_growable_memory = symbol_db.args.no_growable_memory;
    let shared_memory = symbol_db.args.shared_memory;
    let import_memory = symbol_db.args.memory_import();
    let export_memory = &symbol_db.args.export_memory;

    if stack_size > 0 {
        ensure_stack_size_aligned(stack_size)?;
    }
    let mut layout = WasmLayout {
        tags,
        memory_base: if linker_memory || indices.memory_base_init == LINKER_MEMORY_BASE {
            LINKER_MEMORY_BASE
        } else {
            0
        },
        table_base: symbol_db.args.table_base,
        shared_memory_tls: indices.shared_memory_tls,
        tls_align: u32::from(indices.shared_memory_tls),
        check_features: symbol_db.args.check_features,
        ..WasmLayout::default()
    };
    let data_start = data_start_address(
        stack_first,
        stack_size,
        symbol_db.args.global_base,
        layout.memory_base,
    )?;
    let mut memory_cursor = data_start;
    {
        timing_phase!("Merge Wasm object layouts");
        let n_objects = object_index_maps.len();
        layout.object_index_maps = object_index_maps;
        layout.per_object_symbols.reserve(n_objects);
        layout.per_object_data.reserve(n_objects);
        layout.object_data_layouts.reserve(n_objects);
        layout.object_code_relocations.reserve(n_objects);
        layout.object_data_relocations.reserve(n_objects);

        {
            timing_phase!("Merge Wasm section lists");
            layout.output_types = merged.types;
            layout.imports = shared_imports.to_output_imports(&merged.object_type_indices)?;
            layout.imports.extend(tag_imports);
            for (input, index_map) in layout_inputs
                .iter_mut()
                .zip(layout.object_index_maps.iter())
            {
                for &local_type_index in &input.module_functions {
                    layout.function_type_indices.push(remap_wasm_index(
                        &index_map.type_indices,
                        local_type_index,
                        "type",
                    )?);
                }
                layout.globals.append(&mut input.globals);
                layout.exports.extend(input.remapped_exports(index_map)?);
                layout.memories.extend(input.memories.iter().copied());
                layout
                    .unsupported_output
                    .append(&mut input.unsupported_output);
            }
        }
        {
            timing_phase!("Merge Wasm function bodies");
            let n_bodies = layout_inputs
                .iter()
                .map(|input| input.function_bodies.len())
                .sum();
            layout.function_bodies.reserve(n_bodies);
            for input in &mut layout_inputs {
                layout.function_bodies.append(&mut input.function_bodies);
            }
        }
        {
            timing_phase!("Apply Wasm GOT index maps");
            apply_got_to_index_maps(
                layout
                    .object_index_maps
                    .iter_mut()
                    .map(|map| &mut map.got_mem_globals),
                got_mem,
            );
            apply_got_to_index_maps(
                layout
                    .object_index_maps
                    .iter_mut()
                    .map(|map| &mut map.got_func_globals),
                got_func,
            );
            fill_function_symbol_redirects(
                &mut layout.object_index_maps,
                &layout_inputs,
                symbol_db,
                &file_id_to_index,
            );
        }
        {
            for input in &layout_inputs {
                layout.per_object_symbols.push(input.symbols);
                layout.per_object_data.push(input.data);
            }
        }
        {
            timing_phase!("Layout Wasm data segments");
            let n_objects = layout_inputs.len();
            layout.object_data_layouts = (0..n_objects).map(|_| Vec::new()).collect();
            for (obj_idx, input) in layout_inputs.iter().enumerate() {
                layout.object_data_layouts[obj_idx] = layout_object_data(
                    input,
                    &layout.object_index_maps[obj_idx],
                    &mut memory_cursor,
                    false,
                    shared_memory,
                    None,
                )?;
            }
            if layout_inputs.iter().any(input_has_tls_segments) {
                if layout.shared_memory_tls {
                    layout.tls_align = u32::try_from(max_tls_alignment(&layout_inputs).value())
                        .context("Wasm TLS alignment overflow")?;
                    layout.tls_base = 0;
                    let mut tls_cursor = 0u32;
                    for (obj_idx, input) in layout_inputs.iter().enumerate() {
                        let tls_segments = layout_object_data(
                            input,
                            &layout.object_index_maps[obj_idx],
                            &mut memory_cursor,
                            true,
                            false,
                            Some(&mut tls_cursor),
                        )?;
                        layout.object_data_layouts[obj_idx].extend(tls_segments);
                    }
                    layout.tls_size = tls_cursor;
                    // The main thread exists before any code that could allocate its block runs,
                    // so reserve it in static memory.
                    let tls_align = max_tls_alignment(&layout_inputs);
                    memory_cursor = u32::try_from(tls_align.align_up(u64::from(memory_cursor)))
                        .context("Wasm TLS alignment overflow")?;
                    layout.main_thread_tls = Some(memory_cursor);
                    memory_cursor = memory_cursor
                        .checked_add(layout.tls_size)
                        .context("Wasm TLS block overflow")?;
                } else {
                    let tls_align = max_tls_alignment(&layout_inputs);
                    memory_cursor = u32::try_from(tls_align.align_up(u64::from(memory_cursor)))
                        .context("Wasm TLS alignment overflow")?;
                    layout.tls_base = memory_cursor;
                    for (obj_idx, input) in layout_inputs.iter().enumerate() {
                        let tls_segments = layout_object_data(
                            input,
                            &layout.object_index_maps[obj_idx],
                            &mut memory_cursor,
                            true,
                            false,
                            None,
                        )?;
                        layout.object_data_layouts[obj_idx].extend(tls_segments);
                    }
                }
            } else {
                layout.tls_base = data_start;
            }
            for input in &mut layout_inputs {
                layout
                    .object_code_relocations
                    .push(std::mem::take(&mut input.code_relocations));
                layout
                    .object_data_relocations
                    .push(std::mem::take(&mut input.data_relocations));
            }
        }
    }

    {
        timing_phase!("Remap Wasm data segment immediates");
        layout.code_references_data_segment = remap_data_segment_immediates(
            &mut layout.function_bodies,
            &mut layout.object_code_relocations,
            &layout.object_data_layouts,
        )?;
    }

    let init_function_calls =
        collect_sorted_init_function_calls(&layout_inputs, &layout.object_index_maps)?;
    let call_ctors_body = indices
        .call_ctors_func
        .map(|_| encode_call_sequence_body(&init_function_calls));

    let entry = resolve_entry_function(
        &layout_inputs,
        &layout.object_index_maps,
        symbol_db,
        &file_id_to_index,
    )?;

    {
        timing_phase!("Wasm linker-defined symbols and data addresses");
        let init_memory_flag = if indices.init_memory_func.is_some() {
            memory_cursor = u32::try_from(u64::from(memory_cursor).next_multiple_of(4))
                .context("Wasm init-memory flag alignment overflow")?;
            let flag = memory_cursor;
            memory_cursor = memory_cursor
                .checked_add(4)
                .context("Wasm init-memory flag overflow")?;
            Some(flag)
        } else {
            None
        };

        // wasm-ld always defines a linear memory for executables.
        if layout.memories.is_empty() {
            layout
                .memories
                .push(linker_output_memory_type(&layout_inputs, shared_memory));
        }

        // Input objects may export their own memory. We publish at most one, under our own name,
        // so inherited exports always go, whatever the flags.
        strip_memory_exports(&mut layout.exports);
        // Exported by default; --import-memory suppresses that unless --export-memory is passed.
        if import_memory.is_none() || export_memory.is_some() {
            push_memory_export(&mut layout.exports, symbol_db.args.memory_export_name());
        }

        layout.data_end = memory_cursor;
        let initial_pages = ensure_memory_covers(
            &mut layout,
            stack_size,
            stack_first,
            initial_heap,
            initial_memory,
            max_memory,
            no_growable_memory,
            shared_memory,
        )?;
        // wasm-ld only defines `__heap_end` when linear memory exists (end of `memory.initial`).
        let heap_end = if layout.memories.is_empty() {
            None
        } else {
            Some(heap_end_from_initial_pages(initial_pages)?)
        };
        if let Some((module, name)) = import_memory {
            import_output_memory(&mut layout, module, name);
        }
        let data_end = layout.data_end;
        compute_data_addresses(
            &mut layout.object_index_maps,
            &layout.per_object_symbols,
            &layout.object_data_layouts,
            &layout_inputs,
            symbol_db,
            &file_id_to_index,
            data_start,
            data_end,
            stack_size,
            heap_end,
            stack_first,
        )?;
        let tls_pointer_fixups = collect_tls_pointer_fixups(&layout)?;
        let tls_got_fixups = match indices.got_mem_global_base {
            Some(got_base) => collect_tls_got_fixups(&layout, got_mem, got_base)?,
            None => Vec::new(),
        };
        if !tls_pointer_fixups.is_empty() {
            indices
                .tls_base_global
                .context("shared-memory TLS pointer relocation is missing __tls_base")?;
            indices
                .init_tls_func
                .context("shared-memory TLS pointer relocation is missing __wasm_init_tls")?;
        }
        if !tls_got_fixups.is_empty() {
            indices
                .tls_base_global
                .context("shared-memory TLS GOT is missing __tls_base")?;
            indices
                .init_tls_func
                .context("shared-memory TLS GOT is missing __wasm_init_tls")?;
        }
        emit_reserved_linker_definitions(
            &mut layout,
            &indices,
            call_ctors_body,
            init_memory_flag,
            &tls_pointer_fixups,
            &tls_got_fixups,
        )?;
        fill_got_mem_inits(
            &mut layout,
            &indices,
            got_mem,
            data_start,
            data_end,
            stack_size,
            heap_end,
            stack_first,
        )?;
        fill_exported_data_global_inits(
            &mut layout,
            &indices,
            data_start,
            data_end,
            stack_size,
            heap_end,
            stack_first,
        )?;
        fill_data_export_global_inits(
            &mut layout,
            indices.global_import_count,
            indices.dynamic_data_global_base,
            &dynamic_exports.data,
            "--export-dynamic",
        )?;
        fill_data_export_global_inits(
            &mut layout,
            indices.global_import_count,
            indices.force_data_global_base,
            &force_data_exports,
            "--export",
        )?;
        fill_stack_pointer_init(&mut layout, &indices, stack_size, stack_first)?;
        if let Some(entry) = entry.as_ref() {
            push_export(
                &mut layout.exports,
                entry.export_name,
                wasmparser::ExternalKind::Func,
                entry.function_index,
            );
        }
        if layout.shared_memory_tls {
            if let Some(index) = indices.tls_size_global {
                push_export(
                    &mut layout.exports,
                    "__tls_size",
                    wasmparser::ExternalKind::Global,
                    index,
                );
            }
            if let Some(index) = indices.tls_align_global {
                push_export(
                    &mut layout.exports,
                    "__tls_align",
                    wasmparser::ExternalKind::Global,
                    index,
                );
            }
            if let Some(index) = indices.init_tls_func {
                push_export(
                    &mut layout.exports,
                    "__wasm_init_tls",
                    wasmparser::ExternalKind::Func,
                    index,
                );
            }
        }
        ensure_force_exports(
            &mut layout.exports,
            &layout_inputs,
            &layout.object_index_maps,
            symbol_db,
            &indices,
            &file_id_to_index,
            &dynamic_exports.data,
            &force_data_exports,
        )?;
        ensure_dynamic_exports(&mut layout, &indices, &dynamic_exports)?;
        if should_wrap_command_exports(has_init_funcs, &layout_inputs, &layout.exports)
            && let Some(ctors) = indices.call_ctors_func
        {
            wrap_command_exports(&mut layout, ctors)?;
        }
    }
    {
        timing_phase!("Finalize Wasm indirect function table");
        let weak_undef_funcs: HashSet<u32> = indices
            .weak_undef_stubs
            .iter()
            .map(|s| s.function_index)
            .collect();
        finalize_indirect_function_table(
            &mut layout,
            &layout_inputs,
            &reloc_scan.table_index_symbol_indices,
            reloc_scan.needs_table || symbol_db.args.export_table,
            &weak_undef_funcs,
            symbol_db.args.growable_table,
            symbol_db.args.import_table,
        )?;
        if symbol_db.args.export_table {
            ensure!(
                layout.tables.len() == 1,
                "expected one indirect function table for --export-table"
            );
            export_indirect_function_table(&mut layout.exports)?;
        }
        // GOT.func inits need table slots assigned above.
        fill_got_func_inits(&mut layout, &indices, got_func, &layout_inputs)?;
    }
    let emit_name = symbol_db.args.emit_stripped_section("name");
    let emit_target_features = symbol_db
        .args
        .emit_stripped_section(object::wasm::TARGET_FEATURES_SECTION_NAME);
    if emit_name {
        layout.name_inputs = wasm_name_inputs(
            &indices,
            got_mem,
            got_func,
            &layout_inputs,
            symbol_db.args.common().demangle,
            symbol_db.args.module_name(),
        );
    }
    layout.target_feature_inputs = layout_inputs
        .iter()
        .flat_map(|input| {
            input
                .target_features
                .iter()
                .copied()
                .map(|feature| WasmInputTargetFeature {
                    file_id: input.file_id,
                    feature,
                })
        })
        .collect();
    layout.extra_features = &symbol_db.args.extra_features;
    layout.features = symbol_db.args.features.as_deref();
    if !symbol_db.args.should_strip_debug() {
        layout.debug_sections = layout_inputs
            .iter()
            .enumerate()
            .flat_map(|(object_index, input)| {
                input
                    .debug_sections
                    .iter()
                    .copied()
                    .map(move |mut section| {
                        section.object_index = object_index;
                        section
                    })
            })
            .collect();
    }
    {
        timing_phase!("Compute Wasm code/data section sizes");
        layout.code_section_size = compute_code_section_size(&layout.function_bodies);
        layout.data_section_size = compute_data_section_size(&layout.object_data_layouts);
    }
    let encoded_metadata =
        crate::wasm_writer::encode_metadata_sections(&layout, emit_name, emit_target_features)?;
    layout.encoded_metadata = encoded_metadata;
    Ok(layout)
}

/// Assign indirect-call table slots and synthesize `table` / `element` sections.
fn finalize_indirect_function_table(
    layout: &mut WasmLayout<'_>,
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    table_index_symbol_indices: &[Vec<usize>],
    needs_table: bool,
    weak_undef_funcs: &HashSet<u32>,
    growable_table: bool,
    import_table: bool,
) -> Result {
    if !needs_table {
        return Ok(());
    }
    let table_base = layout.table_base;

    // Collect output function indices that must appear in the table.
    let mut needed: Vec<u32> = Vec::new();
    let mut seen = HashSet::new();

    for (obj_idx, (input, sym_indices)) in layout_inputs
        .iter()
        .zip(table_index_symbol_indices.iter())
        .enumerate()
    {
        let index_map = &layout.object_index_maps[obj_idx];
        for &sym_idx in sym_indices {
            let sym = input
                .symbols
                .get(sym_idx)
                .with_context(|| format!("table index relocation symbol {sym_idx} out of range"))?;
            ensure!(
                sym.kind == object::wasm::SYM_TYPE_FUNCTION,
                "R_WASM_TABLE_INDEX_* references non-function symbol"
            );
            let func_out = index_map.output_function_index(sym_idx, sym)?;
            if weak_undef_funcs.contains(&func_out) {
                continue;
            }
            if seen.insert(func_out) {
                needed.push(func_out);
            }
        }
    }

    let max_func = layout
        .object_index_maps
        .iter()
        .flat_map(|m| m.function_indices.iter().copied())
        .filter(|&idx| idx != WASM_DEAD_INDEX)
        .max()
        .unwrap_or(0);
    let mut slots_by_func = vec![u32::MAX; max_func as usize + 1];

    for &func_out in weak_undef_funcs {
        if (func_out as usize) < slots_by_func.len() {
            slots_by_func[func_out as usize] = 0;
        }
    }

    let mut element_functions = Vec::with_capacity(needed.len());
    for (i, &func_out) in needed.iter().enumerate() {
        let slot = table_base
            .checked_add(u32::try_from(i).context("too many Wasm indirect functions")?)
            .context("Wasm indirect function table index overflow")?;
        ensure!(
            (func_out as usize) < slots_by_func.len(),
            "output function index {func_out} out of range for table slots"
        );
        slots_by_func[func_out as usize] = slot;
        element_functions.push(func_out);
    }

    let mut initial = u64::from(table_base)
        .checked_add(
            u64::try_from(element_functions.len()).context("too many Wasm indirect functions")?,
        )
        .context("Wasm indirect function table size overflow")?;
    for input in layout_inputs {
        for imp in &input.table_imports {
            initial = initial.max(imp.initial);
            ensure!(
                imp.element_type.is_func_ref(),
                "only funcref table imports are supported (got {:?})",
                imp.element_type
            );
        }
    }

    let maximum = if import_table || growable_table {
        None
    } else {
        Some(initial)
    };
    let table = wasmparser::TableType {
        element_type: wasmparser::RefType::FUNCREF,
        initial,
        maximum,
        shared: false,
        table64: false,
    };
    layout.element_functions = element_functions;
    layout.function_table_slots = slots_by_func;
    if import_table {
        import_indirect_function_table(layout, table);
    } else {
        layout.tables = vec![table];
    }

    Ok(())
}

/// Imports the indirect function table as `env.__indirect_function_table`.
fn import_indirect_function_table(layout: &mut WasmLayout<'_>, table: wasmparser::TableType) {
    let import = OutputImport {
        module: TABLE_IMPORT_MODULE,
        name: INDIRECT_FUNCTION_TABLE_NAME,
        entity: OutputImportEntity::Table(table),
    };
    let insert_at = layout
        .imports
        .iter()
        .position(|existing| !matches!(existing.entity, OutputImportEntity::Memory(_)))
        .unwrap_or(layout.imports.len());
    layout.imports.insert(insert_at, import);
}

fn is_memory_addr_relocation(ty: object::wasm::RelocationType) -> bool {
    matches!(
        ty,
        object::wasm::R_WASM_MEMORY_ADDR_LEB
            | object::wasm::R_WASM_MEMORY_ADDR_SLEB
            | object::wasm::R_WASM_MEMORY_ADDR_I32
            | object::wasm::R_WASM_MEMORY_ADDR_REL_SLEB
            | object::wasm::R_WASM_MEMORY_ADDR_TLS_SLEB
    )
}

fn is_supported_data_relocation(ty: object::wasm::RelocationType) -> bool {
    is_memory_addr_relocation(ty)
        || matches!(
            ty,
            object::wasm::R_WASM_FUNCTION_INDEX_I32
                | object::wasm::R_WASM_FUNCTION_INDEX_LEB
                | object::wasm::R_WASM_TABLE_INDEX_I32
                | object::wasm::R_WASM_TABLE_INDEX_SLEB
                | object::wasm::R_WASM_TABLE_NUMBER_LEB
                | object::wasm::R_WASM_GLOBAL_INDEX_I32
                | object::wasm::R_WASM_GLOBAL_INDEX_LEB
                | object::wasm::R_WASM_TYPE_INDEX_LEB
        )
}

fn data_relocations_are_supported(relocs: &[object::wasm::Relocation]) -> bool {
    relocs
        .iter()
        .all(|reloc| is_supported_data_relocation(reloc.r_type))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WasmDataAddress {
    /// Segment was GC'd, or the symbol has no placement. Memory relocations write 0.
    #[default]
    Missing,
    Placed(u32),
    /// Segment is in the output but has no linear address.
    Passive,
    /// Offset from the start of the shared-memory TLS block.
    TlsOffset(u32),
}

const PASSIVE_DATA_RELOC_ERROR: &str =
    "relocation to a Wasm passive data segment is not supported yet";

const SHARED_TLS_RELOC_ERROR: &str =
    "relocation to a shared-memory TLS symbol is not supported yet";

const SHARED_TLS_TEMPLATE_RELOC_ERROR: &str = "only R_WASM_MEMORY_ADDR_I32 relocations to a TLS symbol are supported in a shared-memory TLS template";

fn memory_address_base(addr: WasmDataAddress) -> Result<Option<u32>> {
    match addr {
        WasmDataAddress::Placed(value) => Ok(Some(value)),
        WasmDataAddress::Missing => Ok(None),
        WasmDataAddress::Passive => bail!("{PASSIVE_DATA_RELOC_ERROR}"),
        WasmDataAddress::TlsOffset(_) => bail!("{SHARED_TLS_RELOC_ERROR}"),
    }
}

pub(crate) fn deferred_tls_template_pointer(
    index_map: &WasmObjectIndexMap,
    reloc: &object::wasm::Relocation,
) -> Result<Option<i32>> {
    let Some(addr) = index_map
        .data_addresses
        .get(reloc.r_index as usize)
        .copied()
    else {
        return Ok(None);
    };
    if !matches!(addr, WasmDataAddress::TlsOffset(_)) {
        return Ok(None);
    }
    if reloc.r_type != object::wasm::R_WASM_MEMORY_ADDR_I32 {
        if is_memory_addr_relocation(reloc.r_type) {
            bail!("{SHARED_TLS_TEMPLATE_RELOC_ERROR}");
        }
        return Ok(None);
    }
    Ok(Some(tls_reloc_value(addr, 0, reloc.r_addend)? as i32))
}

fn collect_tls_pointer_fixups(layout: &WasmLayout<'_>) -> Result<Vec<TlsPointerFixup>> {
    let mut fixups = Vec::new();
    for (segments, (relocs, index_map)) in layout.object_data_layouts.iter().zip(
        layout
            .object_data_relocations
            .iter()
            .zip(layout.object_index_maps.iter()),
    ) {
        for segment in segments {
            if !segment.tls_template {
                continue;
            }
            let start = segment.reloc_range.start as usize;
            let end = segment.reloc_range.end as usize;
            let segment_relocs = relocs.get(start..end).ok_or_else(|| {
                crate::error!("Wasm TLS template relocation range {start}..{end} is out of range")
            })?;
            for reloc in segment_relocs {
                let Some(offset) = deferred_tls_template_pointer(index_map, reloc)? else {
                    continue;
                };
                let at = reloc
                    .r_offset
                    .checked_sub(segment.payload_start)
                    .context("Wasm TLS relocation offset is before the segment payload")?;
                let dest = segment
                    .output_memory_offset
                    .checked_add(at)
                    .context("Wasm TLS relocation offset overflow")?;
                fixups.push(TlsPointerFixup { dest, offset });
            }
        }
    }
    Ok(fixups)
}

fn collect_tls_got_fixups(
    layout: &WasmLayout<'_>,
    got_mem: &GotMem,
    got_base: u32,
) -> Result<Vec<TlsGotFixup>> {
    let mut fixups = Vec::new();
    for (i, entry) in got_mem.entries.iter().enumerate() {
        let GotMemDef::Object {
            object_index,
            symbol_offset,
        } = entry.def
        else {
            continue;
        };
        let addr = layout.object_index_maps[object_index]
            .data_addresses
            .get(symbol_offset)
            .copied()
            .context("GOT.mem missing data address for definition")?;
        if !matches!(addr, WasmDataAddress::TlsOffset(_)) {
            continue;
        }
        let global = got_base
            .checked_add(u32::try_from(i).context("Wasm GOT.mem index out of range")?)
            .context("Wasm global index overflow")?;
        fixups.push(TlsGotFixup {
            global,
            offset: tls_reloc_value(addr, 0, 0)? as i32,
        });
    }
    Ok(fixups)
}

#[derive(Clone, Copy)]
enum SegmentPlace {
    Absent,
    Active(u32),
    Passive,
    // Offset from the start of the shared-memory TLS block.
    Tls(u32),
}

fn data_segment_places(object_data_layout: &[WasmDataSegmentLayout<'_>]) -> Vec<SegmentPlace> {
    let mut by_original = Vec::new();
    for segment in object_data_layout {
        let slot = segment.segment_index as usize;
        if slot >= by_original.len() {
            by_original.resize(slot + 1, SegmentPlace::Absent);
        }
        by_original[slot] = if segment.tls_template {
            SegmentPlace::Tls(segment.output_memory_offset)
        } else if segment.passive && !segment.shared_init {
            SegmentPlace::Passive
        } else {
            SegmentPlace::Active(segment.output_memory_offset)
        };
    }
    by_original
}

/// Address of a defined data symbol. `Missing` when its segment was GC'd.
fn try_data_symbol_memory_address(
    segment_places: &[SegmentPlace],
    sym: &WasmSymbol,
) -> Result<WasmDataAddress> {
    ensure!(
        sym.kind == object::wasm::SYM_TYPE_DATA,
        "memory address relocation references non-data symbol"
    );
    let Some(place) = segment_places.get(sym.index as usize).copied() else {
        return Ok(WasmDataAddress::Missing);
    };
    match place {
        SegmentPlace::Absent => Ok(WasmDataAddress::Missing),
        SegmentPlace::Passive => Ok(WasmDataAddress::Passive),
        SegmentPlace::Tls(segment_base) => Ok(WasmDataAddress::TlsOffset(
            segment_base
                .checked_add(sym.offset)
                .context("Wasm TLS symbol offset overflow")?,
        )),
        SegmentPlace::Active(segment_base) => Ok(WasmDataAddress::Placed(
            segment_base
                .checked_add(sym.offset)
                .context("Wasm data symbol address overflow")?,
        )),
    }
}

/// Wasm symbols synthesized by the linker.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, strum::EnumIter, strum::EnumString, strum::IntoStaticStr,
)]
pub(crate) enum WasmLinkerSymbol {
    // Data
    #[strum(serialize = "__data_end")]
    DataEnd,
    #[strum(serialize = "__global_base")]
    GlobalBase,
    #[strum(serialize = "__heap_base")]
    HeapBase,
    #[strum(serialize = "__heap_end")]
    HeapEnd,
    #[strum(serialize = "__wasm_first_page_end")]
    WasmFirstPageEnd,
    #[strum(serialize = "__dso_handle")]
    DsoHandle,
    // Globals
    #[strum(serialize = "__memory_base")]
    MemoryBase,
    #[strum(serialize = "__table_base")]
    TableBase,
    #[strum(serialize = "__stack_pointer")]
    StackPointer,
    #[strum(serialize = "__tls_base")]
    TlsBase,
    #[strum(serialize = "__tls_size")]
    TlsSize,
    #[strum(serialize = "__tls_align")]
    TlsAlign,
    // Functions
    #[strum(serialize = "__wasm_call_ctors")]
    CallCtors,
    #[strum(serialize = "__wasm_init_tls")]
    InitTls,
}

impl WasmLinkerSymbol {
    pub(crate) fn name(self) -> &'static [u8] {
        <&'static str>::from(self).as_bytes()
    }

    fn parse(name: &str) -> Option<Self> {
        name.parse().ok()
    }

    fn materialize_on_export(self) -> bool {
        // TLS runtime symbols are created for shared-memory TLS, not by `--export` alone.
        !matches!(
            self,
            Self::TlsBase | Self::TlsSize | Self::TlsAlign | Self::InitTls
        )
    }

    fn exported_as_data_global(self, has_memory: bool) -> bool {
        match self {
            Self::DataEnd
            | Self::GlobalBase
            | Self::HeapBase
            | Self::WasmFirstPageEnd
            | Self::DsoHandle => true,
            Self::HeapEnd => has_memory,
            _ => false,
        }
    }

    fn matches_import_kind(self, kind: object::wasm::SymbolKind) -> bool {
        match self {
            Self::CallCtors | Self::InitTls => kind == object::wasm::SYM_TYPE_FUNCTION,
            Self::MemoryBase
            | Self::TableBase
            | Self::StackPointer
            | Self::TlsBase
            | Self::TlsSize
            | Self::TlsAlign => kind == object::wasm::SYM_TYPE_GLOBAL,
            Self::DataEnd
            | Self::GlobalBase
            | Self::HeapBase
            | Self::HeapEnd
            | Self::WasmFirstPageEnd
            | Self::DsoHandle => false,
        }
    }

    /// Data-symbol address after memory layout. `None` for non-data variants or absent memory.
    fn data_address(
        self,
        data_start: u32,
        data_end: u32,
        stack_size: u32,
        heap_end: Option<u32>,
        stack_first: bool,
    ) -> Result<Option<u32>> {
        Ok(match self {
            Self::DataEnd => Some(data_end),
            Self::GlobalBase | Self::DsoHandle => Some(data_start),
            Self::HeapBase => Some(heap_base_address(data_end, stack_size, stack_first)?),
            Self::WasmFirstPageEnd => Some(u32::try_from(wasm_page_size())?),
            Self::HeapEnd => heap_end,
            Self::MemoryBase
            | Self::TableBase
            | Self::StackPointer
            | Self::TlsBase
            | Self::TlsSize
            | Self::TlsAlign
            | Self::CallCtors
            | Self::InitTls => None,
        })
    }
}

fn compute_data_addresses(
    object_index_maps: &mut [WasmObjectIndexMap],
    per_object_symbols: &[&[WasmSymbol]],
    object_data_layouts: &[Vec<WasmDataSegmentLayout<'_>>],
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    symbol_db: &SymbolDb<'_, Wasm>,
    file_id_to_index: &HashMap<crate::input_data::FileId, usize>,
    data_start: u32,
    data_end: u32,
    stack_size: u32,
    heap_end: Option<u32>,
    stack_first: bool,
) -> Result {
    let segment_places_by_object: Vec<Vec<SegmentPlace>> = object_data_layouts
        .iter()
        .map(|layout| data_segment_places(layout))
        .collect();

    for (obj_idx, (index_map, symbols)) in object_index_maps
        .iter_mut()
        .zip(per_object_symbols.iter())
        .enumerate()
    {
        let mut data_addresses = vec![WasmDataAddress::Missing; symbols.len()];
        for (sym_idx, sym) in symbols.iter().enumerate() {
            if sym.kind != object::wasm::SYM_TYPE_DATA {
                continue;
            }
            let symbol_id = layout_inputs[obj_idx].symbol_id_range.offset_to_id(sym_idx);

            let def_id = symbol_db.definition(symbol_id);
            let def_file_id = symbol_db.file_id_for_symbol(def_id);

            if let Some(&def_obj_idx) = file_id_to_index.get(&def_file_id) {
                let def_input = &layout_inputs[def_obj_idx];
                let def_sym =
                    per_object_symbols[def_obj_idx][def_id.to_offset(def_input.symbol_id_range)];
                if !def_sym.is_undefined() {
                    data_addresses[sym_idx] = try_data_symbol_memory_address(
                        &segment_places_by_object[def_obj_idx],
                        &def_sym,
                    )?;
                    continue;
                }
            }

            if let Some(def_info) = symbol_db.prelude_symbol_def(def_id)
                && let crate::parsing::SymbolPlacement::PlatformSpecific(known) =
                    &def_info.placement
                && let Some(address) =
                    known.data_address(data_start, data_end, stack_size, heap_end, stack_first)?
            {
                data_addresses[sym_idx] = WasmDataAddress::Placed(address);
            }
        }
        index_map.data_addresses = data_addresses;
    }

    Ok(())
}

fn allocate_wasm_object_index_bases(
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    shared_imports: &SharedUnresolvedImports<'_>,
    indices: &LinkerDefinedIndices,
) -> Result<Vec<WasmObjectIndexBases>> {
    timing_phase!("Allocate Wasm object index bases");

    let mut index_bases = Vec::with_capacity(layout_inputs.len());
    let function_import_count = shared_imports.function_count();
    let global_import_count = shared_imports.global_count();
    let mut next_defined_function_index = function_import_count
        .checked_add(indices.num_defined_functions)
        .context("Wasm function index overflow")?;
    let mut next_defined_global_index = global_import_count
        .checked_add(indices.num_defined_globals)
        .context("Wasm global index overflow")?;
    for input in layout_inputs {
        index_bases.push(WasmObjectIndexBases {
            defined_function_base: next_defined_function_index,
            defined_global_base: next_defined_global_index,
        });
        next_defined_function_index = next_defined_function_index
            .checked_add(
                u32::try_from(input.module_functions.len()).context("too many Wasm functions")?,
            )
            .context("Wasm function index overflow")?;
        next_defined_global_index = next_defined_global_index
            .checked_add(u32::try_from(input.globals.len()).context("too many Wasm globals")?)
            .context("Wasm global index overflow")?;
    }

    Ok(index_bases)
}

/// Assign each body a range into the object's sorted code-relocation list.
fn classify_code_relocations(
    bodies: &mut [WasmFunctionBody<'_>],
    relocs: &[object::wasm::Relocation],
) {
    if relocs.is_empty() {
        return;
    }

    let mut i = 0usize;
    for body in bodies.iter_mut() {
        let body_start = body.code_offset;
        let body_end = body_start + body.bytes.len() as u32;
        while i < relocs.len() && relocs[i].r_offset < body_start {
            i += 1;
        }
        let lo = i;
        while i < relocs.len() && relocs[i].r_offset < body_end {
            i += 1;
        }
        body.reloc_range =
            u32::try_from(lo).unwrap_or(u32::MAX)..u32::try_from(i).unwrap_or(u32::MAX);
    }
}

fn remap_wasm_index(indices: &[u32], index: u32, kind: &str) -> Result<u32> {
    let mapped = indices.get(index as usize).copied().with_context(|| {
        format!(
            "Wasm {kind} index {index} out of range (map len {})",
            indices.len()
        )
    })?;
    ensure!(
        mapped != WASM_DEAD_INDEX,
        "Wasm {kind} index {index} was removed by GC"
    );
    Ok(mapped)
}

impl platform::Platform for Wasm {
    const NUM_SINGLE_PART_SECTIONS: u32 = SinglePartSectionId::Count as u32;
    const NUM_BUILT_IN_REGULAR_SECTIONS: usize = 0;

    const VERIFY_IGNORE_SECTION_IDS: &'static [OutputSectionId] =
        &[crate::output_section_id::FILE_HEADER];

    type File<'data> = File<'data>;
    type FileFlags = u32;
    type SymtabEntry = WasmSymbol;
    type PlatformSpecificSymbol = WasmLinkerSymbol;
    type SectionHeader = SectionHeader;
    type SectionFlags = SectionFlags;
    type SectionAttributes = SectionAttributes;
    type SectionType = SectionType;
    type SegmentType = SegmentType;
    type ProgramSegmentDef = ProgramSegmentDef;
    type BuiltInSectionDetails = BuiltInSectionDetails;
    type RelocationSections = ();
    type DynamicEntry = ();
    type DynamicSymbolDefinitionExt = ();
    type RelocationInfo = object::wasm::RelocationType;
    type NonAddressableIndexes = NonAddressableIndexes;
    type NonAddressableCounts = ();
    type EpilogueLayoutExt = ();
    type GroupLayoutExt = ();
    type CommonGroupStateExt = ();
    type StubLibraryLayoutStateExt = ();
    type StubLibraryLayoutExt = ();
    type ArchIdentifier = ();
    type Args = WasmArgs;
    type ResolutionExt = ();
    type SymtabShndxEntry = ();
    type SymbolVersionIndex = ();
    type FinaliseSizesExt<'data> = WasmLayout<'data>;
    type LayoutMetadata = ();
    type AddressLayoutExt = ();
    type LayoutExt<'data> = WasmLayout<'data>;
    type GdbIndexScanResult<'data> = ();
    type SectionIterator<'a> = core::slice::Iter<'a, SectionHeader>;
    type DynamicTagValues<'data> = DynamicTagValues<'data>;
    type RelocationList<'data> = RelocationList<'data>;
    type DynamicLayoutStateExt<'data> = ();
    type DynamicLayoutExt<'data> = ();
    type LayoutResourcesExt<'data> = ();
    type PreludeLayoutStateExt = ();
    type PreludeLayoutExt = ();
    type ObjectLayoutStateExt<'data> = WasmObjectLayout<'data>;
    type RawSymbolName<'data> = RawSymbolName<'data>;
    type VersionNames<'data> = ();
    type VerneedTable<'data> = VerneedTable<'data>;
    type ResolvedObjectExt<'data> = WasmObjectLayout<'data>;
    type SectionIdentityExt = ();
    type GcUnit = WasmGcUnit;

    fn write_output_file<'data, A: platform::Arch<Platform = Self>, F: FileSystem>(
        output: &crate::file_writer::Output<F>,
        layout: &crate::layout::Layout<'data, Self>,
    ) -> crate::error::Result<F::Output> {
        output.write(layout, crate::wasm_writer::write::<A>)
    }

    fn section_attributes(_header: &Self::SectionHeader) -> Self::SectionAttributes {
        SectionAttributes::default()
    }

    fn apply_force_keep_sections(
        _keep_sections: &mut crate::output_section_map::OutputSectionMap<bool>,
        _args: &Self::Args,
    ) {
        // No `-u` / `--require-defined` analogue is wired through for Wasm yet.
    }

    fn is_zero_sized_section_content(
        _section_id: crate::output_section_id::OutputSectionId,
    ) -> bool {
        false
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
        0
    }

    fn post_gc<'data>(
        groups: &mut [crate::layout::GroupState<Self>],
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
    ) -> crate::error::Result {
        for group in groups {
            for file in &mut group.files {
                if let crate::layout::FileLayoutState::Object(object) = file {
                    object.format_specific.compute_live_ordinals();
                }
            }
        }
        Ok(())
    }

    fn activate_dynamic<'data>(
        _state: &mut crate::layout::DynamicLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
    ) {
        // Dynamic Wasm objects are not emitted by this backend.
    }

    fn pre_finalise_sizes_prelude<'scope, 'data>(
        _prelude: &mut crate::layout::PreludeLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _resources: &crate::layout::GraphResources<'data, 'scope, Self>,
    ) {
    }

    fn finalise_sizes_dynamic<'data>(
        _object: &mut crate::layout::DynamicLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
    ) -> crate::error::Result {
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
        _state: &mut crate::layout::DynamicLayoutState<'data, Self>,
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _resources: &crate::layout::FinaliseLayoutResources<'_, 'data, Self>,
        _resolutions_out: &mut crate::layout::ResolutionWriter<Self>,
    ) -> crate::error::Result<Option<Self::DynamicLayoutExt<'data>>> {
        Ok(None)
    }

    fn take_dynsym_index(
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _section_layouts: &crate::output_section_map::OutputSectionMap<
            crate::layout::OutputRecordLayout,
        >,
    ) -> crate::error::Result<u32> {
        crate::bail!("Wasm dynamic symbol table is not emitted")
    }

    fn compute_object_addresses<'data>(
        _object: &crate::layout::ObjectLayoutState<'data, Self>,
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) {
    }

    fn layout_resources_ext<'data>(
        _groups: &[crate::grouping::Group<'data, Self>],
    ) -> Self::LayoutResourcesExt<'data> {
    }

    fn gc_unit_for_symbol<'data>(
        object: &Self::File<'data>,
        symbol: &Self::SymtabEntry,
        _symbol_index: object::SymbolIndex,
    ) -> crate::error::Result<Option<Self::GcUnit>> {
        Ok(wasm_gc_unit_for_symbol(object, symbol))
    }

    fn activate_object_gc<'data, 'scope, A: platform::Arch<Platform = Self>>(
        object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        resources: &'scope crate::layout::GraphResources<'data, 'scope, Self>,
        queue: &mut crate::layout::LocalWorkQueue<Self>,
        scope: &rayon::Scope<'scope>,
    ) -> crate::error::Result {
        object.format_specific.ensure_gc_states(object.object);
        if resources.symbol_db.args.should_gc_sections() {
            enqueue_wasm_gc_roots::<A>(object, resources, queue, scope)?;
        } else {
            mark_all_wasm_units_live_and_scan_relocs::<A>(object, resources, queue, scope)?;
        }
        Ok(())
    }

    fn load_gc_unit<'data, 'scope, A: platform::Arch<Platform = Self>>(
        object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        resources: &'scope crate::layout::GraphResources<'data, 'scope, Self>,
        queue: &mut crate::layout::LocalWorkQueue<Self>,
        unit: Self::GcUnit,
        scope: &rayon::Scope<'scope>,
    ) -> crate::error::Result {
        if !object.format_specific.mark_live(unit) {
            return Ok(());
        }

        match unit {
            WasmGcUnit::DefinedFunction(_) | WasmGcUnit::DataSegment(_) => {
                object
                    .format_specific
                    .ensure_relocs_decoded(object.object)?;
                walk_wasm_gc_unit_edges::<A>(object, unit, resources, queue, scope)?;
            }
            WasmGcUnit::FunctionImport(_) | WasmGcUnit::GlobalImport(_) => {
                note_wasm_import_unit_definition::<A>(object, unit, resources, queue, scope);
            }
            WasmGcUnit::DefinedGlobal(_) => {}
        }
        Ok(())
    }

    fn load_object_section_relocations<'data, 'scope, A: platform::Arch<Platform = Self>>(
        _state: &mut crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _queue: &mut crate::layout::LocalWorkQueue<Self>,
        _resources: &'scope crate::layout::GraphResources<'data, '_, Self>,
        _section: crate::layout::Section,
        _section_index: object::SectionIndex,
        _scope: &rayon::Scope<'scope>,
    ) -> crate::error::Result {
        Ok(())
    }

    fn create_dynamic_symbol_definition<'data>(
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        _symbol_id: crate::symbol_db::SymbolId,
    ) -> crate::error::Result<crate::layout::DynamicSymbolDefinition<'data, Self>> {
        crate::bail!("Wasm dynamic symbol definitions are not emitted")
    }

    fn update_segment_keep_list(
        _program_segments: &crate::program_segments::ProgramSegments<Self::ProgramSegmentDef>,
        _keep_segments: &mut [bool],
        _args: &Self::Args,
    ) {
    }

    fn program_segment_defs() -> &'static [Self::ProgramSegmentDef] {
        PROGRAM_SEGMENT_DEFS
    }

    fn unconditional_segment_defs() -> &'static [Self::ProgramSegmentDef] {
        &[]
    }

    fn program_segment_should_include_section(
        segment_def: Self::ProgramSegmentDef,
        _section_info: &crate::output_section_id::SectionOutputInfo<Self>,
        section_id: crate::output_section_id::OutputSectionId,
        _rosegment: bool,
    ) -> bool {
        use crate::wasm::output_section_id as osid;

        let section_segment_type = match section_id {
            crate::output_section_id::FILE_HEADER => SegmentType::Header,
            osid::WASM_TYPE
            | osid::WASM_IMPORT
            | osid::WASM_FUNCTION
            | osid::WASM_TABLE
            | osid::WASM_MEMORY
            | osid::WASM_GLOBAL
            | osid::WASM_TAG
            | osid::WASM_EXPORT
            | osid::WASM_START
            | osid::WASM_ELEMENT
            | osid::WASM_DATA_COUNT
            | osid::WASM_CODE
            | osid::WASM_DATA
            | osid::WASM_NAME
            | osid::WASM_DEBUG
            | osid::WASM_TARGET_FEATURES => SegmentType::Module,
            _ => SegmentType::Unused,
        };

        segment_def.segment_type == section_segment_type
    }

    fn create_linker_defined_symbols(
        symbols: &mut crate::parsing::InternalSymbolsBuilder<Self>,
        _output_kind: crate::output_kind::OutputKind,
        args: &Self::Args,
        _should_emit_linker_symbols: bool,
    ) {
        // Reserve SymbolId 0 as the linker’s undefined sentinel (Wasm objects have no null symbol
        // entry).
        symbols
            .add_symbol(crate::parsing::InternalSymDefInfo::new(
                crate::parsing::SymbolPlacement::Undefined,
                b"",
            ))
            .hide();

        for sym in <WasmLinkerSymbol as strum::IntoEnumIterator>::iter() {
            if !args.shared_memory
                && matches!(
                    sym,
                    WasmLinkerSymbol::TlsSize
                        | WasmLinkerSymbol::TlsAlign
                        | WasmLinkerSymbol::InitTls
                )
            {
                continue;
            }
            symbols.platform_specific(sym.name(), sym).hide();
        }
    }

    fn built_in_section_infos<'data>()
    -> Vec<crate::output_section_id::SectionOutputInfo<'data, Self>> {
        SECTION_DEFINITIONS
            .iter()
            .map(|d| crate::output_section_id::SectionOutputInfo {
                section_attributes: SectionAttributes::default(),
                kind: d.kind,
                min_alignment: crate::alignment::MIN,
                location_info: None,
                secondary_order: None,
                region_name: None,
                fill: None,
                phdrs: Vec::new(),
            })
            .collect()
    }

    fn new_resolved_object_ext<'data>(
        symbol_id_range: crate::symbol_db::SymbolIdRange,
        file_id: crate::input_data::FileId,
    ) -> Self::ResolvedObjectExt<'data> {
        WasmObjectLayout {
            symbol_id_range,
            file_id,
            gc_states_ready: false,
            gc_defined_functions: Vec::new(),
            gc_defined_globals: Vec::new(),
            gc_data_segments: Vec::new(),
            gc_function_imports: Vec::new(),
            gc_global_imports: Vec::new(),
            func_import_symbol_offsets: Vec::new(),
            global_import_symbol_offsets: Vec::new(),
            relocs_ready: false,
            code_relocations: Vec::new(),
            data_relocations: Vec::new(),
            function_bodies: Vec::new(),
            data_segments: Vec::new(),
            function_body_spans: Vec::new(),
            data_segment_spans: Vec::new(),
            defined_function_live_ordinal: Vec::new(),
            defined_global_live_ordinal: Vec::new(),
        }
    }

    fn new_object_layout_state_ext<'data>(
        input: Self::ResolvedObjectExt<'data>,
    ) -> Self::ObjectLayoutStateExt<'data> {
        input
    }

    fn create_finalise_sizes_ext<'data, 'states, 'files, A: platform::Arch<Platform = Self>>(
        _args: &Self::Args,
        groups: &'files mut [layout::GroupState<'data, Self>],
        symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
    ) -> crate::error::Result<Self::FinaliseSizesExt<'data>>
    where
        'data: 'files,
        'data: 'states,
    {
        build_output_module_layout(groups, symbol_db)
    }

    fn create_layout_ext<'data>(
        finalise_sizes_ext: Self::FinaliseSizesExt<'data>,
        _address_layout_ext: Self::AddressLayoutExt,
    ) -> Self::LayoutExt<'data> {
        finalise_sizes_ext
    }

    fn load_exception_frame_data<'data, 'scope, A: platform::Arch<Platform = Self>>(
        _object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _eh_frame_section_index: object::SectionIndex,
        _resources: &'scope crate::layout::GraphResources<'data, '_, Self>,
        _queue: &mut crate::layout::LocalWorkQueue<Self>,
        _scope: &rayon::Scope<'scope>,
    ) -> crate::error::Result {
        // Wasm doesn't have ELF-style `.eh_frame`.
        Ok(())
    }

    fn non_empty_section_loaded<'data, 'scope, A: platform::Arch<Platform = Self>>(
        _object: &mut crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _queue: &mut crate::layout::LocalWorkQueue<Self>,
        _unloaded: crate::resolution::UnloadedSection,
        _resources: &'scope crate::layout::GraphResources<'data, 'scope, Self>,
        _scope: &rayon::Scope<'scope>,
    ) -> crate::error::Result {
        Ok(())
    }

    fn new_epilogue_layout<'data>(
        _args: &Self::Args,
        _output_kind: crate::output_kind::OutputKind,
        _dynamic_symbol_definitions: &mut [crate::layout::DynamicSymbolDefinition<'data, Self>],
        _group_states: &[layout::GroupState<'data, Self>],
    ) -> Self::EpilogueLayoutExt {
    }

    fn apply_non_addressable_indexes_epilogue(
        _counts: &mut Self::NonAddressableCounts,
        _state: &mut Self::EpilogueLayoutExt,
    ) {
        // No-op: Wasm has no version table.
    }

    fn apply_non_addressable_indexes<'data, 'groups>(
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        _counts: &Self::NonAddressableCounts,
        _mem_sizes_iter: impl Iterator<
            Item = &'groups mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        >,
    ) {
        // Wasm has no non-addressable side tables.
    }

    fn finalise_sizes_epilogue<'data>(
        _state: &mut Self::EpilogueLayoutExt,
        mem_sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _dynamic_symbol_definitions: &[crate::layout::DynamicSymbolDefinition<'data, Self>],
        properties: &Self::LayoutExt<'data>,
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
    ) -> Result<()> {
        properties.encoded_metadata.add_sizes_to(mem_sizes);
        properties.add_code_section_size(mem_sizes);
        properties.add_data_section_size(mem_sizes);
        Ok(())
    }

    fn finalise_sizes_all<'data>(
        _mem_sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
    ) {
    }

    fn finalise_layout_epilogue<'data>(
        _epilogue_state: &mut Self::EpilogueLayoutExt,
        memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        common_state: &Self::LayoutExt<'data>,
        _dynsym_start_index: u32,
        _dynamic_symbol_defs: &[crate::layout::DynamicSymbolDefinition<Self>],
    ) -> crate::error::Result {
        common_state.encoded_metadata.add_sizes_to(memory_offsets);
        common_state.add_code_section_size(memory_offsets);
        common_state.add_data_section_size(memory_offsets);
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
        // No dynamic linking yet, so nothing can be interposed.
        true
    }

    fn allocate_header_sizes<'data>(
        _prelude: &mut crate::layout::PreludeLayoutState<'data, Self>,
        sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _header_info: &crate::layout::HeaderInfo,
        _program_segments: &crate::program_segments::ProgramSegments<Self::ProgramSegmentDef>,
        _output_sections: &crate::output_section_id::OutputSections<Self>,
        _resources: &layout::FinaliseSizesResources<'data, '_, Self>,
        _args: &Self::Args,
    ) {
        sizes.increment(
            crate::part_id::FILE_HEADER,
            (object::wasm::MAGIC.len() + 4) as u64,
        );
    }

    fn finalise_sizes_for_symbol<'data>(
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        _symbol_id: crate::symbol_db::SymbolId,
        _flags: crate::value_flags::ValueFlags,
    ) -> crate::error::Result {
        Ok(())
    }

    fn allocate_resolution(
        _flags: crate::value_flags::ValueFlags,
        _mem_sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _output_kind: crate::output_kind::OutputKind,
        _args: &Self::Args,
        _is_linker_script_symbol: bool,
    ) {
    }

    fn allocate_object_symtab_space<'data>(
        _state: &crate::layout::ObjectLayoutState<'data, Self>,
        _common: &mut crate::layout::CommonGroupState<'data, Self>,
        _symbol_db: &crate::symbol_db::SymbolDb<'data, Self>,
        _per_symbol_flags: &crate::value_flags::AtomicPerSymbolFlags,
    ) -> crate::error::Result {
        Ok(())
    }

    fn allocate_internal_symbol(
        _symbol_id: crate::symbol_db::SymbolId,
        _def_info: &crate::parsing::InternalSymDefInfo<Self>,
        _sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _symbol_db: &crate::symbol_db::SymbolDb<Self>,
    ) -> crate::error::Result {
        Ok(())
    }

    fn allocate_prelude(
        _common: &mut crate::layout::CommonGroupState<Self>,
        _symbol_db: &crate::symbol_db::SymbolDb<Self>,
    ) {
    }

    fn finalise_prelude_layout<'data>(
        _prelude: &crate::layout::PreludeLayoutState<Self>,
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _resources: &crate::layout::FinaliseLayoutResources<'_, 'data, Self>,
    ) -> crate::error::Result<Self::PreludeLayoutExt> {
        Ok(())
    }

    fn create_resolution(
        flags: crate::value_flags::ValueFlags,
        raw_value: u64,
        dynamic_symbol_index: Option<std::num::NonZeroU32>,
        _memory_offsets: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
        _args: &<Self as crate::platform::Platform>::Args,
        _output_kind: crate::OutputKind,
        _is_linker_script_symbol: bool,
    ) -> crate::layout::Resolution<Self> {
        crate::layout::Resolution {
            raw_value,
            dynamic_symbol_index,
            flags,
            format_specific: (),
        }
    }

    fn raw_symbol_name<'data>(
        name_bytes: &'data [u8],
        _verneed_table: &Self::VerneedTable<'data>,
        _symbol_index: object::SymbolIndex,
    ) -> Self::RawSymbolName<'data> {
        RawSymbolName { name: name_bytes }
    }

    fn default_layout_rules(_args: &Self::Args) -> Vec<SectionRule<'static>> {
        DEFAULT_SECTION_RULES.to_vec()
    }

    fn align_load_segment_start(
        _segment_def: Self::ProgramSegmentDef,
        _segment_alignment: crate::alignment::Alignment,
        _file_offset: &mut usize,
        _mem_offset: &mut u64,
    ) {
        // Wasm has no load segments in the ELF sense.
    }

    fn build_output_order_and_program_segments<'data>(
        _custom: &crate::output_section_id::CustomSectionIds,
        output_kind: crate::output_kind::OutputKind,
        output_sections: &crate::output_section_id::OutputSections<'data, Self>,
        secondary: &crate::output_section_map::OutputSectionMap<
            Vec<crate::output_section_id::OutputSectionId>,
        >,
        _location_counters: &[crate::layout_rules::LocationCounter<'data>],
    ) -> (
        crate::output_section_id::OutputOrder<'data>,
        crate::program_segments::ProgramSegments<Self::ProgramSegmentDef>,
    ) {
        use crate::wasm::output_section_id as osid;

        let mut builder = crate::output_section_id::OutputOrderBuilder::<Self>::new(
            Self::program_segment_defs().to_vec(),
            output_kind,
            output_sections,
            secondary,
            false,
            &[],
        );

        builder.add_section(crate::output_section_id::FILE_HEADER);
        builder.add_section(osid::WASM_TYPE);
        builder.add_section(osid::WASM_IMPORT);
        builder.add_section(osid::WASM_FUNCTION);
        builder.add_section(osid::WASM_TABLE);
        builder.add_section(osid::WASM_MEMORY);
        builder.add_section(osid::WASM_TAG);
        builder.add_section(osid::WASM_GLOBAL);
        builder.add_section(osid::WASM_EXPORT);
        builder.add_section(osid::WASM_START);
        builder.add_section(osid::WASM_ELEMENT);
        builder.add_section(osid::WASM_DATA_COUNT);
        builder.add_section(osid::WASM_CODE);
        builder.add_section(osid::WASM_DATA);
        builder.add_section(osid::WASM_DEBUG);
        builder.add_section(osid::WASM_NAME);
        builder.add_section(osid::WASM_TARGET_FEATURES);

        builder.build()
    }

    fn default_symtab_entry() -> Self::SymtabEntry {
        WasmSymbol::default()
    }

    fn is_allowed_in_archive(kind: crate::file_kind::FileKind) -> bool {
        kind == crate::file_kind::FileKind::WasmObject
    }

    fn section_identity<'data>(
        _file: &Self::File<'data>,
        name: SectionName<'data>,
        _section: &Self::SectionHeader,
    ) -> SectionIdentity<'data, Self> {
        SectionIdentity::new(name, ())
    }

    fn section_identity_from_name<'data>(
        name: SectionName<'data>,
    ) -> Option<SectionIdentity<'data, Self>> {
        Some(SectionIdentity::new(name, ()))
    }
}

fn parse_wasm_module<'data>(input: &'data [u8]) -> Result<File<'data>> {
    ensure!(input.len() >= 8, "Wasm module too short");
    ensure!(
        input[..4] == object::wasm::MAGIC,
        "missing Wasm magic header"
    );
    let version = u32_from_slice(&input[4..8]);
    ensure!(
        version == object::wasm::VERSION,
        "unsupported Wasm version {version}"
    );

    let parsed = object::read::wasm::WasmFile::parse(input)
        .map_err(|err| crate::error!("invalid Wasm module: {err}"))?;

    let mut sections: Vec<SectionHeader> = Vec::new();
    let mut segment_infos: Vec<WasmSegmentInfo<'data>> = Vec::new();
    let mut segment_addresses: Vec<u64> = Vec::new();
    let mut target_features: Vec<WasmTargetFeature<'data>> = Vec::new();
    let mut standard_section_index = [None; STANDARD_SECTION_LOOKUP_LEN];

    for section in parsed.sections() {
        let Some(id) = section.wasm_id() else {
            // Synthesized data segments follow the real sections.
            segment_addresses.push(section.address());
            if let Some(info) = segment_info_from_section(&section)? {
                segment_infos.push(info);
            }
            continue;
        };
        let id = id.0;
        let (payload_range, name_range) = section_ranges(input, &section)?;
        if id == object::wasm::SEC_CUSTOM.0 {
            let name = section
                .name()
                .map_err(|err| crate::error!("invalid Wasm section name: {err}"))?;
            if name == object::wasm::TARGET_FEATURES_SECTION_NAME {
                let data = section
                    .data()
                    .map_err(|err| crate::error!("invalid Wasm target_features section: {err}"))?;
                target_features.extend(parse_target_features_payload(data)?);
            }
        } else if (object::wasm::SEC_TYPE.0..=object::wasm::SEC_TAG.0).contains(&id) {
            standard_section_index[id as usize] = Some(sections.len() as u32);
        }

        let relocations = section.wasm_relocations().to_vec();

        sections.push(SectionHeader {
            id,
            payload_range,
            name_range,
            relocations,
        });
    }

    let init_funcs = parsed.wasm_init_funcs().to_vec();

    let mut symbols = Vec::new();
    for symbol in parsed.symbols() {
        if let Some(symbol) = wasm_symbol_from_object(input, &symbol, &segment_addresses)? {
            symbols.push(symbol);
        }
    }

    let (num_function_imports, num_global_imports) =
        count_function_and_global_imports(input, &standard_section_index, &sections)?;
    let num_defined_functions = section_entry_count(
        input,
        &standard_section_index,
        &sections,
        object::wasm::SEC_FUNCTION.0,
    )?;
    let num_defined_globals = section_entry_count(
        input,
        &standard_section_index,
        &sections,
        object::wasm::SEC_GLOBAL.0,
    )?;
    // `WasmFile` exposes one synthesized section per data segment, including passive segments.
    let num_data_segments =
        u32::try_from(segment_addresses.len()).context("too many Wasm data segments")?;

    Ok(File {
        data: input,
        sections,
        standard_section_index,
        symbols,
        segment_infos,
        init_funcs,
        target_features,
        num_function_imports,
        num_global_imports,
        num_defined_functions,
        num_defined_globals,
        num_data_segments,
    })
}

fn count_function_and_global_imports(
    data: &[u8],
    standard_section_index: &[Option<u32>; STANDARD_SECTION_LOOKUP_LEN],
    sections: &[SectionHeader],
) -> Result<(u32, u32)> {
    let Some(section_index) = standard_section_index[object::wasm::SEC_IMPORT.0 as usize] else {
        return Ok((0, 0));
    };
    let header = sections
        .get(section_index as usize)
        .context("Wasm import section index out of range")?;
    let payload = data
        .get(header.payload_range_usize())
        .context("Wasm import section payload out of bounds")?;
    let reader = ImportSectionReader::new(BinaryReader::new(
        payload,
        u64::from(header.payload_range.start),
    ))?;
    let mut num_function_imports = 0u32;
    let mut num_global_imports = 0u32;
    for import in reader.into_imports() {
        match import?.ty {
            TypeRef::Func(_) | TypeRef::FuncExact(_) => {
                num_function_imports = num_function_imports
                    .checked_add(1)
                    .context("too many Wasm function imports")?;
            }
            TypeRef::Global(_) => {
                num_global_imports = num_global_imports
                    .checked_add(1)
                    .context("too many Wasm global imports")?;
            }
            _ => {}
        }
    }
    Ok((num_function_imports, num_global_imports))
}

fn section_entry_count(
    data: &[u8],
    standard_section_index: &[Option<u32>; STANDARD_SECTION_LOOKUP_LEN],
    sections: &[SectionHeader],
    section_id: u8,
) -> Result<u32> {
    let Some(section_index) = standard_section_index[section_id as usize] else {
        return Ok(0);
    };
    let header = sections
        .get(section_index as usize)
        .context("Wasm section index out of range")?;
    let payload = data
        .get(header.payload_range_usize())
        .context("Wasm section payload out of bounds")?;
    let mut reader = BinaryReader::new(payload, u64::from(header.payload_range.start));
    Ok(reader.read_var_u32()?)
}

fn mark_all_wasm_units_live_and_scan_relocs<'data, 'scope, A: platform::Arch<Platform = Wasm>>(
    object: &mut crate::layout::ObjectLayoutState<'data, Wasm>,
    resources: &'scope crate::layout::GraphResources<'data, 'scope, Wasm>,
    queue: &mut crate::layout::LocalWorkQueue<Wasm>,
    scope: &rayon::Scope<'scope>,
) -> Result {
    object.format_specific.mark_all_units_live();
    object
        .format_specific
        .ensure_relocs_decoded(object.object)?;

    let code_len = object.format_specific.code_relocations.len();
    for i in 0..code_len {
        let reloc = object.format_specific.code_relocations[i];
        note_wasm_reloc_edge::<A>(object, &reloc, resources, queue, scope)?;
    }
    let data_len = object.format_specific.data_relocations.len();
    for i in 0..data_len {
        let reloc = object.format_specific.data_relocations[i];
        note_wasm_reloc_edge::<A>(object, &reloc, resources, queue, scope)?;
    }

    enqueue_wasm_force_export_roots::<A>(object, resources, queue, scope);
    Ok(())
}

fn enqueue_wasm_gc_unit<'data, 'scope, A: platform::Arch<Platform = Wasm>>(
    object: &crate::layout::ObjectLayoutState<'data, Wasm>,
    unit: WasmGcUnit,
    resources: &'scope crate::layout::GraphResources<'data, 'scope, Wasm>,
    queue: &mut crate::layout::LocalWorkQueue<Wasm>,
    scope: &rayon::Scope<'scope>,
) {
    if object.format_specific.is_dead(unit) {
        queue.send_gc_unit_request::<A>(object.file_id, unit, resources, scope);
    }
}

/// Roots: export section, EXPORTED / NO_STRIP linking flags, InitFuncs, `--export`,
/// `--export-dynamic`.
/// Entry arrives via `LoadGlobalSymbol` from the prelude path.
fn enqueue_wasm_gc_roots<'data, 'scope, A: platform::Arch<Platform = Wasm>>(
    object: &crate::layout::ObjectLayoutState<'data, Wasm>,
    resources: &'scope crate::layout::GraphResources<'data, 'scope, Wasm>,
    queue: &mut crate::layout::LocalWorkQueue<Wasm>,
    scope: &rayon::Scope<'scope>,
) -> Result {
    let file = object.object;
    let num_function_imports = file.num_function_imports;
    let num_global_imports = file.num_global_imports;

    if let Some(export_section) = file.export_section_reader()? {
        for export in export_section {
            let export = export?;
            let unit = match export.kind {
                wasmparser::ExternalKind::Func | wasmparser::ExternalKind::FuncExact => {
                    if export.index < num_function_imports {
                        Some(WasmGcUnit::FunctionImport(export.index))
                    } else {
                        Some(WasmGcUnit::DefinedFunction(
                            export.index - num_function_imports,
                        ))
                    }
                }
                wasmparser::ExternalKind::Global => {
                    if export.index < num_global_imports {
                        Some(WasmGcUnit::GlobalImport(export.index))
                    } else {
                        Some(WasmGcUnit::DefinedGlobal(export.index - num_global_imports))
                    }
                }
                _ => None,
            };
            if let Some(unit) = unit {
                enqueue_wasm_gc_unit::<A>(object, unit, resources, queue, scope);
            }
        }
    }

    for sym_index in 0..object.object.symbols.len() {
        let sym = &object.object.symbols[sym_index];
        if !(sym.flags.contains(object::wasm::SYM_EXPORTED)
            || sym.flags.contains(object::wasm::SYM_NO_STRIP))
        {
            continue;
        }
        if let Some(unit) = wasm_gc_unit_for_symbol(object.object, sym) {
            enqueue_wasm_gc_unit::<A>(object, unit, resources, queue, scope);
        }
    }

    for init_index in 0..object.object.init_funcs.len() {
        let init = object.object.init_funcs[init_index];
        let Some(sym) = object.object.symbols.get(init.symbol_index as usize) else {
            bail!("InitFuncs symbol index {} out of range", init.symbol_index);
        };
        if let Some(unit) = wasm_gc_unit_for_symbol(object.object, sym) {
            enqueue_wasm_gc_unit::<A>(object, unit, resources, queue, scope);
        }
        if sym.is_weak() && sym.kind == object::wasm::SYM_TYPE_FUNCTION && !sym.is_undefined() {
            send_wasm_definition_request::<A>(
                object,
                init.symbol_index as usize,
                resources,
                queue,
                scope,
            );
        }
    }

    if resources.symbol_db.args.export_dynamic {
        for sym_index in 0..object.object.symbols.len() {
            let sym = &object.object.symbols[sym_index];
            let symbol_id = object.symbol_id_range.offset_to_id(sym_index);
            if !is_dynamic_export_candidate(sym, symbol_id, resources.symbol_db) {
                continue;
            }
            if let Some(unit) = wasm_gc_unit_for_symbol(object.object, sym) {
                enqueue_wasm_gc_unit::<A>(object, unit, resources, queue, scope);
            }
        }
    }

    enqueue_wasm_force_export_roots::<A>(object, resources, queue, scope);

    Ok(())
}

/// True if `--export-dynamic` exports `sym`: a defined, non-local, non-hidden canonical definition,
/// as in wasm-ld's `Symbol::isExported`. `EXPORTED` symbols already come from the input export
/// section, under their `export_name`.
fn is_dynamic_export_candidate(
    sym: &WasmSymbol,
    symbol_id: SymbolId,
    symbol_db: &SymbolDb<'_, Wasm>,
) -> bool {
    matches!(
        sym.kind,
        object::wasm::SYM_TYPE_FUNCTION
            | object::wasm::SYM_TYPE_GLOBAL
            | object::wasm::SYM_TYPE_DATA
            | object::wasm::SYM_TYPE_EVENT
    ) && !sym.is_undefined()
        && !sym.is_local()
        && !sym.is_hidden()
        && !sym.flags.contains(object::wasm::SYM_EXPORTED)
        && symbol_db.is_canonical(symbol_id)
}

fn enqueue_wasm_force_export_roots<'data, 'scope, A: platform::Arch<Platform = Wasm>>(
    object: &crate::layout::ObjectLayoutState<'data, Wasm>,
    resources: &'scope crate::layout::GraphResources<'data, 'scope, Wasm>,
    queue: &mut crate::layout::LocalWorkQueue<Wasm>,
    scope: &rayon::Scope<'scope>,
) {
    for name in resources.symbol_db.args.force_export_symbol_names() {
        let Some(symbol_id) = resources
            .symbol_db
            .get_unversioned(&UnversionedSymbolName::prehashed(name.as_bytes()))
        else {
            continue;
        };
        let def_id = resources.symbol_db.definition(symbol_id);
        if resources.symbol_db.file_id_for_symbol(def_id) != object.file_id {
            continue;
        }
        let old_flags = resources
            .per_symbol_flags
            .get_atomic(def_id)
            .fetch_or(ValueFlags::DIRECT);
        if !old_flags.has_resolution() {
            queue.send_symbol_request::<A>(def_id, resources, scope);
        }
    }
}

fn walk_wasm_gc_unit_edges<'data, 'scope, A: platform::Arch<Platform = Wasm>>(
    object: &crate::layout::ObjectLayoutState<'data, Wasm>,
    unit: WasmGcUnit,
    resources: &'scope crate::layout::GraphResources<'data, 'scope, Wasm>,
    queue: &mut crate::layout::LocalWorkQueue<Wasm>,
    scope: &rayon::Scope<'scope>,
) -> Result {
    match unit {
        WasmGcUnit::DefinedFunction(ordinal) => {
            let Some(&(start, end)) = object
                .format_specific
                .function_body_spans
                .get(ordinal as usize)
            else {
                bail!("Wasm GC function ordinal {ordinal} out of range");
            };
            let range = reloc_index_range(&object.format_specific.code_relocations, start, end);
            for i in range {
                let reloc = object.format_specific.code_relocations[i];
                note_wasm_reloc_edge::<A>(object, &reloc, resources, queue, scope)?;
            }
            // The data index is an immediate, so it is not a relocation edge.
            let body = object
                .format_specific
                .function_bodies
                .get(ordinal as usize)
                .ok_or_else(|| crate::error!("Wasm GC function ordinal {ordinal} out of range"))?;
            let imms = data_index_immediates(&body.bytes)?;
            let segment_count = object.format_specific.gc_data_segments.len();
            for imm in imms {
                ensure!(
                    (imm.index as usize) < segment_count,
                    "memory.init/data.drop data segment {} is out of range ({segment_count} segments)",
                    imm.index
                );
                enqueue_wasm_gc_unit::<A>(
                    object,
                    WasmGcUnit::DataSegment(imm.index),
                    resources,
                    queue,
                    scope,
                );
            }
        }
        WasmGcUnit::DataSegment(ordinal) => {
            let Some(&(start, end)) = object
                .format_specific
                .data_segment_spans
                .get(ordinal as usize)
            else {
                bail!("Wasm GC data segment ordinal {ordinal} out of range");
            };
            let range = reloc_index_range(&object.format_specific.data_relocations, start, end);
            for i in range {
                let reloc = object.format_specific.data_relocations[i];
                note_wasm_reloc_edge::<A>(object, &reloc, resources, queue, scope)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn note_wasm_reloc_edge<'data, 'scope, A: platform::Arch<Platform = Wasm>>(
    object: &crate::layout::ObjectLayoutState<'data, Wasm>,
    reloc: &object::wasm::Relocation,
    resources: &'scope crate::layout::GraphResources<'data, 'scope, Wasm>,
    queue: &mut crate::layout::LocalWorkQueue<Wasm>,
    scope: &rayon::Scope<'scope>,
) -> Result {
    if reloc.r_type == object::wasm::R_WASM_TYPE_INDEX_LEB {
        return Ok(());
    }

    let file = object.object;
    let Some(sym) = file.symbols.get(reloc.r_index as usize).copied() else {
        bail!(
            "Wasm relocation symbol index {} out of range",
            reloc.r_index
        );
    };

    if !sym.is_undefined() {
        if let Some(unit) = wasm_gc_unit_for_symbol(file, &sym) {
            enqueue_wasm_gc_unit::<A>(object, unit, resources, queue, scope);
        }

        if sym.is_weak()
            && matches!(
                sym.kind,
                object::wasm::SYM_TYPE_FUNCTION | object::wasm::SYM_TYPE_DATA
            )
        {
            send_wasm_definition_request::<A>(
                object,
                reloc.r_index as usize,
                resources,
                queue,
                scope,
            );
        }
        return Ok(());
    }

    // Undefined: keep the local import slot live (host / linker-defined / cross-object).
    if let Some(unit) = wasm_gc_unit_for_symbol(file, &sym) {
        enqueue_wasm_gc_unit::<A>(object, unit, resources, queue, scope);
    }

    send_wasm_definition_request::<A>(object, reloc.r_index as usize, resources, queue, scope);
    Ok(())
}

fn note_wasm_import_unit_definition<'data, 'scope, A: platform::Arch<Platform = Wasm>>(
    object: &crate::layout::ObjectLayoutState<'data, Wasm>,
    unit: WasmGcUnit,
    resources: &'scope crate::layout::GraphResources<'data, 'scope, Wasm>,
    queue: &mut crate::layout::LocalWorkQueue<Wasm>,
    scope: &rayon::Scope<'scope>,
) {
    let offsets = match unit {
        WasmGcUnit::FunctionImport(index) => object
            .format_specific
            .func_import_symbol_offsets
            .get(index as usize)
            .map_or(&[][..], Vec::as_slice),
        WasmGcUnit::GlobalImport(index) => object
            .format_specific
            .global_import_symbol_offsets
            .get(index as usize)
            .map_or(&[][..], Vec::as_slice),
        _ => return,
    };

    for &sym_offset in offsets {
        send_wasm_definition_request::<A>(object, sym_offset, resources, queue, scope);
    }
}

fn send_wasm_definition_request<'data, 'scope, A: platform::Arch<Platform = Wasm>>(
    object: &crate::layout::ObjectLayoutState<'data, Wasm>,
    local_symbol_offset: usize,
    resources: &'scope crate::layout::GraphResources<'data, 'scope, Wasm>,
    queue: &mut crate::layout::LocalWorkQueue<Wasm>,
    scope: &rayon::Scope<'scope>,
) {
    let local_symbol_id = object.symbol_id_range.offset_to_id(local_symbol_offset);
    let symbol_id = resources.symbol_db.definition(local_symbol_id);
    let previous_flags = resources
        .per_symbol_flags
        .get_atomic(symbol_id)
        .fetch_or(ValueFlags::DIRECT);
    if !previous_flags.has_resolution() {
        queue.send_symbol_request::<A>(symbol_id, resources, scope);
    }
}

/// Byte offset and length of `name` within `data`. Names outside `data` are recorded as empty.
fn name_range_in(data: &[u8], name: &str) -> (u32, u32) {
    let Some(range) = data.subslice_range(name.as_bytes()) else {
        return (0, 0);
    };
    (range.start as u32, (range.end - range.start) as u32)
}

/// Section id payload and, for a custom section, the name string's file range.
fn section_ranges(
    input: &[u8],
    section: &object::read::wasm::WasmSection<'_, '_>,
) -> Result<(Range<u32>, Option<Range<u32>>)> {
    let (data_start, len) = section
        .file_range()
        .ok_or_else(|| crate::error!("Wasm section has no file range"))?;
    let data_end = data_start
        .checked_add(len)
        .ok_or_else(|| crate::error!("Wasm section range overflow"))?;
    let id = section
        .wasm_id()
        .ok_or_else(|| crate::error!("Wasm section has no id"))?
        .0;
    if id != object::wasm::SEC_CUSTOM.0 {
        let start = u32::try_from(data_start).context("Wasm section offset exceeds u32")?;
        let end = u32::try_from(data_end).context("Wasm section end exceeds u32")?;
        return Ok((start..end, None));
    }

    let name = section
        .name()
        .map_err(|err| crate::error!("invalid Wasm section name: {err}"))?;
    let (name_range, content_start) = if name.is_empty() {
        // The name is a single 0 LEB immediately before the payload.
        let content_start = data_start
            .checked_sub(1)
            .context("Wasm custom section name is not inside the module")?;
        let at = u32::try_from(data_start).context("Wasm section offset exceeds u32")?;
        (at..at, content_start)
    } else {
        let (name_start, name_len) = name_range_in(input, name);
        if name_len == 0 {
            bail!("Wasm custom section name is not inside the module");
        }
        let leb_len = u32::try_from(uleb128_size(u64::from(name_len)))
            .context("Wasm custom section name length exceeds u32")?;
        let content_start = name_start
            .checked_sub(leb_len)
            .context("Wasm custom section name is not inside the module")?;
        let name_end = name_start
            .checked_add(name_len)
            .context("Wasm section name offset exceeds u32")?;
        (name_start..name_end, u64::from(content_start))
    };
    let start = u32::try_from(content_start).context("Wasm section offset exceeds u32")?;
    let end = u32::try_from(data_end).context("Wasm section end exceeds u32")?;
    Ok((start..end, Some(name_range)))
}

fn segment_info_from_section<'data>(
    section: &object::read::wasm::WasmSection<'data, '_>,
) -> Result<Option<WasmSegmentInfo<'data>>> {
    let object::SectionFlags::Wasm { flags } = section.flags() else {
        return Ok(None);
    };
    let name = section
        .name()
        .map_err(|err| crate::error!("invalid Wasm data segment name: {err}"))?;
    Ok(Some(WasmSegmentInfo {
        name,
        alignment: Alignment::from_exponent(section.align().trailing_zeros())?,
        flags,
    }))
}

fn wasm_symbol_from_object(
    input: &[u8],
    symbol: &object::read::wasm::WasmSymbol<'_, '_>,
    segment_addresses: &[u64],
) -> Result<Option<WasmSymbol>> {
    let object::SymbolFlags::Wasm { flags, kind, index } = symbol.flags() else {
        // Synthetic symbols are not part of the linking symbol table that relocations index.
        return Ok(None);
    };
    let mut out = WasmSymbol {
        kind,
        flags,
        index,
        ..WasmSymbol::default()
    };

    let skip_name = kind == object::wasm::SYM_TYPE_SECTION
        || (kind == object::wasm::SYM_TYPE_TABLE
            && flags.contains(object::wasm::SYM_UNDEFINED)
            && !flags.contains(object::wasm::SYM_EXPLICIT_NAME));
    if !skip_name {
        let name = symbol
            .name()
            .map_err(|err| crate::error!("invalid Wasm symbol name: {err}"))?;
        let (start, len) = name_range_in(input, name);
        out.name_start = start;
        out.name_len = len;
    }
    if kind == object::wasm::SYM_TYPE_DATA && !symbol.is_undefined() {
        // `address` is the segment address plus the linking offset. Keep the offset.
        let segment_address = segment_addresses.get(index as usize).copied().unwrap_or(0);
        let offset = symbol.address().wrapping_sub(segment_address);
        out.offset = u32::try_from(offset).context("Wasm data symbol offset exceeds u32")?;
        out.size = u32::try_from(symbol.size()).context("Wasm data symbol size exceeds u32")?;
    }
    Ok(Some(out))
}

impl SinglePartSectionId {
    const fn part_id(self) -> PartId {
        PartId::from_u32(self as u32)
    }

    const fn output_section_id(self) -> OutputSectionId {
        OutputSectionId::from_u32(self as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::wasm::DEFAULT_STACK_SIZE;

    #[test]
    fn demangle_legacy_rust_symbol() {
        let name = "_ZN13_$LT$test$GT$17h05af221e174051e9E";
        assert_eq!(demangle_symbol_name(name, false), name);
        assert_eq!(demangle_symbol_name(name, true), "<test>");
    }

    fn layout_input_with_features<'data>(
        file: u32,
        features: &'data [WasmTargetFeature<'data>],
    ) -> WasmObjectLayoutInput<'data> {
        WasmObjectLayoutInput {
            data: &[],
            types: Vec::new(),
            function_imports: Vec::new(),
            global_imports: Vec::new(),
            tag_imports: Vec::new(),
            live_function_imports: Vec::new(),
            live_global_imports: Vec::new(),
            memory_imports: Vec::new(),
            table_imports: Vec::new(),
            module_functions: Vec::new(),
            globals: Vec::new(),
            tags: Vec::new(),
            exports: Vec::new(),
            function_bodies: Vec::new(),
            memories: Vec::new(),
            unsupported_output: Vec::new(),
            code_relocations: Vec::new(),
            data_segments: Vec::new(),
            data_segment_original_indices: Vec::new(),
            segment_infos: &[],
            data_relocations: Vec::new(),
            symbols: &[],
            tag_symbol_indices: Vec::new(),
            init_funcs: &[],
            target_features: features,
            symbol_id_range: crate::symbol_db::SymbolIdRange::empty(),
            file_id: crate::input_data::FileId::new(0, file),
            defined_function_live_ordinal: Vec::new(),
            defined_global_live_ordinal: Vec::new(),
            debug_sections: Vec::new(),
        }
    }

    fn target_feature_records<'a>(
        file: u32,
        features: &'a [WasmTargetFeature<'a>],
    ) -> Vec<WasmInputTargetFeature<'a>> {
        features
            .iter()
            .copied()
            .map(|feature| WasmInputTargetFeature {
                file_id: crate::input_data::FileId::new(0, file),
                feature,
            })
            .collect()
    }

    fn emitted_feature_names(section: &wasm_encoder::CustomSection<'_>) -> Vec<String> {
        let parsed = parse_target_features_payload(section.data.as_ref()).unwrap();
        assert!(
            parsed
                .iter()
                .all(|f| f.prefix == object::wasm::FEATURE_PREFIX_USED),
            "output must only contain used (+) prefixes"
        );
        parsed.iter().map(|f| f.name.to_owned()).collect()
    }

    #[test]
    fn debug_sections_are_collected_in_order() {
        let mut module = wasm_encoder::Module::new();
        module.section(&wasm_encoder::CustomSection {
            name: "producers".into(),
            data: b"ignore me".as_slice().into(),
        });
        module.section(&wasm_encoder::CustomSection {
            name: ".debug_str".into(),
            data: b"hello".as_slice().into(),
        });
        module.section(&wasm_encoder::CustomSection {
            name: ".debug_info".into(),
            data: b"world!".as_slice().into(),
        });

        let bytes = module.finish();
        let file = parse_wasm_module(&bytes).unwrap();
        let sections: Vec<_> = file.debug_sections().collect();

        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].name, b".debug_str");
        assert_eq!(sections[0].data, b"hello");
        assert_eq!(sections[1].name, b".debug_info");
        assert_eq!(sections[1].data, b"world!");
    }

    #[test]
    fn target_features_deduplicates_used_features_across_objects() {
        // Both objects use sign-ext. Only the first also uses bulk-memory.
        let features_a = [
            WasmTargetFeature {
                prefix: object::wasm::FEATURE_PREFIX_USED,
                name: "sign-ext",
            },
            WasmTargetFeature {
                prefix: object::wasm::FEATURE_PREFIX_USED,
                name: "bulk-memory",
            },
            WasmTargetFeature {
                prefix: object::wasm::FEATURE_PREFIX_USED,
                name: "sign-ext",
            },
        ];
        let features_b = [WasmTargetFeature {
            prefix: object::wasm::FEATURE_PREFIX_USED,
            name: "sign-ext",
        }];
        let mut records = target_feature_records(1, &features_a);
        records.extend(target_feature_records(2, &features_b));
        let section = crate::wasm_writer::build_target_features_section(&records, &[], None, true)
            .unwrap()
            .expect("expected target_features section");
        assert_eq!(emitted_feature_names(&section), ["bulk-memory", "sign-ext"]);
    }

    #[test]
    fn target_features_errors_when_used_and_disallowed_conflict() {
        let used = [WasmTargetFeature {
            prefix: object::wasm::FEATURE_PREFIX_USED,
            name: "atomics",
        }];
        let disallowed = [WasmTargetFeature {
            prefix: object::wasm::FEATURE_PREFIX_DISALLOWED,
            name: "atomics",
        }];
        let mut records = target_feature_records(1, &used);
        records.extend(target_feature_records(2, &disallowed));
        let err = crate::wasm_writer::build_target_features_section(&records, &[], None, true)
            .unwrap_err();
        let msg = format!("{err:?}");
        assert!(
            msg.contains("atomics") && msg.contains("disallowed"),
            "unexpected error: {msg}"
        );
    }

    #[test]
    fn parse_target_features_payload_used_and_disallowed() {
        // count=2, +bulk-memory, -atomics
        let payload: &[u8] = &[
            2, b'+', 11, b'b', b'u', b'l', b'k', b'-', b'm', b'e', b'm', b'o', b'r', b'y', b'-', 7,
            b'a', b't', b'o', b'm', b'i', b'c', b's',
        ];
        let features = parse_target_features_payload(payload).unwrap();
        assert_eq!(features.len(), 2);
        assert_eq!(features[0].prefix, object::wasm::FEATURE_PREFIX_USED);
        assert_eq!(features[0].name, "bulk-memory");
        assert_eq!(features[1].prefix, object::wasm::FEATURE_PREFIX_DISALLOWED);
        assert_eq!(features[1].name, "atomics");
    }

    #[test]
    fn linker_defined_data_symbol_addresses() {
        let data_start = 1024u32;
        let data_end = 1024u32;
        let page = wasm_page_size();
        let heap_end = heap_end_from_initial_pages(2).unwrap();
        let de = WasmLinkerSymbol::DataEnd
            .data_address(
                data_start,
                data_end,
                DEFAULT_STACK_SIZE,
                Some(heap_end),
                false,
            )
            .unwrap()
            .expect("__data_end");
        assert_eq!(de, data_end);

        let gb = WasmLinkerSymbol::GlobalBase
            .data_address(
                data_start,
                data_end,
                DEFAULT_STACK_SIZE,
                Some(heap_end),
                false,
            )
            .unwrap()
            .expect("__global_base");
        assert_eq!(gb, data_start);

        let dso = WasmLinkerSymbol::DsoHandle
            .data_address(
                data_start,
                data_end,
                DEFAULT_STACK_SIZE,
                Some(heap_end),
                false,
            )
            .unwrap()
            .expect("__dso_handle");
        assert_eq!(dso, data_start);

        let hb = WasmLinkerSymbol::HeapBase
            .data_address(
                data_start,
                data_end,
                DEFAULT_STACK_SIZE,
                Some(heap_end),
                false,
            )
            .unwrap()
            .expect("__heap_base");
        assert_eq!(
            hb,
            stack_high_after_data(data_end, DEFAULT_STACK_SIZE).unwrap()
        );

        let page_end = WasmLinkerSymbol::WasmFirstPageEnd
            .data_address(
                data_start,
                data_end,
                DEFAULT_STACK_SIZE,
                Some(heap_end),
                false,
            )
            .unwrap()
            .expect("__wasm_first_page_end");
        assert_eq!(u64::from(page_end), page);

        let he = WasmLinkerSymbol::HeapEnd
            .data_address(
                data_start,
                data_end,
                DEFAULT_STACK_SIZE,
                Some(heap_end),
                false,
            )
            .unwrap()
            .expect("__heap_end");
        assert_eq!(he, heap_end);
        assert!(he >= hb);
        assert_eq!(u64::from(he) % page, 0);

        // If there is no output memory, `__heap_end` is not synthesised.
        assert!(
            WasmLinkerSymbol::HeapEnd
                .data_address(data_start, data_end, DEFAULT_STACK_SIZE, None, false)
                .unwrap()
                .is_none()
        );
        assert!(
            WasmLinkerSymbol::WasmFirstPageEnd
                .data_address(data_start, data_end, DEFAULT_STACK_SIZE, None, false)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn stack_first_heap_base_follows_data_not_stack() {
        let data_start = 1_048_576u32;
        let data_end = 1_048_576 + 100;
        let stack_size = 1_048_576u32;
        let hb = WasmLinkerSymbol::HeapBase
            .data_address(data_start, data_end, stack_size, Some(2 * 65_536), true)
            .unwrap()
            .expect("__heap_base");
        assert_eq!(hb, heap_base_after_data(data_end).unwrap());
        assert!(hb - data_end < 16);
        let gb = WasmLinkerSymbol::GlobalBase
            .data_address(data_start, data_end, stack_size, Some(2 * 65_536), true)
            .unwrap()
            .expect("__global_base");
        assert_eq!(gb, data_start);
        let dso = WasmLinkerSymbol::DsoHandle
            .data_address(data_start, data_end, stack_size, Some(2 * 65_536), true)
            .unwrap()
            .expect("__dso_handle");
        assert_eq!(dso, data_start);
        // Without stack-first, heap would be roughly data_end + stack_size.
        let post_data = stack_high_after_data(data_end, stack_size).unwrap();
        assert!(post_data > hb + stack_size / 2);
    }

    #[test]
    fn stack_pointer_init_stack_first_is_stack_size() {
        let sp = stack_pointer_init(2_000_000, 1_048_576, true).unwrap();
        assert_eq!(sp, 1_048_576);
        let sp = stack_pointer_init(1024, DEFAULT_STACK_SIZE, false).unwrap();
        assert_eq!(sp, stack_high_after_data(1024, DEFAULT_STACK_SIZE).unwrap());
    }

    #[test]
    fn unaligned_stack_size_is_rejected() {
        assert!(ensure_stack_size_aligned(1000).is_err());
        assert!(ensure_stack_size_aligned(1024).is_ok());
        assert!(stack_pointer_init(0, 1000, true).is_err());
    }

    #[test]
    fn stack_high_is_sixteen_byte_aligned() {
        // Unaligned data_end must still yield a 16-byte-aligned stack top (wasm-ld).
        for data_end in [1u32, 2, 7, 1025, 4738] {
            let sp = stack_high_after_data(data_end, DEFAULT_STACK_SIZE).unwrap();
            assert_eq!(sp % 16, 0, "data_end={data_end} sp={sp}");
            assert!(sp >= data_end + DEFAULT_STACK_SIZE);
        }
    }

    #[test]
    fn ensure_memory_covers_stack_and_matches_heap_end() {
        let data_end = 1024u32;
        let mut layout = WasmLayout {
            data_end,
            memories: vec![MemoryType {
                memory64: false,
                shared: false,
                initial: 1,
                maximum: None,
                page_size_log2: None,
            }],
            ..Default::default()
        };

        let pages = ensure_memory_covers(
            &mut layout,
            DEFAULT_STACK_SIZE,
            true,
            0,
            None,
            None,
            false,
            false,
        )
        .unwrap();
        assert_eq!(pages, 1);
        assert_eq!(layout.memories[0].initial, 1);
        assert_eq!(layout.memories[0].maximum, None);
        assert!(!layout.memories[0].shared);

        let pages = ensure_memory_covers(
            &mut layout,
            DEFAULT_STACK_SIZE,
            false,
            0,
            None,
            None,
            false,
            false,
        )
        .unwrap();
        let expected_pages = (u64::from(data_end) + u64::from(DEFAULT_STACK_SIZE))
            .div_ceil(wasm_page_size())
            .max(1);
        assert_eq!(pages, expected_pages);
        assert_eq!(layout.memories[0].initial, expected_pages);
        assert!(expected_pages > 1);
        assert_eq!(
            heap_end_from_initial_pages(pages).unwrap(),
            u32::try_from(pages * wasm_page_size()).unwrap()
        );
    }

    fn merge_types_for_input(input: WasmObjectLayoutInput<'_>) -> MergedOutputTypes {
        merge_live_output_types(
            &[input],
            &[ObjectImportResolutions::default()],
            &LinkerDefinedIndices::default(),
        )
        .unwrap()
    }

    fn input_with_types(
        types: Vec<FuncType>,
        data_relocations: Vec<object::wasm::Relocation>,
    ) -> WasmObjectLayoutInput<'static> {
        let mut input = layout_input_with_features(1, &[]);
        input.types = types;
        input.module_functions = vec![0];
        input.data_relocations = data_relocations;
        input
    }

    #[test]
    fn data_type_index_leb_keeps_type_unused_elsewhere() {
        let void_ty = FuncType::new([], []);
        let data_only_ty = FuncType::new([wasmparser::ValType::I32], [wasmparser::ValType::I32]);

        let without_data_reloc = merge_types_for_input(input_with_types(
            vec![void_ty.clone(), data_only_ty.clone()],
            Vec::new(),
        ));
        assert_eq!(
            without_data_reloc.types.as_slice(),
            std::slice::from_ref(&void_ty)
        );
        assert_eq!(
            without_data_reloc.object_type_indices[0],
            [0, WASM_DEAD_INDEX]
        );

        let with_data_reloc = merge_types_for_input(input_with_types(
            vec![void_ty.clone(), data_only_ty.clone()],
            vec![object::wasm::Relocation {
                r_type: object::wasm::R_WASM_TYPE_INDEX_LEB,
                r_offset: 0,
                r_index: 1,
                r_addend: 0,
            }],
        ));
        assert_eq!(with_data_reloc.types, [void_ty, data_only_ty]);
        assert_eq!(with_data_reloc.object_type_indices[0], [0, 1]);
    }
}
