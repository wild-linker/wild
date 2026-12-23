//! Support for `--emit-relocs`.
//!
//! The output module gets the `linking` and `reloc.*` custom sections that relocatable objects
//! have, but describing the output: symbols name output indices and output data segments, and
//! relocations give offsets into output sections. Tools that move code and data around after
//! linking need them. The format is specified in
//! <https://github.com/WebAssembly/tool-conventions/blob/main/Linking.md>.
//!
//! Both sections can be larger than all the code, so only their sizes are computed during layout.
//! Their contents are encoded in parallel straight into the output file.

use super::SegmentPlace;
use super::WASM_DEAD_INDEX;
use super::Wasm;
use super::WasmDataAddress;
use super::WasmLayout;
use super::WasmLinkerSymbol;
use super::WasmObjectLayoutInput;
use super::count_output_imports;
use super::remap_wasm_index;
use super::wasm_symbol_name_str;
use crate::bail;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Result;
use crate::input_data::FileId;
use crate::parsing::SymbolPlacement;
use crate::platform::Symbol as _;
use crate::symbol_db::SymbolDb;
use crate::symbol_db::SymbolId;
use crate::timing_phase;
use crate::verbose_timing_phase;
use crate::wasm_writer::OutputImportEntity;
use crate::wasm_writer::output_data_segment_payload_offsets;
use crate::wasm_writer::output_function_offsets;
use crate::wasm_writer::wasm_section_size;
use hashbrown::HashMap;
use hashbrown::HashSet;
use itertools::Itertools as _;
use leb128::write::signed_len as sleb128_size;
use leb128::write::unsigned_len as uleb128_size;
use object::wasm;
use rayon::prelude::*;
use std::io::Write as _;
use std::ops::Range;

/// An input symbol without an entry in the output symbol table.
const NO_SYMBOL: u32 = u32::MAX;

#[derive(Debug)]
pub(crate) struct EmittedRelocs<'data> {
    symbols: OutputSymbols<'data>,
    /// The encoded segment info and init function subsections.
    small_subsections: Vec<u8>,
    reloc_sections: Vec<RelocSection>,
    /// Where each input debug section went, by object and section index.
    debug_sections: HashMap<(usize, u32), DebugSectionPlace>,
}

#[derive(Debug, Clone, Copy)]
struct DebugSectionPlace {
    symbol_index: u32,
    /// Offset within the output section's data.
    base: u32,
}

/// Where the data segments of each object went, by object and original segment index.
#[derive(Debug)]
pub(super) struct SegmentPlacement {
    pub(super) places: Vec<Vec<SegmentPlace>>,
    pub(super) output_segments: Vec<Vec<Option<u32>>>,
}

/// The output symbol table: the shared symbols, then those of each object, then the sections.
#[derive(Debug)]
struct OutputSymbols<'data> {
    /// Symbols that no object defines: imports and linker-defined symbols.
    shared: Vec<OutputSymbol<'data>>,
    objects: Vec<ObjectSymbols>,
    sections: Vec<OutputSymbol<'data>>,
    count: u32,
    segment_placement: SegmentPlacement,
}

#[derive(Debug)]
struct ObjectSymbols {
    /// Input symbols that this object contributes to the symbol table, in output order.
    defined: Vec<u32>,
    /// Output index of the first of them.
    first_index: u32,
    encoded_size: usize,
    /// Output index of the symbol that a relocation against each input symbol refers to.
    output_indices: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
struct OutputSymbol<'data> {
    kind: wasm::SymbolKind,
    flags: wasm::SymbolFlags,
    name: Option<&'data str>,
    value: OutputSymbolValue,
}

#[derive(Debug, Clone, Copy)]
enum OutputSymbolValue {
    /// Index in the index space of the symbol's kind.
    Index(u32),
    Data {
        segment: u32,
        offset: u32,
        size: u32,
    },
    UndefinedData,
}

impl OutputSymbol<'_> {
    fn encoded_size(&self) -> usize {
        let value_size = match self.value {
            OutputSymbolValue::Index(index) => uleb128_size(u64::from(index)),
            OutputSymbolValue::Data {
                segment,
                offset,
                size,
            } => [segment, offset, size]
                .into_iter()
                .map(|value| uleb128_size(u64::from(value)))
                .sum(),
            OutputSymbolValue::UndefinedData => 0,
        };
        1 + uleb128_size(u64::from(self.flags.0))
            + self.name.map_or(0, encoded_str_size)
            + value_size
    }

    fn write(&self, out: &mut impl std::io::Write) -> Result {
        out.write_all(&[self.kind.0])?;
        write_u32(out, self.flags.0)?;
        // Data symbols have their name first, all others have it last.
        if let OutputSymbolValue::Index(index) = self.value {
            write_u32(out, index)?;
        }
        if let Some(name) = self.name {
            write_str(out, name)?;
        }
        if let OutputSymbolValue::Data {
            segment,
            offset,
            size,
        } = self.value
        {
            write_u32(out, segment)?;
            write_u32(out, offset)?;
            write_u32(out, size)?;
        }
        Ok(())
    }
}

