use crate::OutputFileData;
use crate::bail;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Result;
use crate::file_writer::SizedOutput;
use crate::file_writer::split_output_into_sections;
use crate::layout::Layout;
use crate::platform::Arch;
use crate::timing_phase;
use crate::verbose_timing_phase;
use crate::wasm::CustomSectionInput;
use crate::wasm::DebugSectionInput;
use crate::wasm::OutputDataChunk;
use crate::wasm::OutputDataSegment;
use crate::wasm::WASM_DEAD_INDEX;
use crate::wasm::Wasm;
use crate::wasm::WasmDataAddress;
use crate::wasm::WasmFunctionBody;
use crate::wasm::WasmGotMemSource;
use crate::wasm::WasmInputTargetFeature;
use crate::wasm::WasmLayout;
use crate::wasm::WasmObjectIndexMap;
use crate::wasm::WasmSymbol;
use crate::wasm::count_output_imports;
use crate::wasm::deferred_tls_template_pointer;
use crate::wasm::demangle_symbol_name;
use crate::wasm::memory_address_base;
use crate::wasm::output_section_id;
use crate::wasm::remap_wasm_index;
use crate::wasm::tls_reloc_value;
use crate::wasm::wasm_symbol_name_str;
use hashbrown::HashSet;
use leb128::write::signed_len as sleb128_size;
use leb128::write::unsigned_len as uleb128_size;
use rayon::prelude::*;
use std::borrow::Cow;
use std::ops::Range;
use wasm_encoder::ConstExpr;
use wasm_encoder::ElementSection;
use wasm_encoder::Elements;
use wasm_encoder::ExportSection;
use wasm_encoder::FunctionSection;
use wasm_encoder::GlobalSection;
use wasm_encoder::ImportSection;
use wasm_encoder::MemorySection;
use wasm_encoder::TableSection;
use wasm_encoder::TypeSection;

/// Write `value` as an unsigned LEB128 into `buf`, returning the number of bytes written.
pub(crate) fn write_uleb128(buf: &mut [u8], value: u64) -> usize {
    let mut writable = &mut *buf;
    leb128::write::unsigned(&mut writable, value).unwrap()
}

/// Write `value` as a signed LEB128 into `buf`, returning the number of bytes written.
pub(crate) fn write_sleb128(buf: &mut [u8], value: i64) -> usize {
    let mut writable = &mut *buf;
    leb128::write::signed(&mut writable, value).unwrap()
}

/// Write `value` as a 5-byte fixed-width unsigned LEB128. Used for wasm reloc slots that reserve
/// exactly 5 bytes regardless of the encoded value.
fn write_uleb128_5(buf: &mut [u8; 5], value: u32) {
    buf[0] = (value as u8 & 0x7f) | 0x80;
    buf[1] = ((value >> 7) as u8 & 0x7f) | 0x80;
    buf[2] = ((value >> 14) as u8 & 0x7f) | 0x80;
    buf[3] = ((value >> 21) as u8 & 0x7f) | 0x80;
    buf[4] = (value >> 28) as u8 & 0x0f;
}

/// Write `value` as a 5-byte fixed-width signed LEB128. The high three bits of the final byte are
/// sign-extended so the encoded form is canonical for any `i32`.
fn write_sleb128_5(buf: &mut [u8; 5], value: i32) {
    let v = value as u32;
    buf[0] = (v as u8 & 0x7f) | 0x80;
    buf[1] = ((v >> 7) as u8 & 0x7f) | 0x80;
    buf[2] = ((v >> 14) as u8 & 0x7f) | 0x80;
    buf[3] = ((v >> 21) as u8 & 0x7f) | 0x80;
    let last = (v >> 28) as u8 & 0x0f;
    let sign_ext = if value < 0 { 0x70 } else { 0x00 };
    buf[4] = last | sign_ext;
}

pub(crate) fn apply_relocation(
    bytes: &mut [u8],
    reloc: &object::wasm::Relocation,
    value: u32,
) -> crate::error::Result<()> {
    let offset = reloc.r_offset as usize;
    let size = usize::from(reloc.r_type.extent().unwrap_or(0));
    let end = offset
        .checked_add(size)
        .context("Wasm relocation offset overflow")?;
    let slot = bytes
        .get_mut(offset..end)
        .context("Wasm relocation slot out of range")?;
    match reloc.r_type {
        object::wasm::R_WASM_FUNCTION_INDEX_LEB
        | object::wasm::R_WASM_MEMORY_ADDR_LEB
        | object::wasm::R_WASM_TYPE_INDEX_LEB
        | object::wasm::R_WASM_GLOBAL_INDEX_LEB
        | object::wasm::R_WASM_EVENT_INDEX_LEB
        | object::wasm::R_WASM_TABLE_NUMBER_LEB => {
            let buf: &mut [u8; 5] = slot.try_into().expect("slot_size returned 5");
            write_uleb128_5(buf, value);
        }
        object::wasm::R_WASM_TABLE_INDEX_SLEB
        | object::wasm::R_WASM_TABLE_INDEX_REL_SLEB
        | object::wasm::R_WASM_MEMORY_ADDR_SLEB
        | object::wasm::R_WASM_MEMORY_ADDR_REL_SLEB
        | object::wasm::R_WASM_MEMORY_ADDR_TLS_SLEB => {
            let buf: &mut [u8; 5] = slot.try_into().expect("slot_size returned 5");
            write_sleb128_5(buf, value as i32);
        }
        object::wasm::R_WASM_TABLE_INDEX_I32
        | object::wasm::R_WASM_MEMORY_ADDR_I32
        | object::wasm::R_WASM_FUNCTION_OFFSET_I32
        | object::wasm::R_WASM_SECTION_OFFSET_I32
        | object::wasm::R_WASM_GLOBAL_INDEX_I32
        | object::wasm::R_WASM_FUNCTION_INDEX_I32 => {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        other => bail!(
            "unsupported Wasm relocation type {}",
            other.name().unwrap_or("unknown")
        ),
    }
    Ok(())
}

fn reloc_value_with_addend(base: u32, addend: i64) -> Result<u32> {
    let value = i64::from(base)
        .checked_add(addend)
        .context("Wasm relocation value overflow")?;
    u32::try_from(value).context("Wasm relocation value out of range")
}

/// Apply addend policy. Relative table/memory bases already include the addend.
fn finalize_reloc_value(reloc: &object::wasm::Relocation, base: u32) -> Result<u32> {
    if matches!(
        reloc.r_type,
        object::wasm::R_WASM_MEMORY_ADDR_REL_SLEB
            | object::wasm::R_WASM_TABLE_INDEX_REL_SLEB
            | object::wasm::R_WASM_MEMORY_ADDR_TLS_SLEB
    ) {
        Ok(base)
    } else {
        reloc_value_with_addend(base, reloc.r_addend)
    }
}

/// Resolve a code/data relocation to its output value using the symbol table from the same object.
fn resolve_reloc(
    index_map: &WasmObjectIndexMap,
    reloc: &object::wasm::Relocation,
    symbols: &[WasmSymbol],
    function_table_slots: &[u32],
    memory_base: u32,
    table_base: u32,
    tls_base: u32,
) -> Result<u32> {
    if reloc.r_type == object::wasm::R_WASM_TYPE_INDEX_LEB {
        return remap_wasm_index(&index_map.type_indices, reloc.r_index, "type");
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
            index_map.output_function_index(reloc.r_index as usize, sym)
        }
        object::wasm::R_WASM_GLOBAL_INDEX_LEB | object::wasm::R_WASM_GLOBAL_INDEX_I32 => {
            match sym.kind {
                object::wasm::SYM_TYPE_GLOBAL => {
                    if index_map
                        .undefined_globals
                        .get(sym.index as usize)
                        .copied()
                        .unwrap_or(false)
                    {
                        return Ok(u32::MAX);
                    }
                    remap_wasm_index(&index_map.global_indices, sym.index, "global")
                }
                object::wasm::SYM_TYPE_DATA => index_map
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
                object::wasm::SYM_TYPE_FUNCTION => index_map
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
            remap_wasm_index(&index_map.table_indices, sym.index, "table")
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
            let addr = index_map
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
            let func_out = index_map.output_function_index(reloc.r_index as usize, sym)?;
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
            bail!("event index relocations are not supported yet");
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

fn apply_resolved_reloc(
    index_map: &WasmObjectIndexMap,
    reloc: &object::wasm::Relocation,
    symbols: &[WasmSymbol],
    function_table_slots: &[u32],
    memory_base: u32,
    table_base: u32,
    tls_base: u32,
    buf: &mut [u8],
) -> Result<()> {
    let base = resolve_reloc(
        index_map,
        reloc,
        symbols,
        function_table_slots,
        memory_base,
        table_base,
        tls_base,
    )?;
    apply_relocation(buf, reloc, finalize_reloc_value(reloc, base)?)
}

fn relocs_in_index_range(
    relocs: &[object::wasm::Relocation],
    range: Range<u32>,
) -> &[object::wasm::Relocation] {
    let start = range.start as usize;
    let end = range.end as usize;
    relocs.get(start..end).unwrap_or(&[])
}

fn apply_section_reloc(
    index_map: &WasmObjectIndexMap,
    reloc: &object::wasm::Relocation,
    local_base: u32,
    symbols: &[WasmSymbol],
    function_table_slots: &[u32],
    memory_base: u32,
    table_base: u32,
    tls_base: u32,
    in_tls_template: bool,
    buf: &mut [u8],
) -> Result<()> {
    let mut reloc = *reloc;
    reloc.r_offset = reloc
        .r_offset
        .checked_sub(local_base)
        .context("Wasm relocation offset is before the body or payload start")?;
    // The passive template is shared. Per-thread TLS pointers are stored by `__wasm_init_tls`.
    if in_tls_template && deferred_tls_template_pointer(index_map, &reloc)?.is_some() {
        return Ok(());
    }
    apply_resolved_reloc(
        index_map,
        &reloc,
        symbols,
        function_table_slots,
        memory_base,
        table_base,
        tls_base,
        buf,
    )
}

pub(crate) fn write<'data, A: Arch<Platform = Wasm>>(
    sized_output: &mut SizedOutput<impl OutputFileData>,
    layout: &Layout<'data, Wasm>,
) -> Result<()> {
    timing_phase!("Write Wasm output");
    let (mut section_buffers, mut padding) =
        split_output_into_sections(layout, &mut sized_output.out);
    padding.fill_zero();

    let preamble = section_buffers
        .get_mut(crate::output_section_id::FILE_HEADER)
        .get_mut(..8)
        .context("Wasm output buffer is shorter than the 8-byte preamble")?;
    preamble[..4].copy_from_slice(&object::wasm::MAGIC);
    preamble[4..8].copy_from_slice(&object::wasm::VERSION.to_le_bytes());

    if let Some(unsupported) = layout.format_specific.unsupported_output.first() {
        bail!("Wasm {unsupported} emission is not implemented yet");
    }

    {
        timing_phase!("Copy Wasm metadata sections");
        write_metadata_sections(&layout.format_specific, &mut section_buffers)?;
    }
    {
        timing_phase!("Write Wasm code section");
        write_code_section(
            &layout.format_specific,
            section_buffers.get_mut(output_section_id::WASM_CODE),
        )?;
    }
    {
        timing_phase!("Write Wasm data section");
        write_data_section(
            &layout.format_specific,
            section_buffers.get_mut(output_section_id::WASM_DATA),
        )?;
    }

    Ok(())
}

fn write_metadata_sections(
    layout: &WasmLayout<'_>,
    section_buffers: &mut crate::output_section_map::OutputSectionMap<&mut [u8]>,
) -> Result<()> {
    let encoded = &layout.encoded_metadata;
    copy_encoded_section(
        encoded.ty.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_TYPE),
    )?;
    copy_encoded_section(
        encoded.import.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_IMPORT),
    )?;
    copy_encoded_section(
        encoded.function.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_FUNCTION),
    )?;
    copy_encoded_section(
        encoded.table.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_TABLE),
    )?;
    copy_encoded_section(
        encoded.memory.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_MEMORY),
    )?;
    copy_encoded_section(
        encoded.global.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_GLOBAL),
    )?;
    copy_encoded_section(
        encoded.export.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_EXPORT),
    )?;
    copy_encoded_section(
        encoded.element.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_ELEMENT),
    )?;
    copy_encoded_section(
        encoded.data_count.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_DATA_COUNT),
    )?;
    copy_encoded_section(
        encoded.start.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_START),
    )?;
    copy_encoded_section(
        encoded.name.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_NAME),
    )?;
    copy_encoded_section(
        encoded.target_features.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_TARGET_FEATURES),
    )?;
    copy_encoded_section(
        encoded.custom.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_CUSTOM),
    )?;
    copy_encoded_section(
        encoded.debug.as_ref(),
        section_buffers.get_mut(output_section_id::WASM_DEBUG),
    )?;
    Ok(())
}

