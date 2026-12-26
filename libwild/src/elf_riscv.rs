use crate::elf::Class32;
use crate::elf::Class64;
use crate::elf::Elf;
use crate::elf::ElfClass;
use crate::elf::ElfCrel;
use crate::elf::ElfRela;
use crate::elf::PLT_ENTRY_SIZE;
use crate::elf::RISCV_GLOBAL_POINTER_SYMBOL_NAME;
use crate::elf::RelocationList;
use crate::elf::ordered_relocations;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Result;
use crate::platform::ObjectFile as _;
use crate::platform::Platform;
use crate::platform::PreviousRelocationInfo;
use crate::platform::RelaxSymbolInfo;
use crate::platform::Relocation;
use itertools::Itertools;
use linker_utils::elf::DynamicRelocationKind;
use linker_utils::elf::RISCV_TLS_DTV_OFFSET;
use linker_utils::elf::RelocationKind;
use linker_utils::elf::RelocationKindInfo;
use linker_utils::elf::RiscVInstruction;
use linker_utils::elf::riscv_rel_type_to_string;
use linker_utils::elf::shf;
use linker_utils::relaxation::RelaxedRelocation;
use linker_utils::relaxation::RelocationModifier;
use linker_utils::relaxation::SectionRelaxDeltas;
use linker_utils::riscv::JAL_RANGE;
use linker_utils::riscv::RelaxationKind;
use linker_utils::riscv::distance_fits_cjal;
use linker_utils::riscv::distance_fits_gp;
use linker_utils::riscv::distance_fits_jal;
use linker_utils::riscv::relocation_type_from_raw;
use object::elf::EF_RISCV_RV64ILP32;
use object::elf::EF_RISCV_RVC;
use object::elf::EF_RISCV_RVE;
use object::read::elf::Sym as _;
use std::marker::PhantomData;

pub(crate) struct ElfRiscV<C: ElfClass>(PhantomData<C>);

pub(crate) type ElfRiscV64 = ElfRiscV<Class64>;
pub(crate) type ElfRiscV32 = ElfRiscV<Class32>;

const PLT_ENTRY_TEMPLATE_64: &[u8] = &[
    0x17, 0x0e, 0x0, 0x0, // auipc t3,offset_high(&(.got.plt[n])
    0x03, 0x3e, 0x0e, 0x0, // ld t3,offset_low(&(.got.plt[n])(t3)
    0x67, 0x03, 0x0e, 0x0, // jalr t1,t3
    0x73, 0x0, 0x10, 0x0, // ebreak
];

const PLT_ENTRY_TEMPLATE_32: &[u8] = &[
    0x17, 0x0e, 0x0, 0x0, // auipc t3,offset_high(&(.got.plt[n])
    0x03, 0x2e, 0x0e, 0x0, // lw t3,offset_low(&(.got.plt[n])(t3)
    0x67, 0x03, 0x0e, 0x0, // jalr t1,t3
    0x73, 0x0, 0x10, 0x0, // ebreak
];

const _ASSERTS: () = {
    assert!(PLT_ENTRY_TEMPLATE_64.len() as u64 == PLT_ENTRY_SIZE);
    assert!(PLT_ENTRY_TEMPLATE_32.len() as u64 == PLT_ENTRY_SIZE);
};

macro_rules! rel_info_from_type {
    ($r_type:expr) => {
        const { relocation_type_from_raw($r_type).unwrap() }
    };
}

impl<C: ElfClass> crate::platform::Arch for ElfRiscV<C> {
    type Relaxation = Relaxation;
    type Platform = Elf<C>;
    const DEFAULT_LOAD_ADDRESS: u64 = 0x10000;

    const NUM_GOT_PLT_HEADER_ENTRIES: u64 = 3;
    const GOT_PLT_HEADER_ENTRY_0_IS_DYNAMIC: bool = true;

    fn arch_identifier() -> <Self::Platform as Platform>::ArchIdentifier {
        object::elf::EM_RISCV
    }

    #[inline(always)]
    fn relocation_from_raw(r_type: object::elf::RelocationType) -> Result<RelocationKindInfo> {
        linker_utils::riscv::relocation_type_from_raw(r_type).with_context(|| {
            format!(
                "Unsupported relocation type {}",
                Self::rel_type_to_string(r_type)
            )
        })
    }