fn write_u32(out: &mut impl std::io::Write, value: u32) -> Result {
    leb128::write::unsigned(out, u64::from(value))?;
    Ok(())
}

fn write_str(out: &mut impl std::io::Write, value: &str) -> Result {
    leb128::write::unsigned(out, value.len() as u64)?;
    out.write_all(value.as_bytes())?;
    Ok(())
}

fn encoded_str_size(value: &str) -> usize {
    uleb128_size(value.len() as u64) + value.len()
}

/// Size of a custom section whose data, without the name, has the supplied size.
fn custom_section_size(name: &str, data_size: usize) -> u64 {
    wasm_section_size((encoded_str_size(name) + data_size) as u64)
}

fn write_custom_section_header(out: &mut &mut [u8], name: &str, data_size: usize) -> Result {
    out.write_all(&[wasm::SEC_CUSTOM.0])?;
    leb128::write::unsigned(out, (encoded_str_size(name) + data_size) as u64)?;
    write_str(out, name)
}

fn take_slot<'out>(out: &mut &'out mut [u8], size: usize) -> Result<&'out mut [u8]> {
    out.split_off_mut(..size)
        .context("--emit-relocs section is larger than allocated")
}

fn ensure_filled(rest: &[u8]) -> Result {
    ensure!(
        rest.is_empty(),
        "--emit-relocs section has {} trailing unused bytes",
        rest.len()
    );
    Ok(())
}

/// What the symbols of one object refer to, before output indices are assigned.
#[derive(Default)]
struct ClassifiedSymbols {
    defined: Vec<u32>,
    encoded_size: usize,
    /// For each input symbol, its position in `defined`.
    positions: Vec<u32>,
    /// `(symbol, defining object, symbol there)`
    defined_elsewhere: Vec<(u32, u32, u32)>,
    undefined: Vec<(u32, SymbolId)>,
    /// Undefined symbols that only debug info may refer to. They have no output symbol unless
    /// live code in another object needs one.
    undefined_unused: Vec<(u32, SymbolId)>,
    indirect_function_table: Vec<u32>,
}

struct SymbolCollector<'a, 'data> {
    layout: &'a WasmLayout<'data>,
    layout_inputs: &'a [WasmObjectLayoutInput<'data>],
    symbol_db: &'a SymbolDb<'data, Wasm>,
    file_id_to_index: &'a HashMap<FileId, usize>,
    segment_placement: &'a SegmentPlacement,
}