fn copy_encoded_section(encoded: Option<&Vec<u8>>, out: &mut [u8]) -> Result<()> {
    match encoded {
        Some(encoded) => {
            ensure!(
                out.len() == encoded.len(),
                "Wasm metadata section size allocated {}, encoded {}",
                out.len(),
                encoded.len()
            );
            out.copy_from_slice(encoded);
        }
        None => {
            ensure!(
                out.is_empty(),
                "Wasm metadata section unexpectedly allocated {} bytes",
                out.len()
            );
        }
    }
    Ok(())
}

/// Section envelope size: 1-byte id + payload size LEB + payload.
fn wasm_section_size(payload_size: u64) -> u64 {
    1 + uleb128_size(payload_size) as u64 + payload_size
}

/// Output offset of each function body within the CODE section payload.
///
/// The first body starts after the function-count LEB, matching wasm-ld's `outSecOff`.
fn output_function_offsets(bodies: &[WasmFunctionBody<'_>]) -> Result<Vec<u32>> {
    let mut offset = u32::try_from(uleb128_size(bodies.len() as u64))
        .context("Wasm code section size overflow")?;
    let mut offsets = Vec::with_capacity(bodies.len());
    for body in bodies {
        offsets.push(offset);
        let body_len = u32::try_from(body.bytes.len()).context("Wasm function body too large")?;
        let prefix = u32::try_from(uleb128_size(u64::from(body_len)))
            .context("Wasm function body size overflow")?;
        offset = offset
            .checked_add(prefix)
            .and_then(|offset| offset.checked_add(body_len))
            .context("Wasm code section size overflow")?;
    }
    Ok(offsets)
}

/// Length of the locals declaration at the start of a function body.
///
/// DWARF code addresses point at the instructions, which start after the locals declaration, not
/// at the body size prefix.
fn function_code_prefix_len(bytes: &[u8]) -> Result<u32> {
    let mut reader = bytes;
    let local_count =
        leb128::read::unsigned(&mut reader).context("invalid Wasm function locals count")?;
    for _ in 0..local_count {
        let _local_count =
            leb128::read::unsigned(&mut reader).context("invalid Wasm function local count")?;
        let (_, rest) = reader
            .split_first()
            .context("truncated Wasm function local type")?;
        reader = rest;
    }
    u32::try_from(bytes.len() - reader.len()).context("Wasm function locals prefix too large")
}

fn code_section_payload_size(bodies: &[WasmFunctionBody<'_>]) -> u64 {
    let count_leb_size = uleb128_size(bodies.len() as u64) as u64;
    let bodies_with_prefix_total: u64 = bodies
        .iter()
        .map(|b| {
            let body_len = b.bytes.len() as u64;
            uleb128_size(body_len) as u64 + body_len
        })
        .sum();
    count_leb_size + bodies_with_prefix_total
}

pub(crate) fn compute_code_section_size(bodies: &[WasmFunctionBody<'_>]) -> u64 {
    if bodies.is_empty() {
        return 0;
    }
    wasm_section_size(code_section_payload_size(bodies))
}

fn output_data_segment_count(segments: &[OutputDataSegment<'_>]) -> u32 {
    u32::try_from(segments.len()).unwrap_or(u32::MAX)
}

fn output_data_has_passive(segments: &[OutputDataSegment<'_>]) -> bool {
    segments.iter().any(|segment| segment.passive)
}

fn data_section_payload_size(segments: &[OutputDataSegment<'_>], segment_count: u32) -> u64 {
    let count_leb_size = uleb128_size(u64::from(segment_count)) as u64;
    let segments_total: u64 = segments
        .iter()
        .map(|segment| u64::from(segment.encoded_output_size))
        .sum();
    count_leb_size + segments_total
}

pub(crate) fn compute_data_section_size(segments: &[OutputDataSegment<'_>]) -> u64 {
    let segment_count = output_data_segment_count(segments);
    if segment_count == 0 {
        return 0;
    }
    wasm_section_size(data_section_payload_size(segments, segment_count))
}

fn data_segment_encoded_size(data_len: usize, active_header: Option<(u32, u32)>) -> Result<u32> {
    let data_len = u32::try_from(data_len).context("Wasm data segment too large")?;
    let payload_len = uleb128_size(u64::from(data_len)) as u32 + data_len;
    let Some((memory_index, init_len)) = active_header else {
        return payload_len
            .checked_add(1)
            .context("Wasm data segment size overflow");
    };
    let header = if memory_index == 0 {
        1
    } else {
        1 + uleb128_size(u64::from(memory_index)) as u32
    };
    header
        .checked_add(init_len)
        .and_then(|n| n.checked_add(payload_len))
        .context("Wasm data segment size overflow")
}

/// Encoded size of one segment in the data section payload. See `data` in
/// <https://webassembly.github.io/spec/core/binary/modules.html#data-section>.
pub(crate) fn wasm_data_segment_encoded_size(
    kind: &wasmparser::DataKind<'_>,
    data_len: usize,
) -> Result<u32> {
    let active_header = match kind {
        wasmparser::DataKind::Passive => None,
        wasmparser::DataKind::Active {
            memory_index,
            offset_expr,
        } => {
            let body = const_expr_body(offset_expr)
                .context("Wasm const expression is missing end opcode")?;
            let init_len =
                u32::try_from(body.len() + 1).context("Wasm const expression too large")?;
            Some((*memory_index, init_len))
        }
    };
    data_segment_encoded_size(data_len, active_header)
}

pub(crate) fn output_data_segment_encoded_size(
    data_len: usize,
    output_memory_offset: u32,
    output_memory_index: u32,
    passive: bool,
) -> Result<u32> {
    let active_header = (!passive).then(|| {
        // `i32.const` + SLEB + `end`
        let init_len = 1 + sleb128_size(i64::from(output_memory_offset)) as u32 + 1;
        (output_memory_index, init_len)
    });
    data_segment_encoded_size(data_len, active_header)
}

// Each `WasmFunctionBody.bytes` is the raw body content (locals + operators) without a size prefix.
fn write_code_section(wasm_layout: &WasmLayout<'_>, out: &mut [u8]) -> Result<()> {
    let bodies = &wasm_layout.function_bodies;
    let object_index_maps = &wasm_layout.object_index_maps;
    let object_code_relocations = &wasm_layout.object_code_relocations;
    let per_object_symbols = &wasm_layout.per_object_symbols;
    let function_table_slots = &wasm_layout.function_table_slots;
    let memory_base = wasm_layout.memory_base;
    let table_base = wasm_layout.table_base;
    let tls_base = wasm_layout.tls_base;

    if bodies.is_empty() {
        ensure!(
            out.is_empty(),
            "Wasm code section buffer is {} bytes but no bodies to write",
            out.len()
        );
        return Ok(());
    }

    let mut pos = 0;

    // Section id.
    out[pos] = object::wasm::SEC_CODE.0;
    pos += 1;

    let count = bodies.len() as u64;
    let payload_size = code_section_payload_size(bodies);

    pos += write_uleb128(&mut out[pos..], payload_size);
    pos += write_uleb128(&mut out[pos..], count);
    let bodies_region_start = pos;

    // Split the body region into non-overlapping slots, then emit in parallel.
    let mut body_slots: Vec<(&mut [u8], &WasmFunctionBody<'_>)> = Vec::with_capacity(bodies.len());
    {
        verbose_timing_phase!("Split Wasm code body slots");
        let mut rest = &mut out[bodies_region_start..];
        for body in bodies {
            let body_len = body.bytes.len() as u64;
            let slot_len = uleb128_size(body_len) + body.bytes.len();
            ensure!(
                rest.len() >= slot_len,
                "Wasm code section body slot overflow (need {slot_len}, have {})",
                rest.len()
            );
            let (slot, next) = rest.split_at_mut(slot_len);
            body_slots.push((slot, body));
            rest = next;
        }
        ensure!(
            rest.is_empty(),
            "Wasm code section has {} trailing unused bytes after body slots",
            rest.len()
        );
    }

    {
        verbose_timing_phase!("Emit Wasm code bodies");
        body_slots
            .into_par_iter()
            .try_for_each(|(slot, body)| -> Result<()> {
                verbose_timing_phase!("Emit Wasm code body");
                let body_len = body.bytes.len() as u64;
                let pos = write_uleb128(slot, body_len);
                let len = body.bytes.len();
                slot[pos..pos + len].copy_from_slice(&body.bytes);
                let body_bytes = &mut slot[pos..pos + len];
                let index_map = &object_index_maps[body.object_index];
                let symbols = &per_object_symbols[body.object_index];
                let object_relocs = object_code_relocations
                    .get(body.object_index)
                    .map_or(&[][..], Vec::as_slice);
                for reloc in relocs_in_index_range(object_relocs, body.reloc_range.clone()) {
                    apply_section_reloc(
                        index_map,
                        reloc,
                        body.code_offset,
                        symbols,
                        function_table_slots,
                        memory_base,
                        table_base,
                        tls_base,
                        false,
                        body_bytes,
                    )?;
                }
                Ok(())
            })?;
    }

    Ok(())
}

const DATA_BATCH_TARGET_BYTES: usize = 128 * 1024;
const DATA_BATCH_MAX_CHUNKS: usize = 512;
const ZERO_FILL_BATCH_BYTES: usize = 256 * 1024;

enum DataWriteBatch<'out> {
    Chunks {
        buf: &'out mut [u8],
        base_offset_in_seg: u32,
        chunk_range: Range<u32>,
        tls_template: bool,
    },
    ZeroFill {
        buf: &'out mut [u8],
    },
}

fn write_data_section(wasm_layout: &WasmLayout<'_>, out: &mut [u8]) -> Result<()> {
    let segments = &wasm_layout.output_data_segments;
    let chunks = &wasm_layout.output_data_chunks;
    let segment_count = output_data_segment_count(segments);
    if segment_count == 0 {
        ensure!(
            out.is_empty(),
            "Wasm data section buffer is {} bytes but no segments to write",
            out.len()
        );
        return Ok(());
    }

    let mut pos = 0;
    out[pos] = object::wasm::SEC_DATA.0;
    pos += 1;

    let payload_size = data_section_payload_size(segments, segment_count);
    pos += write_uleb128(&mut out[pos..], payload_size);
    pos += write_uleb128(&mut out[pos..], u64::from(segment_count));

    let mut batches: Vec<DataWriteBatch<'_>> = Vec::new();
    {
        verbose_timing_phase!("Write Wasm data segment headers and split batches");
        let mut rest = &mut out[pos..];
        for segment in segments {
            let slot_len = segment.encoded_output_size as usize;
            ensure!(
                rest.len() >= slot_len,
                "Wasm data section segment slot overflow (need {slot_len}, have {})",
                rest.len()
            );
            let (slot, next) = rest.split_at_mut(slot_len);
            rest = next;

            let header_len = write_data_segment_header(slot, segment)?;
            let payload = &mut slot[header_len..];
            ensure!(
                payload.len() == segment.size as usize,
                "Wasm data segment payload size {} != {}",
                payload.len(),
                segment.size
            );
            if segment.size == 0 {
                continue;
            }
            if segment.zero_filled_bss {
                for slice in payload.chunks_mut(ZERO_FILL_BATCH_BYTES) {
                    batches.push(DataWriteBatch::ZeroFill { buf: slice });
                }
            } else {
                split_segment_chunks_into_batches(payload, segment, chunks, &mut batches)?;
            }
        }
        ensure!(
            rest.is_empty(),
            "Wasm data section has {} trailing unused bytes after segment slots",
            rest.len()
        );
    }

    let object_index_maps = &wasm_layout.object_index_maps;
    let object_data_relocations = &wasm_layout.object_data_relocations;
    let per_object_symbols = &wasm_layout.per_object_symbols;
    let function_table_slots = &wasm_layout.function_table_slots;
    let memory_base = wasm_layout.memory_base;
    let table_base = wasm_layout.table_base;
    let tls_base = wasm_layout.tls_base;

    let emit_batch = |batch: DataWriteBatch<'_>| -> Result<()> {
        verbose_timing_phase!("Emit Wasm data batch");
        match batch {
            DataWriteBatch::ZeroFill { buf } => {
                buf.fill(0);
            }
            DataWriteBatch::Chunks {
                buf,
                base_offset_in_seg,
                chunk_range,
                tls_template,
            } => {
                let mut local_cursor = 0usize;
                for chunk in &chunks[chunk_range.start as usize..chunk_range.end as usize] {
                    let rel_start = (chunk.offset_in_segment - base_offset_in_seg) as usize;
                    if rel_start > local_cursor {
                        buf[local_cursor..rel_start].fill(0);
                    }
                    let rel_end = rel_start + chunk.data.len();
                    let dst = &mut buf[rel_start..rel_end];
                    dst.copy_from_slice(chunk.data);
                    if !chunk.reloc_range.is_empty() {
                        let obj_idx = chunk.object_index as usize;
                        let index_map = &object_index_maps[obj_idx];
                        let symbols = per_object_symbols[obj_idx];
                        let object_relocs = object_data_relocations
                            .get(obj_idx)
                            .map_or(&[][..], Vec::as_slice);
                        for reloc in relocs_in_index_range(object_relocs, chunk.reloc_range.clone())
                        {
                            apply_section_reloc(
                                index_map,
                                reloc,
                                chunk.payload_start,
                                symbols,
                                function_table_slots,
                                memory_base,
                                table_base,
                                tls_base,
                                tls_template,
                                dst,
                            )?;
                        }
                    }
                    local_cursor = rel_end;
                }
                if local_cursor < buf.len() {
                    buf[local_cursor..].fill(0);
                }
            }
        }
        Ok(())
    };

    {
        verbose_timing_phase!("Emit Wasm data segments");
        if batches.len() <= 1 {
            for batch in batches {
                emit_batch(batch)?;
            }
        } else {
            batches.into_par_iter().try_for_each(emit_batch)?;
        }
    }

    Ok(())
}

fn write_data_segment_header(out: &mut [u8], segment: &OutputDataSegment<'_>) -> Result<usize> {
    let mut pos = 0;
    if segment.passive {
        out[pos] = 0x01;
        pos += 1;
    } else if segment.output_memory_index == 0 {
        out[pos] = 0x00;
        pos += 1;
        pos = write_active_offset_expr(out, pos, segment.output_memory_offset)?;
    } else {
        out[pos] = 0x02;
        pos += 1;
        pos += write_uleb128(&mut out[pos..], u64::from(segment.output_memory_index));
        pos = write_active_offset_expr(out, pos, segment.output_memory_offset)?;
    }
    pos += write_uleb128(&mut out[pos..], u64::from(segment.size));
    Ok(pos)
}

fn split_segment_chunks_into_batches<'out>(
    payload: &'out mut [u8],
    segment: &OutputDataSegment<'_>,
    chunks: &[OutputDataChunk<'_>],
    batches: &mut Vec<DataWriteBatch<'out>>,
) -> Result<()> {
    let mut rest = payload;
    let mut cursor_in_seg = 0usize;
    let mut chunk_idx = segment.chunk_range.start as usize;
    let chunk_end = segment.chunk_range.end as usize;
    let seg_size = segment.size as usize;

    while chunk_idx < chunk_end {
        let batch_chunk_start = chunk_idx;
        let batch_byte_start = cursor_in_seg;
        let mut last_chunk_end = batch_byte_start;

        while chunk_idx < chunk_end {
            let chunk = &chunks[chunk_idx];
            last_chunk_end = chunk.offset_in_segment as usize + chunk.data.len();
            chunk_idx += 1;
            if chunk_idx - batch_chunk_start >= DATA_BATCH_MAX_CHUNKS
                || last_chunk_end - batch_byte_start >= DATA_BATCH_TARGET_BYTES
            {
                break;
            }
        }

        let batch_byte_end = if chunk_idx == chunk_end {
            seg_size
        } else {
            last_chunk_end
        };
        let batch_len = batch_byte_end
            .checked_sub(batch_byte_start)
            .context("Wasm data batch length underflow")?;
        let (buf, next) = rest.split_at_mut(batch_len);
        batches.push(DataWriteBatch::Chunks {
            buf,
            base_offset_in_seg: batch_byte_start as u32,
            chunk_range: batch_chunk_start as u32..chunk_idx as u32,
            tls_template: segment.tls_template,
        });
        rest = next;
        cursor_in_seg = batch_byte_end;
    }

    ensure!(
        rest.is_empty(),
        "Wasm data segment has {} trailing bytes after chunk batches",
        rest.len()
    );
    Ok(())
}

fn write_active_offset_expr(out: &mut [u8], mut pos: usize, offset: u32) -> Result<usize> {
    out[pos] = 0x41;
    pos += 1;
    let offset_i32 = i32::try_from(offset)
        .with_context(|| format!("Wasm data segment memory offset {offset}"))?;
    pos += write_sleb128(&mut out[pos..], i64::from(offset_i32));
    out[pos] = 0x0b;
    pos += 1;
    Ok(pos)
}

/// Build a `type` section from a list of function types in output order. Callers must have
/// already done dedup across input modules.
pub(crate) fn build_type_section(types: &[wasmparser::FuncType]) -> Result<TypeSection> {
    let mut section = TypeSection::new();
    for ty in types {
        let params: Vec<wasm_encoder::ValType> = ty
            .params()
            .iter()
            .copied()
            .map(convert_val_type)
            .collect::<Result<_>>()?;
        let results: Vec<wasm_encoder::ValType> = ty
            .results()
            .iter()
            .copied()
            .map(convert_val_type)
            .collect::<Result<_>>()?;
        section.ty().function(params, results);
    }
    Ok(section)
}

/// Build an `import` section. `type_index` for function imports must be the output type index.
pub(crate) fn build_import_section(imports: &[OutputImport<'_>]) -> Result<ImportSection> {
    let mut section = ImportSection::new();
    for import in imports {
        let entity = match import.entity {
            OutputImportEntity::Function { type_index } => {
                wasm_encoder::EntityType::Function(type_index)
            }
            OutputImportEntity::Global(ty) => {
                wasm_encoder::EntityType::Global(convert_global_type(ty)?)
            }
            OutputImportEntity::Memory(ty) => {
                wasm_encoder::EntityType::Memory(convert_memory_type(ty))
            }
            OutputImportEntity::Table(ty) => {
                wasm_encoder::EntityType::Table(convert_table_type(ty)?)
            }
        };
        section.import(import.module, import.name, entity);
    }
    Ok(section)
}

/// Build a `function` section. Each entry is the (output) type index of a module-defined
/// function, in `code` section order.
pub(crate) fn build_function_section(type_indices: &[u32]) -> FunctionSection {
    let mut section = FunctionSection::new();
    for &type_index in type_indices {
        section.function(type_index);
    }
    section
}

/// Build a `global` section from `(type, init_expr_bytes)` pairs. The init-expr bytes are the
/// raw const-expression bytes from the input *without* the trailing `end` opcode; the encoder
/// re-appends `end` itself.
pub(crate) fn build_global_section(globals: &[OutputGlobal<'_>]) -> Result<GlobalSection> {
    let mut section = GlobalSection::new();
    for global in globals {
        let init_expr = wasm_encoder::ConstExpr::raw(global.init_expr_body.iter().copied());
        section.global(convert_global_type(global.ty)?, &init_expr);
    }
    Ok(section)
}

pub(crate) fn build_table_section(tables: &[wasmparser::TableType]) -> Result<TableSection> {
    let mut section = TableSection::new();
    for &table in tables {
        section.table(convert_table_type(table)?);
    }
    Ok(section)
}

/// One active element segment on table 0. Functions occupy slots `table_base..`.
pub(crate) fn build_element_section(element_functions: &[u32], table_base: u32) -> ElementSection {
    let mut section = ElementSection::new();
    if element_functions.is_empty() {
        return section;
    }
    let offset = ConstExpr::i32_const(table_base as i32);
    section.active(
        Some(0),
        &offset,
        Elements::Functions(std::borrow::Cow::Borrowed(element_functions)),
    );
    section
}

pub(crate) fn build_memory_section(memories: &[wasmparser::MemoryType]) -> MemorySection {
    let mut section = MemorySection::new();
    for &memory in memories {
        section.memory(convert_memory_type(memory));
    }
    section
}

/// Build an `export` section.
pub(crate) fn build_export_section(exports: &[OutputExport<'_>]) -> ExportSection {
    let mut section = ExportSection::new();
    for export in exports {
        section.export(export.name, convert_export_kind(export.kind), export.index);
    }
    section
}

#[derive(Debug, Copy, Clone)]
pub(crate) struct OutputImport<'a> {
    pub(crate) module: &'a str,
    pub(crate) name: &'a str,
    pub(crate) entity: OutputImportEntity,
}

#[derive(Debug, Copy, Clone)]
pub(crate) enum OutputImportEntity {
    Function { type_index: u32 },
    Global(wasmparser::GlobalType),
    Memory(wasmparser::MemoryType),
    Table(wasmparser::TableType),
}

#[derive(Debug, Clone)]
pub(crate) struct OutputGlobal<'a> {
    pub(crate) ty: wasmparser::GlobalType,
    /// Const-expression body without the trailing `end` opcode.
    pub(crate) init_expr_body: Cow<'a, [u8]>,
}

#[derive(Debug, Copy, Clone)]
pub(crate) struct OutputExport<'a> {
    pub(crate) name: &'a str,
    pub(crate) kind: wasmparser::ExternalKind,
    pub(crate) index: u32,
}

/// Strip the trailing `end` (0x0b) opcode from a wasmparser-parsed const expression so the
/// bytes are suitable for `wasm_encoder::ConstExpr::raw`. Returns `None` if the buffer doesn't
/// terminate with `end`, which would indicate a malformed input.
pub(crate) fn const_expr_body<'a>(expr: &wasmparser::ConstExpr<'a>) -> Option<&'a [u8]> {
    let mut reader = expr.get_binary_reader();
    let n = reader.bytes_remaining();
    let bytes = reader.read_bytes(n).ok()?;
    bytes.strip_suffix(&[0x0b])
}

fn convert_val_type(t: wasmparser::ValType) -> Result<wasm_encoder::ValType> {
    Ok(match t {
        wasmparser::ValType::I32 => wasm_encoder::ValType::I32,
        wasmparser::ValType::I64 => wasm_encoder::ValType::I64,
        wasmparser::ValType::F32 => wasm_encoder::ValType::F32,
        wasmparser::ValType::F64 => wasm_encoder::ValType::F64,
        wasmparser::ValType::V128 => wasm_encoder::ValType::V128,
        wasmparser::ValType::Ref(_) => bail!("reference value types are not supported yet"),
    })
}

fn convert_global_type(t: wasmparser::GlobalType) -> Result<wasm_encoder::GlobalType> {
    Ok(wasm_encoder::GlobalType {
        val_type: convert_val_type(t.content_type)?,
        mutable: t.mutable,
        shared: t.shared,
    })
}

fn convert_table_type(table: wasmparser::TableType) -> Result<wasm_encoder::TableType> {
    ensure!(
        table.element_type.is_func_ref(),
        "only funcref tables are supported (got {:?})",
        table.element_type
    );
    Ok(wasm_encoder::TableType {
        element_type: wasm_encoder::RefType::FUNCREF,
        minimum: table.initial,
        maximum: table.maximum,
        table64: table.table64,
        shared: table.shared,
    })
}

fn convert_memory_type(t: wasmparser::MemoryType) -> wasm_encoder::MemoryType {
    wasm_encoder::MemoryType {
        minimum: t.initial,
        maximum: t.maximum,
        memory64: t.memory64,
        shared: t.shared,
        page_size_log2: t.page_size_log2,
    }
}

fn convert_export_kind(k: wasmparser::ExternalKind) -> wasm_encoder::ExportKind {
    match k {
        wasmparser::ExternalKind::Func | wasmparser::ExternalKind::FuncExact => {
            wasm_encoder::ExportKind::Func
        }
        wasmparser::ExternalKind::Table => wasm_encoder::ExportKind::Table,
        wasmparser::ExternalKind::Memory => wasm_encoder::ExportKind::Memory,
        wasmparser::ExternalKind::Global => wasm_encoder::ExportKind::Global,
        wasmparser::ExternalKind::Tag => wasm_encoder::ExportKind::Tag,
    }
}

#[derive(Debug, Default)]
pub(crate) struct EncodedMetadata {
    ty: Option<Vec<u8>>,
    import: Option<Vec<u8>>,
    function: Option<Vec<u8>>,
    global: Option<Vec<u8>>,
    export: Option<Vec<u8>>,
    memory: Option<Vec<u8>>,
    table: Option<Vec<u8>>,
    element: Option<Vec<u8>>,
    data_count: Option<Vec<u8>>,
    start: Option<Vec<u8>>,
    name: Option<Vec<u8>>,
    target_features: Option<Vec<u8>>,
    custom: Option<Vec<u8>>,
    debug: Option<Vec<u8>>,
}

impl EncodedMetadata {
    pub(crate) fn add_sizes_to(
        &self,
        sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    ) {
        add_encoded_section_size(sizes, crate::wasm::part_id::WASM_TYPE, self.ty.as_ref());
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_IMPORT,
            self.import.as_ref(),
        );
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_FUNCTION,
            self.function.as_ref(),
        );
        add_encoded_section_size(sizes, crate::wasm::part_id::WASM_TABLE, self.table.as_ref());
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_MEMORY,
            self.memory.as_ref(),
        );
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_GLOBAL,
            self.global.as_ref(),
        );
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_EXPORT,
            self.export.as_ref(),
        );
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_ELEMENT,
            self.element.as_ref(),
        );
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_DATA_COUNT,
            self.data_count.as_ref(),
        );
        add_encoded_section_size(sizes, crate::wasm::part_id::WASM_START, self.start.as_ref());
        add_encoded_section_size(sizes, crate::wasm::part_id::WASM_NAME, self.name.as_ref());
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_TARGET_FEATURES,
            self.target_features.as_ref(),
        );
        add_encoded_section_size(
            sizes,
            crate::wasm::part_id::WASM_CUSTOM,
            self.custom.as_ref(),
        );
        add_encoded_section_size(sizes, crate::wasm::part_id::WASM_DEBUG, self.debug.as_ref());
    }
}