    fn is_disallowed_for_interposable_symbols(r_type: object::elf::RelocationType) -> bool {
        C::ADDRESS_SIZE == 8 && matches!(r_type, object::elf::R_RISCV_32)
    }

    fn get_dynamic_relocation_type(
        relocation: DynamicRelocationKind,
    ) -> object::elf::RelocationType {
        if C::ADDRESS_SIZE == 8 {
            relocation.riscv64_r_type()
        } else {
            relocation.riscv32_r_type()
        }
    }

    fn rel_type_to_string(r_type: object::elf::RelocationType) -> std::borrow::Cow<'static, str> {
        riscv_rel_type_to_string(r_type)
    }

    fn write_plt_entry(
        plt_entry: &mut [u8],
        got_address: u64,
        plt_address: u64,
    ) -> crate::error::Result {
        // TODO: For simplicity, we assume now the PLT entry precedes the GOT entry, so we can
        // make the offset calculation in the unsigned type.
        debug_assert!(plt_address < got_address);

        if C::ADDRESS_SIZE == 8 {
            plt_entry.copy_from_slice(PLT_ENTRY_TEMPLATE_64);
        } else {
            plt_entry.copy_from_slice(PLT_ENTRY_TEMPLATE_32);
        }
        RiscVInstruction::UiType.write_to_value(
            got_address.wrapping_sub(plt_address),
            false,
            &mut plt_entry[0..8],
        );
        Ok(())
    }

    fn get_dtv_offset() -> u64 {
        RISCV_TLS_DTV_OFFSET
    }

    fn tp_offset_start(layout: &crate::layout::Layout<Elf<C>>) -> u64 {
        layout.tls_start_address_aligned()
    }

    fn get_property_class(_property_type: u32) -> Option<crate::elf::PropertyClass> {
        None
    }

    fn merge_eflags(
        eflags: impl Iterator<Item = object::elf::FileFlags>,
    ) -> Result<object::elf::FileFlags> {
        let eflags = eflags.collect_vec();
        if eflags.is_empty() {
            return Ok(object::elf::FileFlags(0));
        }

        let or_eflags = eflags
            .iter()
            .fold(object::elf::FileFlags(0), |acc, x| acc | *x);
        ensure!(
            eflags
                .iter()
                .map(|flag| flag.riscv_float_abi())
                .all_equal_value()
                .is_ok(),
            "Float ABI flag mismatch"
        );
        ensure!(
            eflags
                .iter()
                .map(|flag| flag.contains(EF_RISCV_RVE))
                .all_equal_value()
                .is_ok(),
            "RVE flag mismatch"
        );
        ensure!(
            eflags
                .iter()
                .map(|flag| flag.contains(EF_RISCV_RV64ILP32))
                .all_equal_value()
                .is_ok(),
            "RV64ILP32 flag mismatch"
        );

        Ok(or_eflags)
    }

    fn high_part_relocations() -> &'static [object::elf::RelocationType] {
        &[
            object::elf::R_RISCV_HI20,
            object::elf::R_RISCV_PCREL_HI20,
            object::elf::R_RISCV_GOT_HI20,
            object::elf::R_RISCV_TLS_GOT_HI20,
            object::elf::R_RISCV_TLS_GD_HI20,
            object::elf::R_RISCV_TPREL_HI20,
        ]
    }

    fn fill_nop_padding(buf: &mut [u8]) {
        // Fill with 4-byte NOP.
        let mut i = 0;
        while i + 4 <= buf.len() {
            buf[i..i + 4].copy_from_slice(&0x0000_0013u32.to_le_bytes());
            i += 4;
        }
        // Fill a remaining 2-byte slot with c.nop. This is safe because a 2-byte
        // remainder only arises when the assembler used c.nop in the original sled,
        // which implies the C extension is enabled.
        if i + 2 <= buf.len() {
            buf[i..i + 2].copy_from_slice(&0x0001u16.to_le_bytes());
        }
    }

    fn is_symbol_variant_pcs(
        object: &<Self::Platform as Platform>::File<'_>,
        symbol_index: object::SymbolIndex,
    ) -> bool {
        object
            .symbol(symbol_index)
            .is_ok_and(|sym| sym.st_other().contains(object::elf::STO_RISCV_VARIANT_CC))
    }

    fn relaxed_relocation(
        raw_type: object::elf::RelocationType,
        input_offset: u64,
        _section_bytes: &[u8],
        relax_deltas: Option<&SectionRelaxDeltas>,
        _can_relax: bool,
        _addend: i64,
    ) -> RelaxedRelocation<object::elf::RelocationType> {
        if let Some(deltas) = relax_deltas
            && matches!(
                raw_type,
                object::elf::R_RISCV_CALL | object::elf::R_RISCV_CALL_PLT
            )
        {
            let new_type = if C::ADDRESS_SIZE == 4 && deltas.delta_bytes_at(input_offset + 2) == 6 {
                object::elf::R_RISCV_RVC_JUMP
            } else if deltas.delta_bytes_at(input_offset + 4) == 4 {
                object::elf::R_RISCV_JAL
            } else {
                raw_type
            };
            return RelaxedRelocation::unchanged(new_type);
        }
        RelaxedRelocation::unchanged(raw_type)
    }

    #[inline(always)]
    fn new_relaxation(
        relocation_kind: object::elf::RelocationType,
        _section_bytes: &[u8],
        offset_in_section: u64,
        flags: crate::value_flags::ValueFlags,
        output_kind: crate::output_kind::OutputKind,
        section_flags: linker_utils::elf::SectionFlags,
        relax_deltas: Option<&SectionRelaxDeltas>,
        sym_addr: u64,
        _section_address: u64,
        rel_addend: i64,
        _previous_relocation: Option<PreviousRelocationInfo<object::elf::RelocationType>>,
    ) -> Option<Self::Relaxation>
    where
        Self: std::marker::Sized,
    {
        let mut relocation = Self::relocation_from_raw(relocation_kind).unwrap();
        let interposable = flags.is_interposable();

        // IFuncs cannot be referenced directly, they always need to go via the PLT.
        if flags.is_ifunc() {
            return None;
        }

        // All relaxations below only apply to executable code, so we shouldn't attempt them if a
        // relocation is in a non-executable section.
        if !section_flags.contains(shf::EXECINSTR) {
            return None;
        }

        match relocation_kind {
            object::elf::R_RISCV_CALL | object::elf::R_RISCV_CALL_PLT if !interposable => {
                return if sym_addr != 0 {
                    if let Some(deltas) = relax_deltas {
                        let input_offset = deltas.output_to_input_offset(offset_in_section);
                        if C::ADDRESS_SIZE == 4 && deltas.delta_bytes_at(input_offset + 2) == 6 {
                            // Rewrite auipc into c.jal.
                            return Some(Relaxation {
                                kind: RelaxationKind::CallToCJal,
                                rel_info: rel_info_from_type!(object::elf::R_RISCV_RVC_JUMP),
                                mandatory: output_kind.is_static_executable(),
                            });
                        } else if deltas.delta_bytes_at(input_offset + 4) == 4 {
                            // Rewrite auipc into jal.
                            return Some(Relaxation {
                                kind: RelaxationKind::CallToJal,
                                rel_info: rel_info_from_type!(object::elf::R_RISCV_JAL),
                                mandatory: output_kind.is_static_executable(),
                            });
                        }
                    }
                    relocation.kind = RelocationKind::Relative;
                    Some(Relaxation {
                        kind: RelaxationKind::NoOp,
                        rel_info: relocation,
                        mandatory: output_kind.is_static_executable(),
                    })
                } else {
                    // Target resolved to zero (e.g. weak undef) — replace with nop.
                    Some(Relaxation {
                        kind: RelaxationKind::ReplaceWithNop,
                        rel_info: rel_info_from_type!(object::elf::R_RISCV_NONE),
                        mandatory: output_kind.is_static_executable(),
                    })
                };
            }
            object::elf::R_RISCV_HI20 => {
                if let Some(deltas) = relax_deltas {
                    let input_offset = deltas.output_to_input_offset(offset_in_section);
                    if deltas.has_delta_at(input_offset + 2) {
                        return Some(Relaxation {
                            kind: RelaxationKind::Hi20ToCLui,
                            rel_info: RelaxationKind::clui_rel_info(),
                            mandatory: false,
                        });
                    }
                }
            }
            object::elf::R_RISCV_LO12_I | object::elf::R_RISCV_LO12_S => {
                if let Some(deltas) = relax_deltas {
                    let input_offset = deltas.output_to_input_offset(offset_in_section);
                    if deltas.has_delta_at(input_offset) {
                        let value = sym_addr.wrapping_add(rel_addend as u64);

                        if RelaxationKind::hi20_is_zero(value, C::ADDRESS_SIZE) {
                            return Some(Relaxation {
                                kind: RelaxationKind::Lo12Rs1ToZero,
                                rel_info: relocation,
                                mandatory: false,
                            });
                        }

                        let instruction = if relocation_kind == object::elf::R_RISCV_LO12_I {
                            RiscVInstruction::IType
                        } else {
                            RiscVInstruction::SType
                        };

                        return Some(Relaxation {
                            kind: RelaxationKind::Lo12Rs1ToGp,
                            rel_info: RelaxationKind::gp_rel_info(instruction),
                            mandatory: false,
                        });
                    }
                }
            }

            _ => (),
        }

        None
    }

    fn supports_size_reduction_relaxations() -> bool {
        true
    }

    fn global_pointer_symbol_name() -> Option<&'static str> {
        Some(RISCV_GLOBAL_POINTER_SYMBOL_NAME)
    }

    fn collect_relaxation_deltas(
        object: &<Self::Platform as Platform>::File<'_>,
        section_output_address: u64,
        section_bytes: &[u8],
        relocations: RelocationList<C>,
        existing_deltas: Option<&SectionRelaxDeltas>,
        mut resolve_symbol: impl FnMut(object::SymbolIndex) -> Option<RelaxSymbolInfo>,
        emit_relocs: bool,
        gp_address: Option<u64>,
    ) -> (Vec<(u64, u32)>, Option<u64>) {
        let rvc = object.eflags.contains(EF_RISCV_RVC);
        match relocations {
            RelocationList::Rela(rela_list) => collect_relaxation_deltas::<C, Self, _>(
                section_output_address,
                section_bytes,
                rela_list.iter().copied().map(ElfRela::new),
                existing_deltas,
                &mut resolve_symbol,
                emit_relocs,
                rvc,
                gp_address,
            ),
            RelocationList::Crel(crel_iter) => collect_relaxation_deltas::<C, Self, _>(
                section_output_address,
                section_bytes,
                crel_iter.flatten().map(ElfCrel::new),
                existing_deltas,
                &mut resolve_symbol,
                emit_relocs,
                rvc,
                gp_address,
            ),
            RelocationList::Rel(_) => unreachable!(),
        }
    }

    fn collect_relaxation_referenced_symbols(
        relocations: RelocationList<C>,
        existing_deltas: Option<&SectionRelaxDeltas>,
    ) -> Vec<object::SymbolIndex> {
        match relocations {
            RelocationList::Rela(rela_list) => collect_relaxation_referenced_symbols::<C, _>(
                rela_list.iter().copied().map(ElfRela::new),
                existing_deltas,
            ),
            RelocationList::Crel(crel_iter) => collect_relaxation_referenced_symbols::<C, _>(
                crel_iter.flatten().map(ElfCrel::new),
                existing_deltas,
            ),
            RelocationList::Rel(_) => unreachable!(),
        }
    }

    fn get_source_info<'data>(
        object: &<Self::Platform as Platform>::File<'data>,
        relocations: &<Self::Platform as Platform>::RelocationSections,
        section: &<Self::Platform as Platform>::SectionHeader,
        offset_in_section: u64,
    ) -> Result<crate::platform::SourceInfo> {
        crate::dwarf_address_info::get_source_info::<C, Self>(
            object,
            relocations,
            section,
            offset_in_section,
        )
    }

    fn process_riscv_attributes<'data>(
        object: &<Self::Platform as Platform>::File<'data>,
        format_specific: &mut <Self::Platform as Platform>::ObjectLayoutStateExt<'data>,
        riscv_attributes_section_index: object::SectionIndex,
    ) -> Result {
        format_specific.riscv_attributes =
            crate::elf::process_riscv_attributes(object, riscv_attributes_section_index)
                .context("Cannot parse .riscv.attributes section")?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Relaxation {
    kind: RelaxationKind,
    rel_info: RelocationKindInfo,
    mandatory: bool,
}

impl crate::platform::Relaxation for Relaxation {
    type RelocationKindInfo = RelocationKindInfo;

    fn apply(&self, section_bytes: &mut [u8], offset_in_section: &mut u64, addend: &mut i64) {
        self.kind.apply(section_bytes, offset_in_section, addend);
    }

    fn rel_info(&self) -> RelocationKindInfo {
        self.rel_info
    }

    fn debug_kind(&self) -> impl std::fmt::Debug {
        &self.kind
    }

    fn next_modifier(&self) -> RelocationModifier {
        self.kind.next_modifier()
    }

    fn is_mandatory(&self) -> bool {
        self.mandatory
    }
}

/// Scan relocations for call relaxation candidates.
///
/// `section_output_address` is the output address of the section being scanned. `existing_deltas`,
/// if present, is used to skip calls that were already relaxed in a previous pass. `resolve_symbol`
/// returns the output address and interposability of a symbol. `rvc` is whether the input object
/// permits compressed instructions.
fn collect_relaxation_deltas<
    C: ElfClass,
    A: crate::platform::Arch<Platform = Elf<C>>,
    R: Relocation<Platform = Elf<C>>,
>(
    section_output_address: u64,
    section_bytes: &[u8],
    relocations: impl Iterator<Item = R> + Clone,
    existing_deltas: Option<&SectionRelaxDeltas>,
    mut resolve_symbol: impl FnMut(object::SymbolIndex) -> Option<RelaxSymbolInfo>,
    emit_relocs: bool,
    rvc: bool,
    gp_address: Option<u64>,
) -> (Vec<(u64, u32)>, Option<u64>) {
    let mut raw_deltas = Vec::new();
    let mut min_unrelaxed_margin: Option<u64> = None;
    let mut prev_call: Option<(u64, object::SymbolIndex)> = None;
    let mut prev_hi20: Option<(u64, object::SymbolIndex, i64)> = None;
    let mut prev_lo12: Option<(u64, object::SymbolIndex, i64)> = None;
    let mut new_cumulative_delta: u64 = 0;

    // We need to find deletions in offset order. Each R_RISCV_RELAX stays after the relocation that
    // it modifies, since they share an offset.
    for rel in ordered_relocations(relocations) {
        match rel.raw_type() {
            object::elf::R_RISCV_ALIGN => {
                prev_call = None;
                prev_hi20 = None;
                prev_lo12 = None;

                let addend = rel.addend::<A>(section_bytes).unwrap_or(0) as u64;
                let input_offset = rel.offset();
                if addend == 0 || existing_deltas.is_some_and(|d| d.has_delta_at(input_offset)) {
                    continue;
                }

                // A malformed object could claim arbitrary amount. Don't try to delete
                // any of it. Applying the relocation will then report an error.
                if input_offset
                    .checked_add(addend)
                    .is_none_or(|end| end > section_bytes.len() as u64)
                {
                    continue;
                }

                let existing_cum = existing_deltas.map_or(0, |d| {
                    // Cumulative bytes deleted strictly before this input offset.
                    let idx = d
                        .deltas()
                        .partition_point(|e| e.input_offset < input_offset);
                    if idx == 0 {
                        0
                    } else {
                        d.deltas()[idx - 1].cumulative_deleted
                    }
                });
                // Saturate, since overlapping deletions are only rejected later.
                let output_offset =
                    (input_offset - existing_cum).saturating_sub(new_cumulative_delta);
                let p = section_output_address + output_offset;

                // The addend is the number of padding bytes, which is the requested alignment less
                // the size of the smallest instruction. The alignment is therefore the smallest
                // power of two greater than the addend.
                let alignment = (addend + 1).next_power_of_two();
                let desired = p.next_multiple_of(alignment);
                let actual = p + addend; // address if we kept all NOPs

                if actual > desired {
                    let bytes_to_remove = (actual - desired) as u32;
                    raw_deltas.push((input_offset, bytes_to_remove));
                    new_cumulative_delta += u64::from(bytes_to_remove);
                }
            }
            object::elf::R_RISCV_CALL | object::elf::R_RISCV_CALL_PLT => {
                prev_call = rel.symbol().map(|sym_idx| (rel.offset(), sym_idx));
                prev_hi20 = None;
                prev_lo12 = None;
            }
            object::elf::R_RISCV_HI20 => {
                prev_hi20 = rel.symbol().map(|sym_idx| {
                    (
                        rel.offset(),
                        sym_idx,
                        rel.addend::<A>(section_bytes).unwrap_or(0),
                    )
                });
                prev_call = None;
                prev_lo12 = None;
            }
            object::elf::R_RISCV_LO12_I | object::elf::R_RISCV_LO12_S => {
                prev_lo12 = rel.symbol().map(|sym_idx| {
                    (
                        rel.offset(),
                        sym_idx,
                        rel.addend::<A>(section_bytes).unwrap_or(0),
                    )
                });
                prev_call = None;
                prev_hi20 = None;
            }
            object::elf::R_RISCV_RELAX => {
                if let Some((call_offset, sym_idx)) = prev_call
                    && rel.offset() == call_offset
                    && !existing_deltas.is_some_and(|d| {
                        d.has_delta_at(call_offset + 2) || d.has_delta_at(call_offset + 4)
                    })
                {
                    if let Some(info) = resolve_symbol(sym_idx)
                        && !info.is_interposable
                        && !info.is_ifunc
                    {
                        let call_output_offset = existing_deltas.map_or(call_offset, |deltas| {
                            deltas.input_to_output_offset(call_offset)
                        });
                        let distance = info.output_address as i64
                            - (section_output_address + call_output_offset) as i64;
                        let off = call_offset as usize;
                        let rd = if off + 8 <= section_bytes.len() {
                            let jalr_word = u32::from_le_bytes(
                                section_bytes[off + 4..off + 8].try_into().unwrap(),
                            );
                            Some((jalr_word >> 7) & 0x1f)
                        } else {
                            None
                        };
                        if rvc
                            && C::ADDRESS_SIZE == 4
                            && let Some(rd) = rd
                            && rd == 1
                            && distance_fits_cjal(distance)
                        {
                            // Delete 6 bytes starting at call_offset + 2 (keeps 2 bytes for c.jal).
                            raw_deltas.push((call_offset + 2, 6));
                            new_cumulative_delta += 6;
                        } else if distance_fits_jal(distance) {
                            // Delete the jalr instruction (4 bytes at call_offset + 4).
                            raw_deltas.push((call_offset + 4, 4));
                            new_cumulative_delta += 4;
                        } else {
                            // Record how far this candidate is from the JAL range boundary so the
                            // caller can decide whether a rescan is worthwhile given the total
                            // bytes deleted so far.
                            let jal_max = JAL_RANGE.end().unsigned_abs();
                            let margin = distance.unsigned_abs() - jal_max;
                            min_unrelaxed_margin =
                                Some(min_unrelaxed_margin.map_or(margin, |m| m.min(margin)));
                        }
                    }
                } else if let Some((hi20_offset, sym_idx, addend)) = prev_hi20
                    && rel.offset() == hi20_offset
                    && !existing_deltas.is_some_and(|d| {
                        d.has_delta_at(hi20_offset) || d.has_delta_at(hi20_offset + 2)
                    })
                    && let Some(info) = resolve_symbol(sym_idx)
                    && !info.is_interposable
                    && !info.is_ifunc
                {
                    let output_address = info.output_address;
                    let off = hi20_offset as usize;
                    if off + 4 <= section_bytes.len() {
                        let lui_word =
                            u32::from_le_bytes(section_bytes[off..off + 4].try_into().unwrap());
                        let rd = (lui_word >> 7) & 0x1f;
                        let value = (output_address as i64 + addend) as u64;
                        if !emit_relocs
                            && let Some(gp) = gp_address
                            && distance_fits_gp(value as i64 - gp as i64)
                        {
                            raw_deltas.push((hi20_offset, 4));
                            new_cumulative_delta += 4;
                        } else if !emit_relocs
                            && RelaxationKind::hi20_is_zero(value, C::ADDRESS_SIZE)
                        {
                            raw_deltas.push((hi20_offset, 4));
                            new_cumulative_delta += 4;
                        } else if rvc && !emit_relocs && RelaxationKind::rd_valid_for_clui(rd) {
                            if RelaxationKind::hi20_fits_clui(value) {
                                raw_deltas.push((hi20_offset + 2, 2));
                                new_cumulative_delta += 2;
                            } else {
                                let hi20 = value.wrapping_add(0x800) >> 12;
                                let hi20_signed = hi20 as i64;
                                let margin = if hi20_signed > 31 {
                                    ((hi20_signed - 31) as u64) * 0x1000
                                } else if hi20_signed < -32 {
                                    // Address decreases from relaxation push hi20 further negative.
                                    // This can never be fixed.
                                    u64::MAX
                                } else {
                                    // hi20 == 0: need to cross one page boundary.
                                    0x1000u64
                                };
                                min_unrelaxed_margin =
                                    Some(min_unrelaxed_margin.map_or(margin, |m| m.min(margin)));
                            }
                        }
                    }
                } else if let Some((lo12_offset, sym_idx, addend)) = prev_lo12
                    && rel.offset() == lo12_offset
                    && !emit_relocs
                    && !existing_deltas.is_some_and(|d| d.has_delta_at(lo12_offset))
                    && lo12_offset as usize + 4 <= section_bytes.len()
                    && let Some(info) = resolve_symbol(sym_idx)
                    && !info.is_interposable
                    && !info.is_ifunc
                    && {
                        let value = (info.output_address as i64 + addend) as u64;
                        RelaxationKind::hi20_is_zero(value, C::ADDRESS_SIZE)
                            || gp_address
                                .is_some_and(|gp| distance_fits_gp(value as i64 - gp as i64))
                    }
                {
                    // Mark the LO12 instruction for rewriting. Its lui was deleted, either because
                    // %hi is zero or because the value is reachable from gp.
                    raw_deltas.push((lo12_offset, 0));
                }
                prev_call = None;
                prev_hi20 = None;
                prev_lo12 = None;
            }
            _ => {
                prev_call = None;
                prev_hi20 = None;
                prev_lo12 = None;
            }
        }
    }

    (raw_deltas, min_unrelaxed_margin)
}

/// Symbols that `collect_relaxation_deltas` may resolve.
fn collect_relaxation_referenced_symbols<C: ElfClass, R: Relocation<Platform = Elf<C>>>(
    relocations: impl Iterator<Item = R> + Clone,
    existing_deltas: Option<&SectionRelaxDeltas>,
) -> Vec<object::SymbolIndex> {
    let mut symbols = Vec::new();
    let mut prev_call: Option<(u64, object::SymbolIndex)> = None;
    let mut prev_hi20: Option<(u64, object::SymbolIndex)> = None;
    let mut prev_lo12: Option<(u64, object::SymbolIndex)> = None;

    for rel in ordered_relocations(relocations) {
        match rel.raw_type() {
            object::elf::R_RISCV_ALIGN => {
                prev_call = None;
                prev_hi20 = None;
                prev_lo12 = None;
            }
            object::elf::R_RISCV_CALL | object::elf::R_RISCV_CALL_PLT => {
                prev_call = rel.symbol().map(|sym_idx| (rel.offset(), sym_idx));
                prev_hi20 = None;
                prev_lo12 = None;
            }
            object::elf::R_RISCV_HI20 => {
                prev_hi20 = rel.symbol().map(|sym_idx| (rel.offset(), sym_idx));
                prev_call = None;
                prev_lo12 = None;
            }
            object::elf::R_RISCV_LO12_I | object::elf::R_RISCV_LO12_S => {
                prev_lo12 = rel.symbol().map(|sym_idx| (rel.offset(), sym_idx));
                prev_call = None;
                prev_hi20 = None;
            }
            object::elf::R_RISCV_RELAX => {
                if let Some((call_offset, sym_idx)) = prev_call
                    && rel.offset() == call_offset
                    && !existing_deltas.is_some_and(|d| {
                        d.has_delta_at(call_offset + 2) || d.has_delta_at(call_offset + 4)
                    })
                {
                    symbols.push(sym_idx);
                } else if let Some((hi20_offset, sym_idx)) = prev_hi20
                    && rel.offset() == hi20_offset
                    && !existing_deltas.is_some_and(|d| {
                        d.has_delta_at(hi20_offset) || d.has_delta_at(hi20_offset + 2)
                    })
                {
                    symbols.push(sym_idx);
                } else if let Some((lo12_offset, sym_idx)) = prev_lo12
                    && rel.offset() == lo12_offset
                    && !existing_deltas.is_some_and(|d| d.has_delta_at(lo12_offset))
                {
                    symbols.push(sym_idx);
                }
                prev_call = None;
                prev_hi20 = None;
                prev_lo12 = None;
            }
            _ => {
                prev_call = None;
                prev_hi20 = None;
                prev_lo12 = None;
            }
        }
    }

    symbols
}