impl<'data> SymbolCollector<'_, 'data> {
    fn classify(&self, object_index: usize) -> Result<ClassifiedSymbols> {
        verbose_timing_phase!("Classify Wasm symbols of an object");
        let input = &self.layout_inputs[object_index];
        let index_map = &self.layout.object_index_maps[object_index];
        let mut out = ClassifiedSymbols {
            positions: vec![NO_SYMBOL; input.symbols.len()],
            ..Default::default()
        };
        let mut undefined_data = Vec::new();

        for (offset, symbol) in input.symbols.iter().enumerate() {
            let offset_u32 = offset as u32;
            match symbol.kind {
                wasm::SYM_TYPE_SECTION => continue,
                wasm::SYM_TYPE_TABLE => {
                    if index_map.table_indices.get(symbol.index as usize) == Some(&0) {
                        out.indirect_function_table.push(offset_u32);
                    }
                    continue;
                }
                _ => {}
            }

            let symbol_id = input.symbol_id_range.offset_to_id(offset);
            let definition_id = self.symbol_db.definition(symbol_id);

            if symbol.is_undefined() {
                if let Some((object, definition)) = self.object_definition(definition_id) {
                    out.defined_elsewhere
                        .push((offset_u32, object as u32, definition as u32));
                    continue;
                }
                let index = symbol.index as usize;
                let undefined = match symbol.kind {
                    wasm::SYM_TYPE_FUNCTION if !input.live_function_imports[index] => {
                        &mut out.undefined_unused
                    }
                    wasm::SYM_TYPE_GLOBAL if !input.live_global_imports[index] => {
                        &mut out.undefined_unused
                    }
                    wasm::SYM_TYPE_DATA => &mut undefined_data,
                    _ => &mut out.undefined,
                };
                undefined.push((offset_u32, definition_id));
                continue;
            }

            // Which copy relocations are resolved to has to match `resolve_reloc`.
            let is_overridden = match symbol.kind {
                wasm::SYM_TYPE_FUNCTION => index_map.function_symbol_redirects[offset].is_some(),
                wasm::SYM_TYPE_DATA | wasm::SYM_TYPE_EVENT => definition_id != symbol_id,
                _ => false,
            };
            if is_overridden
                && let Some((object, definition)) = self.object_definition(definition_id)
            {
                out.defined_elsewhere
                    .push((offset_u32, object as u32, definition as u32));
                if symbol.kind == wasm::SYM_TYPE_EVENT {
                    continue;
                }
            }

            let Some(output) = defined_symbol(
                self.layout,
                self.segment_placement,
                object_index,
                offset,
                is_overridden,
            )?
            else {
                continue;
            };
            if !is_overridden {
                out.positions[offset] = out.defined.len() as u32;
            }
            out.defined.push(offset_u32);
            out.encoded_size += output.encoded_size();
        }

        // Unlike imported functions, undefined data has no import that tells whether live code
        // still refers to it.
        if !undefined_data.is_empty() {
            let referenced: HashSet<u32> = self.layout.object_code_relocations[object_index]
                .iter()
                .chain(&self.layout.object_data_relocations[object_index])
                .filter(|reloc| reloc.r_type != wasm::R_WASM_TYPE_INDEX_LEB)
                .map(|reloc| reloc.r_index)
                .collect();
            for (offset, definition_id) in undefined_data {
                if referenced.contains(&offset) {
                    out.undefined.push((offset, definition_id));
                } else {
                    out.undefined_unused.push((offset, definition_id));
                }
            }
        }
        Ok(out)
    }

    /// The object and symbol offset of a definition, if it is defined by an input object.
    fn object_definition(&self, definition_id: SymbolId) -> Option<(usize, usize)> {
        let file_id = self.symbol_db.file_id_for_symbol(definition_id);
        let &object_index = self.file_id_to_index.get(&file_id)?;
        let input = &self.layout_inputs[object_index];
        let offset = input.symbol_id_range.id_to_offset(definition_id);
        (!input.symbols[offset].is_undefined()).then_some((object_index, offset))
    }

    /// The output symbol for an input symbol that no object defines.
    fn undefined_symbol(
        &self,
        object_index: usize,
        offset: usize,
        definition_id: SymbolId,
    ) -> Result<OutputSymbol<'data>> {
        let input = &self.layout_inputs[object_index];
        let index_map = &self.layout.object_index_maps[object_index];
        let symbol = &input.symbols[offset];
        let name = wasm_symbol_name_str(input.data, symbol).unwrap_or_default();
        let hidden = wasm::SymbolFlags(0).with_visibility(wasm::SYM_VISIBILITY_HIDDEN);

        if symbol.kind == wasm::SYM_TYPE_DATA {
            let (flags, value) = match index_map.data_addresses[offset] {
                WasmDataAddress::Placed(address) => (
                    hidden | wasm::SYM_ABSOLUTE,
                    OutputSymbolValue::Data {
                        segment: 0,
                        offset: address,
                        size: 0,
                    },
                ),
                _ => (symbol.flags, OutputSymbolValue::UndefinedData),
            };
            return Ok(OutputSymbol {
                kind: symbol.kind,
                flags,
                name: Some(name),
                value,
            });
        }

        let (function_imports, global_imports) = count_output_imports(self.layout);
        let (indices, import_count) = match symbol.kind {
            wasm::SYM_TYPE_FUNCTION => (&index_map.function_indices, function_imports),
            wasm::SYM_TYPE_GLOBAL => (&index_map.global_indices, global_imports),
            wasm::SYM_TYPE_EVENT => (&index_map.tag_indices, usize::MAX),
            other => bail!("--emit-relocs doesn't support Wasm symbols of kind {other:?}"),
        };
        let is_unresolved_global = symbol.kind == wasm::SYM_TYPE_GLOBAL
            && index_map
                .undefined_globals
                .get(symbol.index as usize)
                .is_some_and(|&undefined| undefined);
        let index = if is_unresolved_global {
            // The value that relocations against it were resolved to.
            u32::MAX
        } else {
            remap_wasm_index(indices, symbol.index, "symbol")?
        };
        let flags = if is_unresolved_global || (index as usize) < import_count {
            symbol.flags
        } else {
            match self.linker_symbol(definition_id) {
                Some(WasmLinkerSymbol::StackPointer) => wasm::SymbolFlags(0),
                Some(_) => hidden,
                // A stub that takes the place of a function that isn't defined anywhere.
                None => hidden.with_binding(wasm::SYM_BINDING_LOCAL),
            }
        };
        let has_name =
            !flags.contains(wasm::SYM_UNDEFINED) || flags.contains(wasm::SYM_EXPLICIT_NAME);
        Ok(OutputSymbol {
            kind: symbol.kind,
            flags,
            name: has_name.then_some(name),
            value: OutputSymbolValue::Index(index),
        })
    }

    fn linker_symbol(&self, definition_id: SymbolId) -> Option<WasmLinkerSymbol> {
        match self.symbol_db.prelude_symbol_def(definition_id)?.placement {
            SymbolPlacement::PlatformSpecific(known) => Some(known),
            _ => None,
        }
    }

    fn indirect_function_table_symbol(&self) -> Option<OutputSymbol<'data>> {
        let is_imported = self
            .layout
            .imports
            .iter()
            .any(|import| matches!(import.entity, OutputImportEntity::Table(_)));
        if !is_imported && self.layout.tables.is_empty() {
            return None;
        }
        let mut flags = wasm::SymbolFlags(0);
        if !self.symbol_db.args.export_table {
            flags = flags.with_visibility(wasm::SYM_VISIBILITY_HIDDEN);
        }
        if is_imported {
            flags |= wasm::SYM_UNDEFINED;
        }
        Some(OutputSymbol {
            kind: wasm::SYM_TYPE_TABLE,
            flags,
            name: (!is_imported).then_some(super::INDIRECT_FUNCTION_TABLE_NAME),
            value: OutputSymbolValue::Index(0),
        })
    }
}