fn add_encoded_section_size(
    sizes: &mut crate::output_section_part_map::OutputSectionPartMap<u64>,
    part_id: crate::part_id::PartId,
    section: Option<&Vec<u8>>,
) {
    if let Some(bytes) = section {
        sizes.increment(part_id, bytes.len() as u64);
    }
}

pub(crate) fn encode_metadata_sections(
    layout: &WasmLayout<'_>,
    emit_name: bool,
    emit_target_features: bool,
) -> Result<EncodedMetadata> {
    timing_phase!("Encode Wasm metadata sections");
    let mut encoded = EncodedMetadata::default();

    {
        timing_phase!("Encode Wasm type section");
        let type_section = build_type_section(&layout.output_types)?;
        if !type_section.is_empty() {
            encoded.ty = Some(encode_wasm_section(&type_section));
        }
    }

    {
        timing_phase!("Encode Wasm import section");
        let import_section = build_import_section(&layout.imports)?;
        if !import_section.is_empty() {
            encoded.import = Some(encode_wasm_section(&import_section));
        }
    }

    {
        timing_phase!("Encode Wasm function section");
        let function_section = build_function_section(&layout.function_type_indices);
        if !function_section.is_empty() {
            encoded.function = Some(encode_wasm_section(&function_section));
        }
    }

    {
        timing_phase!("Encode Wasm global section");
        let global_section = build_global_section(&layout.globals)?;
        if !global_section.is_empty() {
            encoded.global = Some(encode_wasm_section(&global_section));
        }
    }

    {
        timing_phase!("Encode Wasm export section");
        let export_section = build_export_section(&layout.exports);
        if !export_section.is_empty() {
            encoded.export = Some(encode_wasm_section(&export_section));
        }
    }

    {
        timing_phase!("Encode Wasm memory section");
        let memory_section = build_memory_section(&layout.memories);
        if !memory_section.is_empty() {
            encoded.memory = Some(encode_wasm_section(&memory_section));
        }
    }

    if !layout.tables.is_empty() {
        timing_phase!("Encode Wasm table section");
        let table_section = build_table_section(&layout.tables)?;
        encoded.table = Some(encode_wasm_section(&table_section));
    }

    if !layout.element_functions.is_empty() {
        timing_phase!("Encode Wasm element section");
        let element_section = build_element_section(&layout.element_functions, layout.table_base);
        encoded.element = Some(encode_wasm_section(&element_section));
    }

    {
        timing_phase!("Encode Wasm name section");
        if emit_name && let Some(name_section) = build_name_section(layout) {
            encoded.name = Some(name_section);
        }
    }

    {
        timing_phase!("Encode Wasm target_features section");
        // Still merge and check features when the section itself is omitted.
        let target_features = build_target_features_section(
            &layout.target_feature_inputs,
            layout.extra_features,
            layout.features,
            layout.check_features,
        )?;
        if emit_target_features && let Some(target_features) = target_features {
            encoded.target_features = Some(encode_wasm_section(&target_features));
        }
    }

    {
        timing_phase!("Encode Wasm data count section");
        // Validators reject `memory.init` / `data.drop` without this section. A remaining
        // passive segment emits it too.
        if layout.code_references_data_segment
            || output_data_has_passive(&layout.output_data_segments)
        {
            let count = output_data_segment_count(&layout.output_data_segments);
            encoded.data_count = Some(encode_wasm_section(&wasm_encoder::DataCountSection {
                count,
            }));
        }
    }

    if let Some(function_index) = layout.start_function {
        encoded.start = Some(encode_wasm_section(&wasm_encoder::StartSection {
            function_index,
        }));
    }

    {
        timing_phase!("Encode Wasm custom sections");
        encoded.custom = build_custom_sections(&layout.custom_sections)?;
    }

    encoded.debug = build_debug_sections(layout)?;

    Ok(encoded)
}

/// Base offsets of input debug sections within the concatenated payload for their name.
type DebugSectionBases = hashbrown::HashMap<(usize, u32), u32>;

fn build_custom_sections(sections: &[CustomSectionInput<'_>]) -> Result<Option<Vec<u8>>> {
    use wasm_encoder::Section as _;

    let mut by_name: indexmap::IndexMap<&[u8], Vec<&[u8]>> = indexmap::IndexMap::new();
    for section in sections {
        if section.data.is_empty() {
            continue;
        }
        by_name.entry(section.name).or_default().push(section.data);
    }

    if by_name.is_empty() {
        return Ok(None);
    }

    let mut out = Vec::new();
    for (name, chunks) in &by_name {
        let name = std::str::from_utf8(name).context("custom section name is not valid UTF-8")?;
        let data: Cow<'_, [u8]> = if chunks.len() == 1 {
            Cow::Borrowed(chunks[0])
        } else {
            let total: usize = chunks.iter().map(|chunk| chunk.len()).sum();
            let mut merged = Vec::with_capacity(total);
            for chunk in chunks {
                merged.extend_from_slice(chunk);
            }
            Cow::Owned(merged)
        };
        let section = wasm_encoder::CustomSection {
            name: name.into(),
            data,
        };
        section.append_to(&mut out);
    }
    Ok(Some(out))
}