/// The output symbol for a symbol that an object defines, or `None` if its definition isn't in the
/// output.
fn defined_symbol<'data>(
    layout: &WasmLayout<'data>,
    segment_placement: &SegmentPlacement,
    object_index: usize,
    symbol_offset: usize,
    is_overridden: bool,
) -> Result<Option<OutputSymbol<'data>>> {
    let symbol = &layout.per_object_symbols[object_index][symbol_offset];
    let index_map = &layout.object_index_maps[object_index];
    let mut flags = symbol.flags;
    if is_overridden {
        // Its code or data is in the output, but its name belongs to another definition.
        flags = flags.with_binding(wasm::SYM_BINDING_LOCAL);
    }

    let index_value = |indices: &[u32]| -> Result<Option<OutputSymbolValue>> {
        let index = *indices
            .get(symbol.index as usize)
            .with_context(|| format!("Wasm symbol index {} out of range", symbol.index))?;
        Ok((index != WASM_DEAD_INDEX).then_some(OutputSymbolValue::Index(index)))
    };
    let value = match symbol.kind {
        wasm::SYM_TYPE_FUNCTION => index_value(&index_map.function_indices)?,
        wasm::SYM_TYPE_GLOBAL => index_value(&index_map.global_indices)?,
        wasm::SYM_TYPE_EVENT => index_value(&index_map.tag_indices)?,
        wasm::SYM_TYPE_DATA => {
            let (place, output_segment) = segment_placement.get(object_index, symbol.index);
            let segment_offset = match (place, output_segment) {
                (SegmentPlace::Absent, _) => return Ok(None),
                (SegmentPlace::Active(address), Some(segment)) => {
                    address - layout.output_data_segments[segment as usize].output_memory_offset
                }
                // There is no output segment when all of its input segments are empty.
                (SegmentPlace::Active(address), None) => {
                    flags |= wasm::SYM_ABSOLUTE;
                    address
                }
                (SegmentPlace::Passive, _) => 0,
                (SegmentPlace::Tls(_), _) => {
                    bail!("--emit-relocs doesn't support shared-memory TLS yet")
                }
            };
            Some(OutputSymbolValue::Data {
                segment: output_segment.unwrap_or(0),
                offset: segment_offset
                    .checked_add(symbol.offset)
                    .context("Wasm data symbol offset overflow")?,
                size: symbol.size,
            })
        }
        other => bail!("--emit-relocs doesn't support defined Wasm symbols of kind {other:?}"),
    };
    if symbol.kind == wasm::SYM_TYPE_FUNCTION
        && let Some(OutputSymbolValue::Index(index)) = value
    {
        if layout.entry_function == Some(index) {
            flags = flags.with_visibility(wasm::SYM_VISIBILITY_DEFAULT);
        }
        if layout.command_export_targets.contains(&index) {
            flags = wasm::SymbolFlags(flags.0 & !wasm::SYM_EXPORTED.0)
                .with_visibility(wasm::SYM_VISIBILITY_HIDDEN);
        }
    }
    let name = wasm_symbol_name_str(layout.per_object_data[object_index], symbol);
    Ok(value.map(|value| OutputSymbol {
        kind: symbol.kind,
        flags,
        name: Some(name.unwrap_or_default()),
        value,
    }))
}

impl SegmentPlacement {
    fn get(&self, object_index: usize, segment_index: u32) -> (SegmentPlace, Option<u32>) {
        let index = segment_index as usize;
        let place = self.places[object_index].get(index).copied();
        let output_segment = self.output_segments[object_index].get(index).copied();
        (
            place.unwrap_or(SegmentPlace::Absent),
            output_segment.flatten(),
        )
    }
}