fn build_debug_sections(layout: &WasmLayout<'_>) -> Result<Option<Vec<u8>>> {
    use wasm_encoder::Section as _;

    let mut by_name: indexmap::IndexMap<&[u8], Vec<DebugSectionInput<'_>>> =
        indexmap::IndexMap::new();
    for section in &layout.debug_sections {
        by_name.entry(section.name).or_default().push(*section);
    }

    if by_name.is_empty() {
        return Ok(None);
    }

    // Assign each input section a base offset within the concatenated payload for its name.
    // Empty sections still get an offset; they just don't contribute any bytes.
    let mut bases = DebugSectionBases::new();
    for group in by_name.values() {
        let mut offset = 0u32;
        for section in group {
            let len = u32::try_from(section.data.len()).context("Wasm debug section too large")?;
            bases.insert((section.object_index, section.section_index), offset);
            offset = offset
                .checked_add(len)
                .context("Wasm debug section size overflow")?;
        }
    }

    let function_offsets = output_function_offsets(&layout.function_bodies)?;

    let mut out = Vec::new();
    for (name, group) in &by_name {
        let total_len = group.iter().try_fold(0u32, |total, section| {
            total
                .checked_add(
                    u32::try_from(section.data.len()).context("Wasm debug section too large")?,
                )
                .context("Wasm debug section size overflow")
        })?;
        if total_len == 0 {
            continue;
        }

        let mut payload = vec![0u8; total_len as usize];
        for section in group {
            let base = debug_section_base(&bases, section.object_index, section.section_index)?;
            let start = base as usize;
            let end = start + section.data.len();
            payload[start..end].copy_from_slice(section.data);
        }
        for section in group {
            let base = debug_section_base(&bases, section.object_index, section.section_index)?;
            for reloc in section.relocations {
                apply_debug_reloc(
                    layout,
                    &bases,
                    name,
                    &function_offsets,
                    section.object_index,
                    base,
                    reloc,
                    &mut payload,
                )?;
            }
        }

        let name = std::str::from_utf8(name).context("debug section name is not valid UTF-8")?;
        let section = wasm_encoder::CustomSection {
            name: name.into(),
            data: payload.as_slice().into(),
        };
        section.append_to(&mut out);
    }

    if out.is_empty() {
        Ok(None)
    } else {
        Ok(Some(out))
    }
}

fn debug_section_base(
    bases: &DebugSectionBases,
    object_index: usize,
    section_index: u32,
) -> Result<u32> {
    bases
        .get(&(object_index, section_index))
        .copied()
        .with_context(|| {
            format!(
                "Wasm debug section {section_index} of object {object_index} is not in the output"
            )
        })
}

/// Whether a symbol referenced by a debug relocation was removed from the output.
///
/// Debug info is allowed to reference functions, globals, and data that the linker removes. Those
/// references are written as tombstones rather than resolved to a real output index or address.
fn debug_symbol_was_removed(
    index_map: &WasmObjectIndexMap,
    symbol_offset: usize,
    sym: &WasmSymbol,
) -> bool {
    match sym.kind {
        object::wasm::SYM_TYPE_FUNCTION => {
            index_map.function_indices.get(sym.index as usize).copied() == Some(WASM_DEAD_INDEX)
        }
        object::wasm::SYM_TYPE_GLOBAL => {
            index_map.global_indices.get(sym.index as usize).copied() == Some(WASM_DEAD_INDEX)
        }
        object::wasm::SYM_TYPE_DATA => matches!(
            index_map.data_addresses.get(symbol_offset),
            Some(WasmDataAddress::Missing)
        ),
        _ => false,
    }
}

/// Value used for a debug relocation whose target was removed.
///
/// `.debug_ranges` and `.debug_loc` already use `-1` to mean "base address selection", so they use
/// `-2` instead. Other debug sections use `-1`.
fn debug_tombstone(section_name: &[u8]) -> u32 {
    if section_name == b".debug_ranges" || section_name == b".debug_loc" {
        0xFFFF_FFFE
    } else {
        0xFFFF_FFFF
    }
}

/// Apply one relocation to a debug section that has already been copied into its merged payload.
///
/// `input_base` is the offset of the input section within `buf`. Custom-section relocation offsets
/// are already relative to the start of that input section's payload, so the patch location is
/// `input_base + r_offset`.
fn apply_debug_reloc(
    layout: &WasmLayout<'_>,
    bases: &DebugSectionBases,
    section_name: &[u8],
    function_offsets: &[u32],
    object_index: usize,
    input_base: u32,
    reloc: &object::wasm::Relocation,
    buf: &mut [u8],
) -> Result<()> {
    let mut reloc = *reloc;
    reloc.r_offset = reloc
        .r_offset
        .checked_add(input_base)
        .context("Wasm debug relocation offset overflow")?;

    let index_map = layout
        .object_index_maps
        .get(object_index)
        .with_context(|| format!("missing Wasm index map for object {object_index}"))?;
    let symbols = layout
        .per_object_symbols
        .get(object_index)
        .with_context(|| format!("missing Wasm symbols for object {object_index}"))?;

    // write a tombstone, instead of checking this relocation
    if reloc.r_type != object::wasm::R_WASM_TYPE_INDEX_LEB {
        let sym = symbols
            .get(reloc.r_index as usize)
            .context("Wasm debug relocation symbol index out of range")?;
        if sym.kind != object::wasm::SYM_TYPE_SECTION
            && debug_symbol_was_removed(index_map, reloc.r_index as usize, sym)
        {
            return apply_relocation(buf, &reloc, debug_tombstone(section_name));
        }
    }

    match reloc.r_type {
        object::wasm::R_WASM_SECTION_OFFSET_I32 => {
            let sym = symbols
                .get(reloc.r_index as usize)
                .context("Wasm debug relocation symbol index out of range")?;
            ensure!(
                sym.kind == object::wasm::SYM_TYPE_SECTION,
                "R_WASM_SECTION_OFFSET_I32 references a non-section symbol"
            );
            let target_base = debug_section_base(bases, object_index, sym.index)?;
            let value = reloc_value_with_addend(target_base, reloc.r_addend)?;
            apply_relocation(buf, &reloc, value)
        }
        object::wasm::R_WASM_FUNCTION_OFFSET_I32 => {
            let sym = symbols
                .get(reloc.r_index as usize)
                .context("Wasm debug relocation symbol index out of range")?;
            ensure!(
                sym.kind == object::wasm::SYM_TYPE_FUNCTION,
                "R_WASM_FUNCTION_OFFSET_I32 references a non-function symbol"
            );
            // Imported functions have no body, so there is no output offset to write. Dead
            // functions were already tombstoned above.
            if sym.is_undefined() {
                return Ok(());
            }
            let output_index = index_map.output_function_index(reloc.r_index as usize, sym)?;
            let function_imports = u32::try_from(count_output_imports(layout).0)
                .context("too many Wasm function imports")?;
            let Some(body_index) = output_index.checked_sub(function_imports) else {
                // Imported functions have no body in the output.
                return Ok(());
            };
            let body = layout
                .function_bodies
                .get(body_index as usize)
                .with_context(|| format!("Wasm function body index {body_index} out of range"))?;
            let code_prefix = function_code_prefix_len(&body.bytes)?;
            let body_offset = function_offsets
                .get(body_index as usize)
                .context("missing Wasm output function offset")?;
            let value = i64::from(*body_offset) + i64::from(code_prefix) + reloc.r_addend;
            let value = u32::try_from(value)
                .context("Wasm function offset relocation value out of range")?;
            apply_relocation(buf, &reloc, value)
        }
        // TODO(wasm): Resolve 64-bit function offsets.
        object::wasm::R_WASM_FUNCTION_OFFSET_I64 => Ok(()),
        _ => apply_resolved_reloc(
            index_map,
            &reloc,
            symbols,
            &layout.function_table_slots,
            layout.memory_base,
            layout.table_base,
            layout.tls_base,
            buf,
        ),
    }
}

fn encode_wasm_section(section: &impl wasm_encoder::Section) -> Vec<u8> {
    let mut bytes = Vec::new();
    section.append_to(&mut bytes);
    bytes
}

/// Per-object name entries.
#[derive(Default)]
struct ObjectNameEntries<'a> {
    functions: Vec<(u32, &'a str)>,
    globals: Vec<(u32, &'a str)>,
}

fn build_name_section(layout: &WasmLayout<'_>) -> Option<Vec<u8>> {
    let names = &layout.name_inputs;
    let (n_func_imports, n_global_imports) = count_output_imports(layout);
    let n_funcs = n_func_imports + layout.function_type_indices.len();
    let n_globals = n_global_imports + layout.globals.len();
    let mut function_names: Vec<Option<&str>> = vec![None; n_funcs];
    let mut global_names: Vec<Option<&str>> = vec![None; n_globals];
    let mut got_mem_names: Vec<String> = Vec::new();
    let mut got_func_names: Vec<String> = Vec::new();

    // Host / remaining imports, then linker-synthesised names.
    {
        timing_phase!("Assign Wasm linker names");
        let mut next_func_import = 0u32;
        let mut next_global_import = 0u32;
        for import in &layout.imports {
            match import.entity {
                OutputImportEntity::Function { .. } => {
                    set_name_first_wins(&mut function_names, next_func_import, import.name);
                    next_func_import += 1;
                }
                OutputImportEntity::Global(_) => {
                    set_name_first_wins(&mut global_names, next_global_import, import.name);
                    next_global_import += 1;
                }
                OutputImportEntity::Memory(_) | OutputImportEntity::Table(_) => {}
            }
        }

        // Linker-synthesised functions / globals.
        if let Some(idx) = names.memory_base_global {
            set_name_first_wins(&mut global_names, idx, "__memory_base");
        }
        if let Some(idx) = names.table_base_global {
            set_name_first_wins(&mut global_names, idx, "__table_base");
        }
        if let Some(idx) = names.stack_pointer_global {
            set_name_first_wins(&mut global_names, idx, "__stack_pointer");
        }
        if let Some(idx) = names.tls_base_global {
            set_name_first_wins(&mut global_names, idx, "__tls_base");
        }
        if let Some(idx) = names.tls_size_global {
            set_name_first_wins(&mut global_names, idx, "__tls_size");
        }
        if let Some(idx) = names.tls_align_global {
            set_name_first_wins(&mut global_names, idx, "__tls_align");
        }
        for &(known, idx) in &names.data_address_globals {
            set_name_first_wins(&mut global_names, idx, <&str>::from(known));
        }
        if let Some(got_base) = names.got_mem_global_base {
            got_mem_names.reserve(names.got_mem.len());
            for (i, source) in names.got_mem.iter().enumerate() {
                let name = match *source {
                    WasmGotMemSource::Symbol(Some(sym)) => format!(
                        "GOT.data.internal.{}",
                        demangle_symbol_name(sym, names.demangle)
                    ),
                    WasmGotMemSource::Symbol(None) => format!("GOT.data.internal.{i}"),
                    WasmGotMemSource::LinkerDefined(known) => {
                        let sym = std::str::from_utf8(known.name()).unwrap_or("?");
                        format!("GOT.data.internal.{sym}")
                    }
                };
                got_mem_names.push(name);
            }
            for (i, name) in got_mem_names.iter().enumerate() {
                set_name_first_wins(&mut global_names, got_base + i as u32, name.as_str());
            }
        }
        if let Some(got_base) = names.got_func_global_base {
            got_func_names.reserve(names.got_func_names.len());
            for (i, name) in names.got_func_names.iter().enumerate() {
                got_func_names.push(match name {
                    Some(name) => format!(
                        "GOT.func.internal.{}",
                        demangle_symbol_name(name, names.demangle)
                    ),
                    None => format!("GOT.func.internal.{i}"),
                });
            }
            for (i, name) in got_func_names.iter().enumerate() {
                set_name_first_wins(&mut global_names, got_base + i as u32, name.as_str());
            }
        }
        if let Some(idx) = names.call_ctors_func {
            set_name_first_wins(&mut function_names, idx, "__wasm_call_ctors");
        }
        if let Some(idx) = names.init_tls_func {
            set_name_first_wins(&mut function_names, idx, "__wasm_init_tls");
        }
        if let Some(idx) = names.init_memory_func {
            set_name_first_wins(&mut function_names, idx, "__wasm_init_memory");
        }
        for &idx in &names.undefined_stub_funcs {
            set_name_first_wins(&mut function_names, idx, "undefined_stub");
        }
    }

    let per_object_names: Vec<ObjectNameEntries<'_>> = {
        timing_phase!("Collect Wasm object names");
        layout
            .per_object_data
            .par_iter()
            .zip(layout.per_object_symbols.par_iter())
            .zip(layout.object_index_maps.par_iter())
            .map(|((data, symbols), index_map)| {
                verbose_timing_phase!("Collect Wasm object name entries");
                let mut entries = ObjectNameEntries::default();
                for sym in *symbols {
                    let Some(name) = wasm_symbol_name_str(data, sym) else {
                        continue;
                    };
                    match sym.kind {
                        object::wasm::SYM_TYPE_FUNCTION
                            if let Some(&out_idx) =
                                index_map.function_indices.get(sym.index as usize)
                                && out_idx != WASM_DEAD_INDEX =>
                        {
                            entries.functions.push((out_idx, name));
                        }
                        object::wasm::SYM_TYPE_GLOBAL
                            if let Some(&out_idx) =
                                index_map.global_indices.get(sym.index as usize)
                                && out_idx != WASM_DEAD_INDEX =>
                        {
                            entries.globals.push((out_idx, name));
                        }
                        _ => {}
                    }
                }
                entries
            })
            .collect()
    };
    {
        timing_phase!("Fill Wasm name table");
        for entries in per_object_names {
            for (out_idx, name) in entries.functions {
                set_name_first_wins(&mut function_names, out_idx, name);
            }
            for (out_idx, name) in entries.globals {
                set_name_first_wins(&mut global_names, out_idx, name);
            }
        }

        // Named after object symbols so first-wins keeps `{export}.command_export` rather than the
        // export name that is retargeted onto the wrapper.
        for (idx, name) in &layout.command_export_wrapper_names {
            set_name_first_wins(&mut function_names, *idx, name.as_str());
        }

        for export in &layout.exports {
            match export.kind {
                wasmparser::ExternalKind::Func => {
                    set_name_first_wins(&mut function_names, export.index, export.name);
                }
                wasmparser::ExternalKind::Global => {
                    set_name_first_wins(&mut global_names, export.index, export.name);
                }
                _ => {}
            }
        }
    }

    let data_names: Vec<Option<&str>> = layout
        .output_data_segments
        .iter()
        .map(|segment| segment.name.filter(|name| !name.is_empty()))
        .collect();
    let function_entries = collect_name_entries(&function_names, names.demangle);
    let global_entries = collect_name_entries(&global_names, names.demangle);
    let data_entries = collect_name_entries(&data_names, false);
    encode_name_custom_section(
        &names.module_name,
        function_entries,
        global_entries,
        data_entries,
    )
}