impl<'data> OutputSymbols<'data> {
    fn new(
        layout: &WasmLayout<'data>,
        layout_inputs: &[WasmObjectLayoutInput<'data>],
        symbol_db: &SymbolDb<'data, Wasm>,
        file_id_to_index: &HashMap<FileId, usize>,
        segment_placement: SegmentPlacement,
        custom_section_indices: Range<u32>,
    ) -> Result<Self> {
        timing_phase!("Build Wasm output symbol table");
        let collector = SymbolCollector {
            layout,
            layout_inputs,
            symbol_db,
            file_id_to_index,
            segment_placement: &segment_placement,
        };
        let classified = (0..layout_inputs.len())
            .into_par_iter()
            .map(|object_index| collector.classify(object_index))
            .collect::<Result<Vec<_>>>()?;

        let mut shared = Vec::from_iter(collector.indirect_function_table_symbol());
        let indirect_function_table_index = if shared.is_empty() { NO_SYMBOL } else { 0 };
        let mut shared_indices: HashMap<SymbolId, u32> = HashMap::new();
        for (object_index, symbols) in classified.iter().enumerate() {
            for &(offset, definition_id) in &symbols.undefined {
                if !shared_indices.contains_key(&definition_id) {
                    shared_indices.insert(definition_id, shared.len() as u32);
                    shared.push(collector.undefined_symbol(
                        object_index,
                        offset as usize,
                        definition_id,
                    )?);
                }
            }
        }

        let mut count = shared.len();
        let mut first_indices = Vec::with_capacity(classified.len());
        for symbols in &classified {
            first_indices.push(count as u32);
            count += symbols.defined.len();
        }
        let sections = custom_section_indices
            .map(|section_index| OutputSymbol {
                kind: wasm::SYM_TYPE_SECTION,
                flags: wasm::SymbolFlags(0).with_binding(wasm::SYM_BINDING_LOCAL),
                name: None,
                value: OutputSymbolValue::Index(section_index),
            })
            .collect_vec();
        count += sections.len();
        ensure!(count < NO_SYMBOL as usize, "too many Wasm output symbols");

        let output_index = |object: usize, offset: usize| match classified[object].positions[offset]
        {
            NO_SYMBOL => NO_SYMBOL,
            position => first_indices[object] + position,
        };
        let output_indices = (0..classified.len())
            .into_par_iter()
            .map(|object_index| {
                let symbols = &classified[object_index];
                let mut indices = (0..symbols.positions.len())
                    .map(|offset| output_index(object_index, offset))
                    .collect_vec();
                for &(offset, object, definition) in &symbols.defined_elsewhere {
                    indices[offset as usize] = output_index(object as usize, definition as usize);
                }
                for (offset, definition_id) in
                    symbols.undefined.iter().chain(&symbols.undefined_unused)
                {
                    if let Some(&index) = shared_indices.get(definition_id) {
                        indices[*offset as usize] = index;
                    }
                }
                for &offset in &symbols.indirect_function_table {
                    indices[offset as usize] = indirect_function_table_index;
                }
                indices
            })
            .collect::<Vec<_>>();

        let objects = classified
            .into_iter()
            .zip(first_indices)
            .zip(output_indices)
            .map(|((symbols, first_index), output_indices)| ObjectSymbols {
                defined: symbols.defined,
                first_index,
                encoded_size: symbols.encoded_size,
                output_indices,
            })
            .collect();
        Ok(Self {
            shared,
            objects,
            sections,
            count: count as u32,
            segment_placement,
        })
    }

    fn encoded_size(&self) -> usize {
        uleb128_size(u64::from(self.count))
            + self
                .shared
                .iter()
                .chain(&self.sections)
                .map(OutputSymbol::encoded_size)
                .sum::<usize>()
            + self
                .objects
                .iter()
                .map(|object| object.encoded_size)
                .sum::<usize>()
    }

    fn write(&self, layout: &WasmLayout<'data>, out: &mut &mut [u8]) -> Result {
        write_u32(out, self.count)?;
        for symbol in &self.shared {
            symbol.write(out)?;
        }
        let mut slots = Vec::with_capacity(self.objects.len());
        for object in &self.objects {
            slots.push(take_slot(out, object.encoded_size)?);
        }
        slots
            .into_par_iter()
            .enumerate()
            .try_for_each(|(object_index, mut slot)| -> Result {
                verbose_timing_phase!("Write Wasm symbols of an object");
                let object = &self.objects[object_index];
                for (output_index, &offset) in (object.first_index..).zip(&object.defined) {
                    let is_overridden = object.output_indices[offset as usize] != output_index;
                    defined_symbol(
                        layout,
                        &self.segment_placement,
                        object_index,
                        offset as usize,
                        is_overridden,
                    )?
                    .context("Wasm symbol is no longer in the output")?
                    .write(&mut slot)?;
                }
                ensure_filled(slot)
            })?;
        for symbol in &self.sections {
            symbol.write(out)?;
        }
        Ok(())
    }
}

/// One `reloc.*` section.
#[derive(Debug)]
struct RelocSection {
    name: String,
    source: RelocSource,
    target_section_index: u32,
    count: u32,
    batches: Vec<RelocBatch>,
    /// Offset of each item's first byte within the payload of the target section.
    item_offsets: Vec<u32>,
}

/// The items of an output section that relocations come from.
#[derive(Debug, Clone, Copy)]
enum RelocSource {
    FunctionBodies,
    DataChunks,
    DebugSections { group: usize },
}

impl RelocSource {
    /// How many items to encode the relocations of together. Debug sections have far more
    /// relocations each than function bodies and data chunks.
    fn items_per_batch(self) -> usize {
        match self {
            RelocSource::FunctionBodies | RelocSource::DataChunks => 4096,
            RelocSource::DebugSections { .. } => 1,
        }
    }
}

#[derive(Debug)]
struct RelocBatch {
    items: Range<usize>,
    encoded_size: usize,
}

struct EmittedRelocation {
    ty: wasm::RelocationType,
    offset: u32,
    index: u32,
    addend: i64,
}

impl EmittedRelocation {
    fn encoded_size(&self) -> usize {
        1 + uleb128_size(u64::from(self.offset))
            + uleb128_size(u64::from(self.index))
            + if self.ty.has_addend() {
                sleb128_size(self.addend)
            } else {
                0
            }
    }