fn set_name_first_wins<'a>(names: &mut Vec<Option<&'a str>>, index: u32, name: &'a str) {
    let i = index as usize;
    if i >= names.len() {
        names.resize(i + 1, None);
    }
    if names[i].is_none() {
        names[i] = Some(name);
    }
}

/// One named index. `encoded_len` is the size of its index LEB, name-length LEB, and bytes.
struct NameEntry<'a> {
    index: u32,
    name: Cow<'a, str>,
    encoded_len: u32,
}

struct NameEntries<'a> {
    entries: Vec<NameEntry<'a>>,
    count: u32,
    entries_len: usize,
}

fn name_entry_len(index: u32, name_len: usize) -> u32 {
    (uleb128_size(u64::from(index)) + uleb128_size(name_len as u64) + name_len) as u32
}

fn collect_name_entries<'a>(
    names: &'a [Option<&'a str>],
    demangle: bool,
) -> Option<NameEntries<'a>> {
    if names.iter().all(Option::is_none) {
        return None;
    }
    let entries: Vec<NameEntry<'a>> = if demangle {
        timing_phase!("Demangle Wasm names");
        names
            .par_iter()
            .enumerate()
            .filter_map(|(idx, name)| {
                let name = (*name)?;
                verbose_timing_phase!("Demangle Wasm symbol name");
                let demangled = demangle_symbol_name(name, true);
                let encoded_len = name_entry_len(idx as u32, demangled.len());
                Some(NameEntry {
                    index: idx as u32,
                    name: demangled,
                    encoded_len,
                })
            })
            .collect()
    } else {
        names
            .iter()
            .enumerate()
            .filter_map(|(idx, name)| {
                let name = (*name)?;
                let encoded_len = name_entry_len(idx as u32, name.len());
                Some(NameEntry {
                    index: idx as u32,
                    name: Cow::Borrowed(name),
                    encoded_len,
                })
            })
            .collect()
    };
    let entries_len = entries.iter().map(|entry| entry.encoded_len as usize).sum();
    let count = entries.len() as u32;
    Some(NameEntries {
        entries,
        count,
        entries_len,
    })
}

fn name_subsection_len(count: u32, entries_len: usize) -> usize {
    let payload = uleb128_size(u64::from(count)) + entries_len;
    1 + uleb128_size(payload as u64) + payload
}

fn module_name_subsection_len(name_len: usize) -> usize {
    let payload = uleb128_size(name_len as u64) + name_len;
    1 + uleb128_size(payload as u64) + payload
}

fn encode_name_custom_section(
    module_name: &str,
    function_entries: Option<NameEntries<'_>>,
    global_entries: Option<NameEntries<'_>>,
    data_entries: Option<NameEntries<'_>>,
) -> Option<Vec<u8>> {
    if function_entries.is_none() && global_entries.is_none() && data_entries.is_none() {
        return None;
    }
    timing_phase!("Encode Wasm name custom section");

    let mut content_len = uleb128_size(4) + 4 + module_name_subsection_len(module_name.len());
    if let Some(entries) = &function_entries {
        content_len += name_subsection_len(entries.count, entries.entries_len);
    }
    if let Some(entries) = &global_entries {
        content_len += name_subsection_len(entries.count, entries.entries_len);
    }
    if let Some(entries) = &data_entries {
        content_len += name_subsection_len(entries.count, entries.entries_len);
    }
    let total = 1 + uleb128_size(content_len as u64) + content_len;
    let mut out = vec![0u8; total];
    let mut pos = 0;
    out[pos] = 0;
    pos += 1;
    pos += write_uleb128(&mut out[pos..], content_len as u64);
    pos += write_uleb128(&mut out[pos..], 4);
    out[pos..pos + 4].copy_from_slice(b"name");
    pos += 4;
    pos = write_module_name_subsection(&mut out, pos, module_name);
    if let Some(entries) = function_entries {
        pos = write_name_subsection(&mut out, pos, 1, entries);
    }
    if let Some(entries) = global_entries {
        pos = write_name_subsection(&mut out, pos, 7, entries);
    }
    if let Some(entries) = data_entries {
        pos = write_name_subsection(&mut out, pos, 9, entries);
    }
    debug_assert_eq!(pos, out.len());
    Some(out)
}

fn write_module_name_subsection(out: &mut [u8], mut pos: usize, name: &str) -> usize {
    let payload = uleb128_size(name.len() as u64) + name.len();
    out[pos] = 0;
    pos += 1;
    pos += write_uleb128(&mut out[pos..], payload as u64);
    pos += write_uleb128(&mut out[pos..], name.len() as u64);
    let name_len = name.len();
    out[pos..pos + name_len].copy_from_slice(name.as_bytes());
    pos + name_len
}

fn write_name_subsection(
    out: &mut [u8],
    mut pos: usize,
    id: u8,
    entries: NameEntries<'_>,
) -> usize {
    let payload = uleb128_size(u64::from(entries.count)) + entries.entries_len;
    out[pos] = id;
    pos += 1;
    pos += write_uleb128(&mut out[pos..], payload as u64);
    pos += write_uleb128(&mut out[pos..], u64::from(entries.count));
    let end = pos + entries.entries_len;
    fill_name_entries(&mut out[pos..end], entries);
    end
}

fn fill_name_entries(dest: &mut [u8], entries: NameEntries<'_>) {
    let mut slots = Vec::with_capacity(entries.entries.len());
    {
        timing_phase!("Split Wasm name map slots");
        let mut rest = dest;
        for entry in entries.entries {
            let len = entry.encoded_len as usize;
            let (slot, next) = rest.split_at_mut(len);
            slots.push((slot, entry.index, entry.name));
            rest = next;
        }
        debug_assert!(rest.is_empty());
    }
    {
        timing_phase!("Emit Wasm name entries");
        let emit_entry = |(slot, index, name): (&mut [u8], u32, Cow<'_, str>)| {
            verbose_timing_phase!("Emit Wasm name entry");
            let mut at = write_uleb128(slot, u64::from(index));
            at += write_uleb128(&mut slot[at..], name.len() as u64);
            let name_len = name.len();
            slot[at..at + name_len].copy_from_slice(name.as_bytes());
            debug_assert_eq!(at + name_len, slot.len());
        };
        if slots.len() <= 64 {
            for entry in slots {
                emit_entry(entry);
            }
        } else {
            slots.into_par_iter().for_each(emit_entry);
        }
    }
}

/// Merge `target_features` from linked objects and encode the output custom section.
pub(crate) fn build_target_features_section<'a>(
    features: &[WasmInputTargetFeature<'a>],
    extra_features: &'a [String],
    explicit_features: Option<&'a [String]>,
    check_features: bool,
) -> Result<Option<wasm_encoder::CustomSection<'static>>> {
    // `--no-check-features` with `--features` keeps only the explicit names.
    let (mut used, disallowed) = if explicit_features.is_none() || check_features {
        crate::wasm::collect_target_feature_sets(
            features.iter().map(|entry| (entry.file_id, entry.feature)),
        )?
    } else {
        (HashSet::new(), Default::default())
    };

    if check_features {
        let mut object_used: Vec<&str> = used.iter().copied().collect();
        object_used.sort_unstable();
        for name in object_used {
            if let Some(&file_id) = disallowed.get(name) {
                bail!(
                    "target feature `{name}` is used by linked objects but disallowed by input file \
                     {file_id}"
                );
            }
            if let Some(explicit) = explicit_features
                && !explicit.iter().any(|feature| feature == name)
                && !extra_features.iter().any(|feature| feature == name)
            {
                bail!("Target feature '{name}' used by linked objects is not allowed.");
            }
        }
    }

    crate::wasm::apply_explicit_features(&mut used, extra_features, explicit_features);
    if used.is_empty() {
        return Ok(None);
    }

    let mut feature_names: Vec<&str> = used.into_iter().collect();
    feature_names.sort_unstable();
    let mut payload = Vec::new();
    leb128::write::unsigned(&mut payload, feature_names.len() as u64).unwrap();
    for name in feature_names {
        payload.push(object::wasm::FEATURE_PREFIX_USED);
        let name_bytes = name.as_bytes();
        leb128::write::unsigned(&mut payload, name_bytes.len() as u64).unwrap();
        payload.extend_from_slice(name_bytes);
    }

    Ok(Some(wasm_encoder::CustomSection {
        name: Cow::Borrowed(object::wasm::TARGET_FEATURES_SECTION_NAME),
        data: Cow::Owned(payload),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wasm::WasmSymbol;
    use std::collections::HashMap;

    fn parse_custom_sections(encoded: &[u8]) -> HashMap<String, Vec<u8>> {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        module.extend_from_slice(encoded);
        let mut sections = HashMap::new();
        for payload in wasmparser::Parser::new(0).parse_all(&module) {
            if let wasmparser::Payload::CustomSection(section) = payload.unwrap() {
                sections.insert(section.name().to_owned(), section.data().to_vec());
            }
        }
        sections
    }

    #[test]
    fn debug_sections_are_concatenated_and_section_offsets_applied() {
        let relocs_b = [object::wasm::Relocation {
            r_type: object::wasm::R_WASM_SECTION_OFFSET_I32,
            r_offset: 0,
            r_index: 0,
            r_addend: 3,
        }];

        let symbols_a: [WasmSymbol; 0] = [];
        let symbols_b = [WasmSymbol {
            kind: object::wasm::SYM_TYPE_SECTION,
            index: 7,
            ..Default::default()
        }];

        let sections = [
            DebugSectionInput {
                name: b".debug_str",
                section_index: 6,
                object_index: 0,
                data: b"AAAA\0",
                relocations: &[],
            },
            DebugSectionInput {
                name: b".debug_str",
                section_index: 7,
                object_index: 1,
                data: b"BBBBBBBB\0",
                relocations: &[],
            },
            DebugSectionInput {
                name: b".debug_info",
                section_index: 8,
                object_index: 0,
                data: &[0u8; 4],
                relocations: &[],
            },
            DebugSectionInput {
                name: b".debug_info",
                section_index: 9,
                object_index: 1,
                data: &[0u8; 4],
                relocations: &relocs_b,
            },
        ];

        let layout = WasmLayout {
            debug_sections: sections.to_vec(),
            per_object_symbols: vec![&symbols_a, &symbols_b],
            object_index_maps: vec![WasmObjectIndexMap::default(), WasmObjectIndexMap::default()],
            ..Default::default()
        };

        let encoded = build_debug_sections(&layout).unwrap().unwrap();
        let debug_sections = parse_custom_sections(&encoded);

        assert_eq!(debug_sections[".debug_str"], b"AAAA\0BBBBBBBB\0".as_slice());
        // A's .debug_info stays zero; B's reference is rebased to A's .debug_str length (5)
        // plus its addend (3).
        assert_eq!(debug_sections[".debug_info"], [0, 0, 0, 0, 8, 0, 0, 0]);
    }

    #[test]
    fn debug_function_offsets_are_resolved() {
        let body = [0x00, 0x0b]; // zero locals, end
        let bodies = vec![
            WasmFunctionBody {
                bytes: Cow::Borrowed(body.as_slice()),
                code_offset: 0,
                reloc_range: 0..0,
                object_index: 0,
            },
            WasmFunctionBody {
                bytes: Cow::Borrowed(body.as_slice()),
                code_offset: 0,
                reloc_range: 0..0,
                object_index: 0,
            },
        ];
        let symbols = [
            WasmSymbol {
                kind: object::wasm::SYM_TYPE_FUNCTION,
                index: 0,
                ..Default::default()
            },
            WasmSymbol {
                kind: object::wasm::SYM_TYPE_FUNCTION,
                index: 1,
                ..Default::default()
            },
        ];
        let relocs = [
            object::wasm::Relocation {
                r_type: object::wasm::R_WASM_FUNCTION_OFFSET_I32,
                r_offset: 0,
                r_index: 0,
                r_addend: 0,
            },
            object::wasm::Relocation {
                r_type: object::wasm::R_WASM_FUNCTION_OFFSET_I32,
                r_offset: 4,
                r_index: 1,
                r_addend: 3,
            },
        ];
        let sections = [DebugSectionInput {
            name: b".debug_line",
            section_index: 4,
            object_index: 0,
            data: &[0u8; 8],
            relocations: &relocs,
        }];

        let layout = WasmLayout {
            debug_sections: sections.to_vec(),
            function_bodies: bodies,
            per_object_symbols: vec![&symbols],
            object_index_maps: vec![WasmObjectIndexMap {
                function_indices: vec![0, 1],
                ..Default::default()
            }],
            ..Default::default()
        };

        let encoded = build_debug_sections(&layout).unwrap().unwrap();
        let debug_sections = parse_custom_sections(&encoded);

        // The CODE payload starts with the function-count LEB (1). The first body therefore
        // starts at 1, and its instructions start after the locals count (another 1). The second
        // body starts after the first body's size LEB and body bytes: 1 + 1 + 2 = 4, and its
        // instructions start at 5.
        assert_eq!(
            debug_sections[".debug_line"],
            [2, 0, 0, 0, 8, 0, 0, 0],
            "second value is 5 + addend 3"
        );
    }

    #[test]
    fn function_code_prefix_includes_locals() {
        assert_eq!(function_code_prefix_len(&[0x00, 0x0b]).unwrap(), 1);
        assert_eq!(
            function_code_prefix_len(&[0x01, 0x01, 0x7f, 0x0b]).unwrap(),
            3
        );
    }

    #[test]
    fn debug_relocations_use_tombstones_for_removed_symbols() {
        let symbols = [
            WasmSymbol {
                kind: object::wasm::SYM_TYPE_GLOBAL,
                index: 0,
                ..Default::default()
            },
            WasmSymbol {
                kind: object::wasm::SYM_TYPE_DATA,
                index: 0,
                ..Default::default()
            },
        ];
        let info_relocs = [
            object::wasm::Relocation {
                r_type: object::wasm::R_WASM_GLOBAL_INDEX_I32,
                r_offset: 0,
                r_index: 0,
                r_addend: 0,
            },
            object::wasm::Relocation {
                r_type: object::wasm::R_WASM_MEMORY_ADDR_I32,
                r_offset: 4,
                r_index: 1,
                r_addend: 0,
            },
        ];
        let ranges_relocs = [object::wasm::Relocation {
            r_type: object::wasm::R_WASM_GLOBAL_INDEX_I32,
            r_offset: 0,
            r_index: 0,
            r_addend: 0,
        }];
        let sections = [
            DebugSectionInput {
                name: b".debug_info",
                section_index: 4,
                object_index: 0,
                data: &[0u8; 8],
                relocations: &info_relocs,
            },
            DebugSectionInput {
                name: b".debug_ranges",
                section_index: 5,
                object_index: 0,
                data: &[0u8; 4],
                relocations: &ranges_relocs,
            },
        ];
        let layout = WasmLayout {
            debug_sections: sections.to_vec(),
            per_object_symbols: vec![&symbols],
            object_index_maps: vec![WasmObjectIndexMap {
                global_indices: vec![WASM_DEAD_INDEX],
                data_addresses: vec![WasmDataAddress::Missing; 2],
                ..Default::default()
            }],
            ..Default::default()
        };

        let encoded = build_debug_sections(&layout).unwrap().unwrap();
        let debug_sections = parse_custom_sections(&encoded);

        assert_eq!(debug_sections[".debug_info"], [0xFF; 8]);
        assert_eq!(debug_sections[".debug_ranges"], [0xFE, 0xFF, 0xFF, 0xFF]);
    }
}