    fn write(&self, out: &mut &mut [u8]) -> Result {
        out.write_all(&[self.ty.0])?;
        write_u32(out, self.offset)?;
        write_u32(out, self.index)?;
        if self.ty.has_addend() {
            leb128::write::signed(out, self.addend)?;
        }
        Ok(())
    }
}

impl RelocSection {
    fn data_size(&self) -> usize {
        uleb128_size(u64::from(self.target_section_index))
            + uleb128_size(u64::from(self.count))
            + self
                .batches
                .iter()
                .map(|batch| batch.encoded_size)
                .sum::<usize>()
    }

    fn size(&self) -> u64 {
        custom_section_size(&self.name, self.data_size())
    }
}

impl<'data> EmittedRelocs<'data> {
    pub(super) fn new(
        layout: &WasmLayout<'data>,
        layout_inputs: &[WasmObjectLayoutInput<'data>],
        symbol_db: &SymbolDb<'data, Wasm>,
        file_id_to_index: &HashMap<FileId, usize>,
        segment_placement: SegmentPlacement,
    ) -> Result<Self> {
        timing_phase!("Layout Wasm --emit-relocs sections");
        let code_section_index = layout.encoded_metadata.num_sections_before_code();
        let data_section_index = code_section_index + u32::from(layout.code_section_size > 0);
        let first_custom_index = data_section_index + u32::from(layout.data_section_size > 0);
        let first_debug_index = first_custom_index + layout.encoded_metadata.num_custom_sections();
        let debug_groups = layout
            .debug_section_groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.is_empty())
            .collect_vec();
        let linking_section_index = first_debug_index + debug_groups.len() as u32;

        let symbols = OutputSymbols::new(
            layout,
            layout_inputs,
            symbol_db,
            file_id_to_index,
            segment_placement,
            first_custom_index..linking_section_index,
        )?;

        let first_section_symbol = symbols.count - symbols.sections.len() as u32;
        let mut debug_sections = HashMap::new();
        for (section_index, (_, group)) in (first_debug_index..).zip(&debug_groups) {
            let mut base = 0;
            for section in group.sections() {
                debug_sections.insert(
                    (section.object_index, section.section_index),
                    DebugSectionPlace {
                        symbol_index: first_section_symbol + (section_index - first_custom_index),
                        base,
                    },
                );
                base += section.data.len() as u32;
            }
        }

        let mut out = Self {
            small_subsections: encode_small_subsections(layout, layout_inputs, &symbols)?,
            symbols,
            reloc_sections: Vec::new(),
            debug_sections,
        };
        out.add_reloc_section(
            layout,
            "reloc.CODE".to_owned(),
            RelocSource::FunctionBodies,
            code_section_index,
            output_function_offsets(&layout.function_bodies)?,
        )?;
        out.add_reloc_section(
            layout,
            "reloc.DATA".to_owned(),
            RelocSource::DataChunks,
            data_section_index,
            output_data_chunk_offsets(layout)?,
        )?;
        for (section_index, &(group_index, group)) in (first_debug_index..).zip(&debug_groups) {
            let offsets = group
                .sections()
                .iter()
                .scan(0, |next, section| {
                    let offset = *next;
                    *next += section.data.len() as u32;
                    Some(offset)
                })
                .collect();
            out.add_reloc_section(
                layout,
                format!("reloc.{}", group.name()),
                RelocSource::DebugSections { group: group_index },
                section_index,
                offsets,
            )?;
        }
        Ok(out)
    }

    fn add_reloc_section(
        &mut self,
        layout: &WasmLayout<'data>,
        name: String,
        source: RelocSource,
        target_section_index: u32,
        item_offsets: Vec<u32>,
    ) -> Result {
        let mut section = RelocSection {
            name,
            source,
            target_section_index,
            count: 0,
            batches: Vec::new(),
            item_offsets,
        };
        let num_items = section.item_offsets.len();
        let items_per_batch = source.items_per_batch();
        let measured = (0..num_items.div_ceil(items_per_batch))
            .into_par_iter()
            .map(|batch| {
                let start = batch * items_per_batch;
                let items = start..(start + items_per_batch).min(num_items);
                let mut count = 0;
                let mut encoded_size = 0;
                for item in items.clone() {
                    self.for_each_relocation(layout, &section, item, |relocation| {
                        count += 1;
                        encoded_size += relocation.encoded_size();
                        Ok(())
                    })?;
                }
                Ok((
                    count,
                    RelocBatch {
                        items,
                        encoded_size,
                    },
                ))
            })
            .collect::<Result<Vec<(usize, RelocBatch)>>>()?;

        let count: usize = measured.iter().map(|(count, _)| count).sum();
        if count == 0 {
            return Ok(());
        }
        section.count = u32::try_from(count).context("too many Wasm relocations")?;
        section.batches = measured.into_iter().map(|(_, batch)| batch).collect();
        ensure_section_fits(&section.name, section.size())?;
        self.reloc_sections.push(section);
        Ok(())
    }

    /// Calls `emit` with the output form of each relocation of one item of `section`.
    fn for_each_relocation(
        &self,
        layout: &WasmLayout<'data>,
        section: &RelocSection,
        item: usize,
        mut emit: impl FnMut(EmittedRelocation) -> Result,
    ) -> Result {
        let (object_index, relocations, input_base) = match section.source {
            RelocSource::FunctionBodies => {
                let body = &layout.function_bodies[item];
                let relocations = layout
                    .object_code_relocations
                    .get(body.object_index)
                    .map_or(&[][..], Vec::as_slice);
                (
                    body.object_index,
                    &relocations[body.reloc_range.start as usize..body.reloc_range.end as usize],
                    body.code_offset,
                )
            }
            RelocSource::DataChunks => {
                let chunk = &layout.output_data_chunks[item];
                let object_index = chunk.object_index as usize;
                let relocations = &layout.object_data_relocations[object_index];
                (
                    object_index,
                    &relocations[chunk.reloc_range.start as usize..chunk.reloc_range.end as usize],
                    chunk.payload_start,
                )
            }
            RelocSource::DebugSections { group } => {
                let input = &layout.debug_section_groups[group].sections()[item];
                (input.object_index, input.relocations, 0)
            }
        };

        for relocation in relocations {
            let mut addend = relocation.r_addend;
            let index = if relocation.r_type == wasm::R_WASM_TYPE_INDEX_LEB {
                let type_indices = &layout.object_index_maps[object_index].type_indices;
                remap_wasm_index(type_indices, relocation.r_index, "type")?
            } else {
                let symbol = &layout.per_object_symbols[object_index][relocation.r_index as usize];
                if symbol.kind == wasm::SYM_TYPE_SECTION {
                    let place = self
                        .debug_sections
                        .get(&(object_index, symbol.index))
                        .context("Wasm relocation refers to a section that isn't in the output")?;
                    addend += i64::from(place.base);
                    place.symbol_index
                } else {
                    self.symbols.objects[object_index].output_indices[relocation.r_index as usize]
                }
            };
            if index == NO_SYMBOL {
                // Debug info may refer to code and data that was removed.
                if let RelocSource::DebugSections { .. } = section.source {
                    continue;
                }
                bail!(
                    "Wasm relocation in {} refers to symbol {} of object {object_index}, which \
                     isn't in the output",
                    section.name,
                    relocation.r_index
                );
            }
            let offset = relocation
                .r_offset
                .checked_sub(input_base)
                .and_then(|offset| offset.checked_add(section.item_offsets[item]))
                .context("Wasm relocation offset overflow")?;
            emit(EmittedRelocation {
                ty: relocation.r_type,
                offset,
                index,
                addend,
            })?;
        }
        Ok(())
    }

    fn linking_data_size(&self) -> usize {
        let symbols_size = self.symbols.encoded_size();
        uleb128_size(u64::from(wasm::LINKING_VERSION))
            + 1
            + uleb128_size(symbols_size as u64)
            + symbols_size
            + self.small_subsections.len()
    }

    pub(super) fn linking_section_size(&self) -> Result<u64> {
        let size = custom_section_size(wasm::LINKING_SECTION_NAME, self.linking_data_size());
        ensure_section_fits(wasm::LINKING_SECTION_NAME, size)?;
        Ok(size)
    }

    pub(super) fn reloc_sections_size(&self) -> u64 {
        self.reloc_sections.iter().map(RelocSection::size).sum()
    }

    pub(crate) fn write_linking_section(
        &self,
        layout: &WasmLayout<'data>,
        mut out: &mut [u8],
    ) -> Result {
        timing_phase!("Write Wasm linking section");
        write_custom_section_header(
            &mut out,
            wasm::LINKING_SECTION_NAME,
            self.linking_data_size(),
        )?;
        write_u32(&mut out, wasm::LINKING_VERSION)?;
        out.write_all(&[wasm::LINKING_SYMBOL_TABLE.0])?;
        leb128::write::unsigned(&mut out, self.symbols.encoded_size() as u64)?;
        self.symbols.write(layout, &mut out)?;
        out.write_all(&self.small_subsections)?;
        ensure_filled(out)
    }

    pub(crate) fn write_reloc_sections(
        &self,
        layout: &WasmLayout<'data>,
        mut out: &mut [u8],
    ) -> Result {
        timing_phase!("Write Wasm relocation sections");
        let mut slots = Vec::new();
        for section in &self.reloc_sections {
            write_custom_section_header(&mut out, &section.name, section.data_size())?;
            write_u32(&mut out, section.target_section_index)?;
            write_u32(&mut out, section.count)?;
            for batch in &section.batches {
                slots.push((section, batch, take_slot(&mut out, batch.encoded_size)?));
            }
        }
        ensure_filled(out)?;
        slots
            .into_par_iter()
            .try_for_each(|(section, batch, mut slot)| -> Result {
                verbose_timing_phase!("Write Wasm relocation batch");
                for item in batch.items.clone() {
                    self.for_each_relocation(layout, section, item, |relocation| {
                        relocation.write(&mut slot)
                    })?;
                }
                ensure_filled(slot)
            })
    }
}

fn ensure_section_fits(name: &str, size: u64) -> Result {
    ensure!(
        u32::try_from(size).is_ok(),
        "Wasm section `{name}` is too large ({size} bytes)"
    );
    Ok(())
}

/// Offset of each data chunk within the payload of the output data section.
fn output_data_chunk_offsets(layout: &WasmLayout<'_>) -> Result<Vec<u32>> {
    let segment_offsets = output_data_segment_payload_offsets(&layout.output_data_segments)?;
    let mut offsets = Vec::with_capacity(layout.output_data_chunks.len());
    for (segment, segment_offset) in layout.output_data_segments.iter().zip(segment_offsets) {
        let chunks = segment.chunk_range.start as usize..segment.chunk_range.end as usize;
        ensure!(
            segment.zero_filled_bss || chunks.start == offsets.len(),
            "Wasm data chunks aren't in the order of their segments"
        );
        for chunk in &layout.output_data_chunks[chunks] {
            offsets.push(
                segment_offset
                    .checked_add(chunk.offset_in_segment)
                    .context("Wasm data section size overflow")?,
            );
        }
    }
    Ok(offsets)
}

/// Encodes the segment info and init function subsections.
fn encode_small_subsections(
    layout: &WasmLayout<'_>,
    layout_inputs: &[WasmObjectLayoutInput<'_>],
    symbols: &OutputSymbols<'_>,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();

    if !layout.output_data_segments.is_empty() {
        let mut data = Vec::new();
        write_u32(&mut data, layout.output_data_segments.len() as u32)?;
        for segment in &layout.output_data_segments {
            write_str(&mut data, segment.name.unwrap_or_default())?;
            write_u32(&mut data, segment.alignment.value().trailing_zeros())?;
            write_u32(&mut data, 0)?;
        }
        write_subsection(&mut out, wasm::LINKING_SEGMENT_INFO, &data)?;
    }

    let mut init_funcs = Vec::new();
    for (input, object) in layout_inputs.iter().zip(&symbols.objects) {
        for init in input.init_funcs {
            let index = object.output_indices[init.symbol_index as usize];
            ensure!(index != NO_SYMBOL, "Wasm init function isn't in the output");
            init_funcs.push((init.priority, index));
        }
    }
    init_funcs.sort_by_key(|(priority, _)| *priority);
    if !init_funcs.is_empty() {
        let mut data = Vec::new();
        write_u32(&mut data, init_funcs.len() as u32)?;
        for (priority, index) in init_funcs {
            write_u32(&mut data, priority)?;
            write_u32(&mut data, index)?;
        }
        write_subsection(&mut out, wasm::LINKING_INIT_FUNCS, &data)?;
    }
    Ok(out)
}

fn write_subsection(out: &mut Vec<u8>, ty: wasm::LinkingSubsection, data: &[u8]) -> Result {
    out.push(ty.0);
    leb128::write::unsigned(out, data.len() as u64)?;
    out.extend_from_slice(data);
    Ok(())
}
