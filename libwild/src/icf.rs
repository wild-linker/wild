use crate::alignment::Alignment;
use crate::args::elf::IcfMode;
use crate::elf;
use crate::elf::EhFrameHdrEntry;
use crate::elf::Elf;
use crate::elf::ElfClass;
use crate::elf::RelocationRequirement;
use crate::elf::RelrEncoder;
use crate::elf::RelrEntryEncoding;
use crate::elf::part_id as elf_part_id;
use crate::error::Result;
use crate::input_data::FileId;
use crate::input_section_id::InputSectionId;
use crate::input_section_id::InputSectionIndex;
use crate::layout::FileLayoutState;
use crate::layout::GroupState;
use crate::layout::ObjectLayoutState;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::OutputSections;
use crate::output_section_map::OutputSectionMap;
use crate::part_id::PartId;
use crate::platform::Arch;
use crate::platform::ObjectFile as _;
use crate::platform::Platform as _;
use crate::platform::Relocation as _;
use crate::platform::SectionHeader as _;
use crate::resolution::IcfLeader;
use crate::resolution::SectionSlot;
use crate::string_merging;
use crate::string_merging::MergedStringsSection;
use crate::symbol_db::SymbolDb;
use crate::symbol_db::SymbolId;
use crate::thunks::ThunkLayoutBuilder;
use crate::timing_phase;
use crate::value_flags::FlagsForSymbol as _;
use crate::value_flags::PerSymbolFlags;
use crate::verbose_timing_phase;
use hashbrown::HashMap;
use linker_utils::relaxation::RelocationModifier;
use object::LittleEndian;
use object::read::elf::SectionHeader as _;
use rayon::iter::IndexedParallelIterator;
use rayon::iter::IntoParallelIterator;
use rayon::iter::IntoParallelRefIterator;
use rayon::iter::IntoParallelRefMutIterator;
use rayon::iter::ParallelIterator;
use rayon::slice::ParallelSlice;
use rayon::slice::ParallelSliceMut;
use smallvec::SmallVec;
use std::hash::BuildHasher as _;
use std::hash::Hash as _;
use std::hash::Hasher as _;
use std::io::BufWriter;
use std::io::Write as _;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

/// Maximum number of parallel refinement rounds before falling back to Valmari (2012).
const MAX_PARALLEL_REFINEMENT_ROUNDS: usize = 8;

const NOT_ELIGIBLE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct EligibleSection {
    file_id: FileId,
    section_index: InputSectionIndex,
    input_section_id: InputSectionId,
    output_section_id: OutputSectionId,
    alignment: Alignment,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RelocTargetKey {
    None(i64),
    FixedSymbol(SymbolId, i64),
    MergedString(OutputSectionId, u32, i64),
    FixedSection(InputSectionId, i64),
    Eligible {
        target_icf_idx: u32,
        offset_plus_addend: i64,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum StaticRelocTarget {
    None(i64),
    FixedSymbol(SymbolId, i64),
    MergedString(OutputSectionId, u32, i64),
    FixedSection(InputSectionId, i64),
    Eligible(i64),
}

impl RelocTargetKey {
    fn to_static(self) -> StaticRelocTarget {
        match self {
            Self::None(a) => StaticRelocTarget::None(a),
            Self::FixedSymbol(s, a) => StaticRelocTarget::FixedSymbol(s, a),
            Self::MergedString(sec, off, a) => StaticRelocTarget::MergedString(sec, off, a),
            Self::FixedSection(sec, off) => StaticRelocTarget::FixedSection(sec, off),
            Self::Eligible {
                offset_plus_addend, ..
            } => StaticRelocTarget::Eligible(offset_plus_addend),
        }
    }
}

type CieKey<'data> = (
    &'data [u8],
    SmallVec<[(u32, object::elf::RelocationType, Option<SymbolId>, i64); 1]>,
);

struct FdeKey<'data> {
    cie_id: u32,
    pc_begin_offset: u64,
    bytes_after_header: &'data [u8],
    reloc_count: u32,
}

struct SectionKey<'data> {
    output_section_id: OutputSectionId,
    sh_type: linker_utils::elf::SectionType,
    sh_flags: u64,
    data: &'data [u8],
    fdes: SmallVec<[FdeKey<'data>; 1]>,
    fde_relocations: SmallVec<[(u32, object::elf::RelocationType, StaticRelocTarget); 2]>,
    relocations: SmallVec<[(u64, object::elf::RelocationType, StaticRelocTarget); 8]>,
}

struct BucketClass {
    members: Vec<u32>,
    edges: Vec<SmallVec<[u32; 4]>>,
}

struct InitialPartition {
    class_id: Vec<u32>,
    candidate_classes: Vec<Vec<u32>>,
    active_graph: ActiveGraph,
    next_class_id: u32,
}

struct IcfContext<'a, 'data, C: ElfClass> {
    groups: &'a [GroupState<'data, Elf<C>>],
    symbol_db: &'a SymbolDb<'data, Elf<C>>,
    per_symbol_flags: &'a PerSymbolFlags,
    merged_strings: &'a OutputSectionMap<MergedStringsSection<'data>>,
    sections: &'a [EligibleSection],
    section_id_to_icf_idx: &'a [u32],
    fdes_by_section: &'a [SmallVec<[u32; 1]>],
    cie_icf_ids: &'a [Vec<Vec<u32>>],
}

impl<'a, 'data, C: ElfClass> IcfContext<'a, 'data, C> {
    #[inline(always)]
    fn object(&self, file_id: FileId) -> &'a ObjectLayoutState<'data, Elf<C>> {
        match &self.groups[file_id.group()].files[file_id.file()] {
            FileLayoutState::Object(obj) => obj,
            _ => unreachable!("ICF section must belong to an Object file"),
        }
    }

    fn classify_target(
        &self,
        src_obj: &ObjectLayoutState<'data, Elf<C>>,
        symbol: Option<object::SymbolIndex>,
        addend: i64,
    ) -> Result<RelocTargetKey> {
        let Some(sym_index) = symbol else {
            return Ok(RelocTargetKey::None(addend));
        };

        let local_sym_id = src_obj.symbol_id_range.input_to_id(sym_index);
        let def_sym_id = self.symbol_db.definition(local_sym_id);
        let mut flags = self.per_symbol_flags.flags_for_symbol(def_sym_id);
        flags.merge(self.per_symbol_flags.flags_for_symbol(local_sym_id));

        // Interposable symbols may be preempted at runtime, so references to distinct
        // interposable symbols must remain distinct.
        if flags.is_interposable() || flags.is_dynamic() || flags.is_ifunc() || flags.is_absolute()
        {
            return Ok(RelocTargetKey::FixedSymbol(def_sym_id, addend));
        }

        let target_file_id = self.symbol_db.file_id_for_symbol(def_sym_id);
        let FileLayoutState::Object(target_obj) =
            &self.groups[target_file_id.group()].files[target_file_id.file()]
        else {
            return Ok(RelocTargetKey::FixedSymbol(def_sym_id, addend));
        };

        let target_local_idx = target_obj.symbol_id_range.id_to_input(def_sym_id);
        let target_sym = target_obj.object.symbol(target_local_idx)?;
        let Some(target_sec_idx) = target_obj
            .object
            .symbol_section(target_sym, target_local_idx)?
        else {
            return Ok(RelocTargetKey::FixedSymbol(def_sym_id, addend));
        };

        if matches!(
            target_obj.sections[target_sec_idx.0],
            SectionSlot::MergeStrings(_)
        ) && let Some((out_sec, bucket_off, residual)) =
            string_merging::get_merged_string_key::<Elf<C>>(
                target_local_idx,
                addend,
                target_obj.object,
                &target_obj.sections,
                &self.symbol_db.section_part_ids,
                target_obj.section_id_range,
                self.merged_strings,
            )?
        {
            return Ok(RelocTargetKey::MergedString(out_sec, bucket_off, residual));
        }

        let sym_offset = target_obj
            .object
            .symbol_offset_in_section(target_sym, target_sec_idx)?;
        let offset_plus_addend = (sym_offset as i64).wrapping_add(addend);
        let target_sec_id = target_obj.section_id_range.input_to_id(target_sec_idx);
        let target_icf_idx = self.section_id_to_icf_idx[target_sec_id.as_usize()];
        if target_icf_idx == NOT_ELIGIBLE {
            Ok(RelocTargetKey::FixedSection(
                target_sec_id,
                offset_plus_addend,
            ))
        } else {
            Ok(RelocTargetKey::Eligible {
                target_icf_idx,
                offset_plus_addend,
            })
        }
    }

    fn hash_section(&self, icf_idx: usize) -> Result<u64> {
        let sec = self.sections[icf_idx];
        let obj = self.object(sec.file_id);
        let sec_idx: object::SectionIndex = sec.section_index.into();
        let header = obj.object.section(sec_idx)?;
        let data = obj.object.raw_section_data(header)?;

        let mut hasher = foldhash::fast::FixedState::default().build_hasher();
        sec.output_section_id.hash(&mut hasher);
        header.sh_type(LittleEndian).hash(&mut hasher);
        (header.sh_flags(LittleEndian).0 & !object::elf::SHF_GROUP.0).hash(&mut hasher);
        data.len().hash(&mut hasher);
        hasher.write(data);

        let fde_indices = &self.fdes_by_section[icf_idx];
        fde_indices.len().hash(&mut hasher);
        let obj_cie_ids = &self.cie_icf_ids[sec.file_id.group()][sec.file_id.file()];
        for &fde_idx in fde_indices {
            let fde = &obj.format_specific.icf_fdes[fde_idx as usize];
            obj_cie_ids[fde.cie_index as usize].hash(&mut hasher);
            fde.pc_begin_offset.hash(&mut hasher);
            fde.bytes_after_header.len().hash(&mut hasher);
            hasher.write(fde.bytes_after_header);
            fde.relocations.len().hash(&mut hasher);
            for rel in &fde.relocations {
                rel.offset_in_entry.hash(&mut hasher);
                rel.r_type.hash(&mut hasher);
                self.classify_target(obj, rel.symbol, rel.addend)?
                    .to_static()
                    .hash(&mut hasher);
            }
        }

        let mut rel_count = 0usize;
        obj.relocations(sec_idx)?.for_each(|rel| {
            rel_count += 1;
            rel.offset().hash(&mut hasher);
            rel.raw_type().hash(&mut hasher);
            self.classify_target(obj, rel.symbol(), rel.addend())?
                .to_static()
                .hash(&mut hasher);
            Ok(RelocationModifier::Normal)
        })?;
        rel_count.hash(&mut hasher);

        Ok(hasher.finish())
    }

    fn extract_section_key(
        &self,
        icf_idx: usize,
    ) -> Result<(SectionKey<'data>, SmallVec<[u32; 4]>)> {
        let sec = self.sections[icf_idx];
        let obj = self.object(sec.file_id);
        let sec_idx: object::SectionIndex = sec.section_index.into();
        let hdr = obj.object.section(sec_idx)?;
        let sh_type = hdr.sh_type(LittleEndian);
        let sh_flags = hdr.sh_flags(LittleEndian).0 & !object::elf::SHF_GROUP.0;
        let data = obj.object.raw_section_data(hdr)?;

        let mut eligible_edges: SmallVec<[u32; 4]> = SmallVec::new();
        let fdes_slice = &self.fdes_by_section[icf_idx];
        let mut fdes = SmallVec::with_capacity(fdes_slice.len());
        let mut fde_relocations = SmallVec::new();
        if !fdes_slice.is_empty() {
            let cie_ids = &self.cie_icf_ids[sec.file_id.group()][sec.file_id.file()];
            for &fde_idx in fdes_slice {
                let fde = &obj.format_specific.icf_fdes[fde_idx as usize];
                fdes.push(FdeKey {
                    cie_id: cie_ids[fde.cie_index as usize],
                    pc_begin_offset: fde.pc_begin_offset,
                    bytes_after_header: fde.bytes_after_header,
                    reloc_count: fde.relocations.len() as u32,
                });
                for rel in &fde.relocations {
                    let target = self.classify_target(obj, rel.symbol, rel.addend)?;
                    if let RelocTargetKey::Eligible { target_icf_idx, .. } = target {
                        eligible_edges.push(target_icf_idx);
                    }
                    fde_relocations.push((rel.offset_in_entry, rel.r_type, target.to_static()));
                }
            }
        }

        let mut relocations = SmallVec::new();
        obj.relocations(sec_idx)?.for_each(|rel| {
            let target = self.classify_target(obj, rel.symbol(), rel.addend())?;
            if let RelocTargetKey::Eligible { target_icf_idx, .. } = target {
                eligible_edges.push(target_icf_idx);
            }
            relocations.push((rel.offset(), rel.raw_type(), target.to_static()));
            Ok(RelocationModifier::Normal)
        })?;

        Ok((
            SectionKey {
                output_section_id: sec.output_section_id,
                sh_type,
                sh_flags,
                data,
                fdes,
                fde_relocations,
                relocations,
            },
            eligible_edges,
        ))
    }

    fn matches_section_key(
        &self,
        key: &SectionKey<'data>,
        icf_idx: usize,
        eligible_edges: &mut SmallVec<[u32; 4]>,
    ) -> Result<bool> {
        eligible_edges.clear();
        let sec = self.sections[icf_idx];
        if sec.output_section_id != key.output_section_id {
            return Ok(false);
        }

        let obj = self.object(sec.file_id);
        let sec_idx: object::SectionIndex = sec.section_index.into();
        let hdr = obj.object.section(sec_idx)?;
        if hdr.sh_type(LittleEndian) != key.sh_type {
            return Ok(false);
        }
        if (hdr.sh_flags(LittleEndian).0 & !object::elf::SHF_GROUP.0) != key.sh_flags {
            return Ok(false);
        }

        let data = obj.object.raw_section_data(hdr)?;
        if data != key.data {
            return Ok(false);
        }

        let fdes_slice = &self.fdes_by_section[icf_idx];
        if fdes_slice.len() != key.fdes.len() {
            return Ok(false);
        }
        if !fdes_slice.is_empty() {
            let cie_ids = &self.cie_icf_ids[sec.file_id.group()][sec.file_id.file()];
            let mut fde_rel_pos = 0usize;
            for (&fde_idx, expected_fde) in fdes_slice.iter().zip(key.fdes.iter()) {
                let fde = &obj.format_specific.icf_fdes[fde_idx as usize];
                if cie_ids[fde.cie_index as usize] != expected_fde.cie_id
                    || fde.pc_begin_offset != expected_fde.pc_begin_offset
                    || fde.bytes_after_header != expected_fde.bytes_after_header
                    || fde.relocations.len() != expected_fde.reloc_count as usize
                {
                    return Ok(false);
                }
                for rel in &fde.relocations {
                    let expected = key.fde_relocations[fde_rel_pos];
                    fde_rel_pos += 1;
                    if rel.offset_in_entry != expected.0 || rel.r_type != expected.1 {
                        return Ok(false);
                    }
                    let target = self.classify_target(obj, rel.symbol, rel.addend)?;
                    if target.to_static() != expected.2 {
                        return Ok(false);
                    }
                    if let RelocTargetKey::Eligible { target_icf_idx, .. } = target {
                        eligible_edges.push(target_icf_idx);
                    }
                }
            }
        }

        let mut rel_pos = 0usize;
        let mut mismatch = false;
        obj.relocations(sec_idx)?.for_each(|rel| {
            if mismatch {
                return Ok(RelocationModifier::Normal);
            }
            if rel_pos >= key.relocations.len() {
                mismatch = true;
                return Ok(RelocationModifier::Normal);
            }
            let expected = key.relocations[rel_pos];
            rel_pos += 1;
            if rel.offset() != expected.0 || rel.raw_type() != expected.1 {
                mismatch = true;
                return Ok(RelocationModifier::Normal);
            }
            let target = self.classify_target(obj, rel.symbol(), rel.addend())?;
            if target.to_static() != expected.2 {
                mismatch = true;
                return Ok(RelocationModifier::Normal);
            }
            if let RelocTargetKey::Eligible { target_icf_idx, .. } = target {
                eligible_edges.push(target_icf_idx);
            }
            Ok(RelocationModifier::Normal)
        })?;

        Ok(!mismatch && rel_pos == key.relocations.len())
    }
}

pub(crate) fn icf_sections_elf<'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    groups: &mut [GroupState<'data, Elf<C>>],
    symbol_db: &mut SymbolDb<'data, Elf<C>>,
    per_symbol_flags: &PerSymbolFlags,
    output_sections: &OutputSections<'data, Elf<C>>,
    merged_strings: &OutputSectionMap<MergedStringsSection<'data>>,
    thunk_layout_builder: Option<&ThunkLayoutBuilder>,
) -> Result<bool> {
    if symbol_db.args.icf == IcfMode::None || symbol_db.args.should_output_partial_object {
        return Ok(false);
    }

    timing_phase!("Identical code folding");

    let cie_icf_ids = uniquify_cies(groups, symbol_db);
    let gathered = gather_eligible_sections(groups, symbol_db, output_sections)?;
    let sections = gathered.sections;
    let section_id_to_icf_idx = gathered.section_id_to_icf_idx;
    let fdes_by_section = gathered.fdes_by_section;

    if sections.len() < 2 {
        return Ok(false);
    }

    let InitialPartition {
        mut class_id,
        candidate_classes,
        active_graph,
        mut next_class_id,
    } = {
        let ctx = IcfContext {
            groups,
            symbol_db,
            per_symbol_flags,
            merged_strings,
            sections: &sections,
            section_id_to_icf_idx: &section_id_to_icf_idx,
            fdes_by_section: &fdes_by_section,
            cie_icf_ids: &cie_icf_ids,
        };
        build_initial_partition(&ctx)?
    };

    if candidate_classes.is_empty() {
        return Ok(false);
    }

    if !active_graph.active_classes.is_empty() {
        verbose_timing_phase!("Refine ICF partitions");
        refine_partitions(
            &mut class_id,
            active_graph.active_classes,
            &active_graph.edges,
            &active_graph.edge_indices,
            &mut next_class_id,
        );
    }

    // Group surviving multi-member equivalence classes by final class ID. Only vertices that were
    // in an initial candidate class can belong to a multi-member final class.
    let final_classes: Vec<Vec<u32>> = {
        verbose_timing_phase!("Group final ICF classes");
        let mut by_class: HashMap<u32, Vec<u32>> = HashMap::new();
        for members in &candidate_classes {
            for &v in members {
                by_class.entry(class_id[v as usize]).or_default().push(v);
            }
        }
        let mut classes: Vec<Vec<u32>> = by_class
            .into_values()
            .filter(|members| members.len() >= 2)
            .collect();
        for members in &mut classes {
            members.sort_unstable();
        }
        classes.sort_unstable_by_key(|members| members[0]);
        classes
    };

    if final_classes.is_empty() {
        return Ok(false);
    }

    if symbol_db.args.print_icf_sections {
        print_icf_sections(groups, &sections, &final_classes)?;
    }

    apply_folding::<C, A>(
        groups,
        symbol_db,
        per_symbol_flags,
        output_sections,
        thunk_layout_builder,
        &sections,
        &fdes_by_section,
        &final_classes,
    )?;

    Ok(true)
}

fn uniquify_cies<'data, C: ElfClass>(
    groups: &[GroupState<'data, Elf<C>>],
    symbol_db: &SymbolDb<'data, Elf<C>>,
) -> Vec<Vec<Vec<u32>>> {
    verbose_timing_phase!("Uniquify CIEs for ICF");
    let mut map: HashMap<CieKey<'data>, u32> = HashMap::new();

    groups
        .iter()
        .map(|group| {
            group
                .files
                .iter()
                .map(|file| {
                    let FileLayoutState::Object(obj) = file else {
                        return Vec::new();
                    };
                    obj.format_specific
                        .icf_cies
                        .iter()
                        .map(|cie| {
                            let rels: SmallVec<[_; 1]> = cie
                                .relocations
                                .iter()
                                .map(|rel| {
                                    let sym = rel.symbol.map(|s| {
                                        symbol_db.definition(obj.symbol_id_range.input_to_id(s))
                                    });
                                    (rel.offset_in_entry, rel.r_type, sym, rel.addend)
                                })
                                .collect();
                            let next_id = map.len() as u32;
                            *map.entry((cie.bytes, rels)).or_insert(next_id)
                        })
                        .collect()
                })
                .collect()
        })
        .collect()
}

fn is_c_identifier(name: &[u8]) -> bool {
    let Some((&first, rest)) = name.split_first() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && rest.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_eligible_section<C: ElfClass>(
    obj: &ObjectLayoutState<'_, Elf<C>>,
    section_index: object::SectionIndex,
    slot: &SectionSlot,
) -> Result<bool> {
    let SectionSlot::Loaded(sec) = slot else {
        return Ok(false);
    };
    if sec.size == 0 {
        return Ok(false);
    }

    let header = obj.object.section(section_index)?;
    if !header.is_alloc() || header.is_no_bits() || header.is_tls() {
        return Ok(false);
    }

    let name = obj.object.section_name(section_index).unwrap_or_default();
    if is_c_identifier(name) {
        return Ok(false);
    }

    if header.is_executable() {
        return Ok(name != b".init" && name != b".fini");
    }

    Ok(name == b".gcc_except_table" || name.starts_with(b".gcc_except_table."))
}

struct GatheredSections {
    sections: Vec<EligibleSection>,
    section_id_to_icf_idx: Vec<u32>,
    fdes_by_section: Vec<SmallVec<[u32; 1]>>,
}

struct ActiveGraph {
    edges: Vec<u32>,
    edge_indices: Vec<u32>,
    active_classes: Vec<Vec<u32>>,
}

fn gather_eligible_sections<'data, C: ElfClass>(
    groups: &[GroupState<'data, Elf<C>>],
    symbol_db: &SymbolDb<'data, Elf<C>>,
    output_sections: &OutputSections<'data, Elf<C>>,
) -> Result<GatheredSections> {
    verbose_timing_phase!("Gather ICF sections");

    let per_group: Vec<Vec<(EligibleSection, SmallVec<[u32; 1]>)>> = groups
        .par_iter()
        .map(
            |group| -> Result<Vec<(EligibleSection, SmallVec<[u32; 1]>)>> {
                verbose_timing_phase!("Gather ICF sections for group");
                let mut out = Vec::new();
                for file in &group.files {
                    let FileLayoutState::Object(obj) = file else {
                        continue;
                    };
                    let mut fdes_for_obj: HashMap<InputSectionIndex, SmallVec<[u32; 1]>> =
                        HashMap::new();
                    for (fde_idx, fde) in obj.format_specific.icf_fdes.iter().enumerate() {
                        fdes_for_obj
                            .entry(fde.target_section)
                            .or_default()
                            .push(fde_idx as u32);
                    }

                    for (idx, slot) in obj.sections.iter().enumerate() {
                        let sec_idx = object::SectionIndex(idx);
                        if !is_eligible_section(obj, sec_idx, slot)? {
                            continue;
                        }
                        let input_section_id = obj.section_id_range.input_to_id(sec_idx);
                        let part_id = symbol_db.section_part_ids[input_section_id.as_usize()];
                        let output_section_id = part_id.output_section_id::<Elf<C>>();
                        let alignment = part_id.alignment(output_sections);
                        let sec_fdes = fdes_for_obj
                            .remove(&InputSectionIndex::from(sec_idx))
                            .unwrap_or_default();
                        out.push((
                            EligibleSection {
                                file_id: obj.file_id,
                                section_index: sec_idx.into(),
                                input_section_id,
                                output_section_id,
                                alignment,
                            },
                            sec_fdes,
                        ));
                    }
                }
                Ok(out)
            },
        )
        .collect::<Result<Vec<_>>>()?;

    let (sections, section_id_to_icf_idx, fdes_by_section) = {
        verbose_timing_phase!("Flatten ICF sections");
        let total: usize = per_group.iter().map(Vec::len).sum();
        let mut sections = Vec::with_capacity(total);
        let mut fdes_by_section = Vec::with_capacity(total);
        let mut section_id_to_icf_idx = vec![NOT_ELIGIBLE; symbol_db.section_part_ids.len()];

        for group_secs in per_group {
            for (sec, fdes) in group_secs {
                let icf_idx = sections.len() as u32;
                section_id_to_icf_idx[sec.input_section_id.as_usize()] = icf_idx;
                sections.push(sec);
                fdes_by_section.push(fdes);
            }
        }

        (sections, section_id_to_icf_idx, fdes_by_section)
    };

    Ok(GatheredSections {
        sections,
        section_id_to_icf_idx,
        fdes_by_section,
    })
}

fn build_initial_partition<C: ElfClass>(ctx: &IcfContext<'_, '_, C>) -> Result<InitialPartition> {
    verbose_timing_phase!("ICF initial partition");
    let n = ctx.sections.len();

    let mut hashes = vec![0u64; n];
    {
        verbose_timing_phase!("Hash ICF sections");
        let chunk_size = n.div_ceil(rayon::current_num_threads() * 8).max(256);
        hashes.par_chunks_mut(chunk_size).enumerate().try_for_each(
            |(chunk_idx, chunk)| -> Result {
                verbose_timing_phase!("Hash ICF sections chunk");
                let base = chunk_idx * chunk_size;
                for (offset, slot) in chunk.iter_mut().enumerate() {
                    *slot = ctx.hash_section(base + offset)?;
                }
                Ok(())
            },
        )?;
    }

    let num_buckets = (rayon::current_num_threads() * 16)
        .next_power_of_two()
        .clamp(16, 256);
    let bucket_mask = num_buckets - 1;
    let initial_bucket_cap = n / num_buckets + 16;

    let mut buckets: Vec<Vec<(u64, u32)>> = (0..num_buckets)
        .map(|_| Vec::with_capacity(initial_bucket_cap))
        .collect();
    {
        verbose_timing_phase!("Scatter ICF hash buckets");
        for (idx, &h) in hashes.iter().enumerate() {
            buckets[(h as usize) & bucket_mask].push((h, idx as u32));
        }
    }

    let bucket_classes: Vec<Vec<BucketClass>> = {
        verbose_timing_phase!("Verify ICF hash buckets");
        buckets
            .into_par_iter()
            .map(|mut entries| -> Result<Vec<BucketClass>> {
                verbose_timing_phase!("Verify ICF hash bucket");
                entries.sort_unstable_by_key(|&(h, idx)| (h, idx));
                let mut classes: Vec<BucketClass> = Vec::new();
                let mut scratch_edges: SmallVec<[u32; 4]> = SmallVec::new();
                let mut i = 0;
                while i < entries.len() {
                    let h = entries[i].0;
                    let run_start = i;
                    while i < entries.len() && entries[i].0 == h {
                        i += 1;
                    }
                    if i - run_start < 2 {
                        continue;
                    }

                    let first_idx = entries[run_start].1;
                    let (first_key, first_edges) = ctx.extract_section_key(first_idx as usize)?;
                    let first_edges_vec = if first_edges.is_empty() {
                        Vec::new()
                    } else {
                        vec![first_edges]
                    };
                    let mut run_groups: SmallVec<[(SectionKey<'_>, BucketClass); 1]> =
                        SmallVec::new();
                    run_groups.push((
                        first_key,
                        BucketClass {
                            members: vec![first_idx],
                            edges: first_edges_vec,
                        },
                    ));

                    for &(_, idx) in &entries[run_start + 1..i] {
                        let mut matched = false;
                        for (rep_key, group) in &mut run_groups {
                            if ctx.matches_section_key(rep_key, idx as usize, &mut scratch_edges)? {
                                group.members.push(idx);
                                if !group.edges.is_empty() {
                                    group.edges.push(std::mem::take(&mut scratch_edges));
                                }
                                matched = true;
                                break;
                            }
                        }
                        if !matched {
                            let (key, item_edges) = ctx.extract_section_key(idx as usize)?;
                            let edges_vec = if item_edges.is_empty() {
                                Vec::new()
                            } else {
                                vec![item_edges]
                            };
                            run_groups.push((
                                key,
                                BucketClass {
                                    members: vec![idx],
                                    edges: edges_vec,
                                },
                            ));
                        }
                    }

                    for (_, group) in run_groups {
                        if group.members.len() >= 2 {
                            classes.push(group);
                        }
                    }
                }
                Ok(classes)
            })
            .collect::<Result<Vec<_>>>()?
    };

    // Assign every vertex its own index as initial singleton class ID, then overwrite candidate
    // classes with a shared class ID and build the active-edge CSR.
    let (class_id, candidate_classes, active_graph) = {
        verbose_timing_phase!("Assign initial ICF class IDs");
        let mut class_id: Vec<u32> = (0..n as u32).collect();
        let mut candidate_classes = Vec::new();
        let mut active_classes = Vec::new();
        let mut edge_counts = vec![0u32; n + 1];
        let mut active_edge_lists: Vec<(u32, SmallVec<[u32; 4]>)> = Vec::new();

        for groups in bucket_classes {
            for group in groups {
                let shared_id = group.members[0];
                for &v in &group.members {
                    class_id[v as usize] = shared_id;
                }
                if !group.edges.is_empty() {
                    active_classes.push(group.members.clone());
                    for (&v, targets) in group.members.iter().zip(group.edges) {
                        edge_counts[v as usize + 1] = targets.len() as u32;
                        active_edge_lists.push((v, targets));
                    }
                }
                candidate_classes.push(group.members);
            }
        }

        let edges = {
            verbose_timing_phase!("Build ICF edge CSR");
            for i in 1..=n {
                edge_counts[i] += edge_counts[i - 1];
            }
            let mut edges = vec![0u32; edge_counts[n] as usize];
            for (v, targets) in active_edge_lists {
                let start = edge_counts[v as usize] as usize;
                edges[start..start + targets.len()].copy_from_slice(&targets);
            }
            edges
        };

        (
            class_id,
            candidate_classes,
            ActiveGraph {
                edges,
                edge_indices: edge_counts,
                active_classes,
            },
        )
    };

    Ok(InitialPartition {
        class_id,
        candidate_classes,
        active_graph,
        next_class_id: n as u32,
    })
}

fn print_icf_sections<C: ElfClass>(
    groups: &[GroupState<'_, Elf<C>>],
    sections: &[EligibleSection],
    classes: &[Vec<u32>],
) -> Result {
    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    for members in classes {
        let leader = sections[members[0] as usize];
        let FileLayoutState::Object(leader_obj) =
            &groups[leader.file_id.group()].files[leader.file_id.file()]
        else {
            continue;
        };
        writeln!(
            out,
            "selected section {}:({})",
            leader_obj.input,
            leader_obj
                .object
                .section_display_name(leader.section_index.into())
        )?;
        for &member_idx in &members[1..] {
            let sec = sections[member_idx as usize];
            let FileLayoutState::Object(obj) =
                &groups[sec.file_id.group()].files[sec.file_id.file()]
            else {
                continue;
            };
            writeln!(
                out,
                "  removing identical section {}:({})",
                obj.input,
                obj.object.section_display_name(sec.section_index.into())
            )?;
        }
    }
    out.flush()?;
    Ok(())
}

#[expect(clippy::too_many_arguments)]
fn apply_folding<'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    groups: &mut [GroupState<'data, Elf<C>>],
    symbol_db: &mut SymbolDb<'data, Elf<C>>,
    per_symbol_flags: &PerSymbolFlags,
    output_sections: &OutputSections<'data, Elf<C>>,
    thunk_layout_builder: Option<&ThunkLayoutBuilder>,
    sections: &[EligibleSection],
    fdes_by_section: &[SmallVec<[u32; 1]>],
    classes: &[Vec<u32>],
) -> Result {
    verbose_timing_phase!("Apply ICF folding");

    // Promote each leader's alignment to the maximum alignment of its class.
    {
        verbose_timing_phase!("Promote ICF leader alignments");
        for members in classes {
            let leader = sections[members[0] as usize];
            let max_align = members
                .iter()
                .map(|&idx| sections[idx as usize].alignment)
                .max()
                .unwrap_or(leader.alignment);

            if max_align > leader.alignment && leader.output_section_id.is_regular::<Elf<C>>() {
                let group = &mut groups[leader.file_id.group()];
                let FileLayoutState::Object(obj) = &mut group.files[leader.file_id.file()] else {
                    unreachable!();
                };
                let SectionSlot::Loaded(sec) = obj.sections[leader.section_index.as_usize()] else {
                    unreachable!();
                };
                let old_part_id = symbol_db.section_part_ids[leader.input_section_id.as_usize()];
                let new_part_id = leader
                    .output_section_id
                    .part_id_with_alignment::<Elf<C>>(max_align);

                group
                    .common
                    .deallocate(old_part_id, sec.capacity(old_part_id, output_sections));
                symbol_db.section_part_ids[leader.input_section_id.as_usize()] = new_part_id;
                group
                    .common
                    .allocate(new_part_id, sec.capacity(new_part_id, output_sections));

                if let Some(tb) = thunk_layout_builder {
                    let primary = tb.primary_function_part_id();
                    if old_part_id == primary && new_part_id != primary {
                        obj.post_gc_primary_bytes -= sec.size;
                    } else if old_part_id != primary && new_part_id == primary {
                        obj.post_gc_primary_bytes += sec.size;
                    }
                }
            }
        }
    }

    // Group folded sections by owning group so each group can be updated in parallel.
    let mut folded_by_group: Vec<Vec<(usize, IcfLeader, PartId)>> = vec![Vec::new(); groups.len()];
    {
        verbose_timing_phase!("Group folded ICF sections");
        for members in classes {
            let leader_sec = sections[members[0] as usize];
            let leader = IcfLeader {
                file_id: leader_sec.file_id,
                section_index: leader_sec.section_index,
            };
            let leader_part_id = symbol_db.section_part_ids[leader_sec.input_section_id.as_usize()];
            for &member_idx in &members[1..] {
                let sec = sections[member_idx as usize];
                folded_by_group[sec.file_id.group()].push((
                    member_idx as usize,
                    leader,
                    leader_part_id,
                ));
            }
        }
    }

    let section_part_ids = &symbol_db.section_part_ids;
    let sym_db_ref: &SymbolDb<'data, Elf<C>> = symbol_db;

    groups
        .par_iter_mut()
        .zip(folded_by_group)
        .try_for_each(|(group, folded_list)| -> Result {
            if folded_list.is_empty() {
                return Ok(());
            }
            verbose_timing_phase!("Apply ICF folding for group");
            for (icf_idx, leader, leader_part_id) in folded_list {
                let sec_info = sections[icf_idx];
                let sec_idx: object::SectionIndex = sec_info.section_index.into();
                let FileLayoutState::Object(obj) = &mut group.files[sec_info.file_id.file()] else {
                    unreachable!();
                };
                let SectionSlot::Loaded(sec) = obj.sections[sec_idx.0] else {
                    unreachable!();
                };
                let part_id = section_part_ids[sec_info.input_section_id.as_usize()];

                group
                    .common
                    .deallocate(part_id, sec.capacity(part_id, output_sections));

                // Undo .eh_frame and .eh_frame_hdr allocations for this folded section's FDEs.
                let fdes = &fdes_by_section[icf_idx];
                if !fdes.is_empty() {
                    let fde_bytes: u64 = fdes
                        .iter()
                        .map(|&fi| u64::from(obj.format_specific.icf_fdes[fi as usize].frame_size))
                        .sum();
                    obj.format_specific.eh_frame_size -= fde_bytes;
                    if sym_db_ref.args.should_write_eh_frame_hdr {
                        group.common.deallocate(
                            elf_part_id::EH_FRAME_HDR,
                            size_of::<EhFrameHdrEntry>() as u64 * fdes.len() as u64,
                        );
                    }
                }

                // Undo dynamic relocation allocations emitted for this folded section.
                undo_section_dynamic_relocations::<C, A>(
                    obj,
                    &mut group.common,
                    sec_idx,
                    part_id,
                    sym_db_ref,
                    per_symbol_flags,
                )?;

                // Undo --emit-relocs relocation section allocation if present.
                if sym_db_ref.args.emit_relocs
                    && let Some(rela_sec_idx) =
                        Elf::<C>::relocation_section(&obj.relocations, sec_idx)
                    && let SectionSlot::Loaded(rela_sec) = obj.sections[rela_sec_idx.0]
                {
                    let rela_part_id = obj.section_part_id(rela_sec_idx, section_part_ids);
                    group.common.deallocate(
                        rela_part_id,
                        rela_sec.capacity(rela_part_id, output_sections),
                    );
                    obj.sections[rela_sec_idx.0] = SectionSlot::Discard;
                }

                obj.erratum_sections.remove(&sec_idx.0);
                obj.format_specific
                    .erratum_sections
                    .remove(&sec_info.section_index);

                if let Some(tb) = thunk_layout_builder {
                    let primary = tb.primary_function_part_id();
                    if part_id == primary {
                        obj.post_gc_primary_bytes -= sec.size;
                    } else if leader_part_id == primary {
                        // A non-primary section was folded into a primary-part leader, so ensure
                        // its canonical symbols are tracked if referenced from non-primary code.
                        for (local_sym_idx, sym) in obj.object.enumerate_symbols() {
                            let sym_id = obj.symbol_id_range.input_to_id(local_sym_idx);
                            if sym_db_ref.is_canonical(sym_id)
                                && obj.object.symbol_section(sym, local_sym_idx)? == Some(sec_idx)
                            {
                                tb.add_non_primary_referenced_symbol(sym_id);
                            }
                        }
                    }
                }

                obj.sections[sec_idx.0] = SectionSlot::IcfFolded(leader);
            }
            Ok(())
        })?;

    Ok(())
}

fn undo_section_dynamic_relocations<'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    obj: &ObjectLayoutState<'data, Elf<C>>,
    common: &mut crate::layout::CommonGroupState<'data, Elf<C>>,
    section_index: object::SectionIndex,
    section_part_id: PartId,
    symbol_db: &SymbolDb<'data, Elf<C>>,
    per_symbol_flags: &PerSymbolFlags,
) -> Result {
    let args = symbol_db.args;
    let output_kind = symbol_db.output_kind;
    let header = obj.object.section(section_index)?;
    let mut relr_writer = RelrEncoder::<C>::default();

    obj.relocations(section_index)?.for_each(|rel| {
        let Some(local_sym_index) = rel.symbol() else {
            return Ok(RelocationModifier::Normal);
        };
        let local_sym_id = obj.symbol_id_range.input_to_id(local_sym_index);
        let sym_id = symbol_db.definition(local_sym_id);
        let mut flags = per_symbol_flags.flags_for_symbol(sym_id);
        flags.merge(per_symbol_flags.flags_for_symbol(local_sym_id));

        let mut classified = elf::classify_symbol_relocation::<C, A, _>(
            obj.object,
            &rel,
            header,
            args,
            output_kind,
            flags,
        )?;
        let rel_offset = classified.rel_offset;
        let next_modifier = classified.next_modifier;

        elf::relocation_requirements::<C, A, _, _>(
            args,
            output_kind,
            header,
            false,
            &mut classified,
            || symbol_db.symbol_name_for_display(sym_id),
            || symbol_db.symbol_debug(per_symbol_flags, sym_id),
            |requirement| {
                match requirement {
                    RelocationRequirement::DynamicRelocation => {
                        common.deallocate(elf_part_id::RELA_DYN_GENERAL, C::RELA_ENTRY_SIZE);
                    }
                    RelocationRequirement::RelativeRelocation => {
                        if args.is_relr_enabled()
                            && section_part_id != elf_part_id::EH_FRAME
                            && elf::can_pack_relative_relocation(
                                header.sh_addralign(LittleEndian).into(),
                                rel_offset,
                            )
                        {
                            relr_writer.encode(rel_offset, |_, encoding| {
                                if matches!(encoding, RelrEntryEncoding::New) {
                                    common.deallocate(elf_part_id::RELR_DYN, C::RELR_ENTRY_SIZE);
                                }
                                Ok(())
                            })?;
                        } else {
                            common.deallocate(elf_part_id::RELA_DYN_RELATIVE, C::RELA_ENTRY_SIZE);
                        }
                    }
                    RelocationRequirement::StaticTls
                    | RelocationRequirement::Tlsld
                    | RelocationRequirement::Textrel => {}
                }
                Ok(())
            },
        )?;

        Ok(next_modifier)
    })
}

/// Refines an initial equivalence partition over a labeled directed graph to its coarsest
/// fixpoint. Each class in `active_classes` must contain at least two vertices sharing the same
/// out-degree (>= 1), and `class_id` must assign distinct IDs to distinct initial classes.
pub(crate) fn refine_partitions(
    class_id: &mut [u32],
    mut active_classes: Vec<Vec<u32>>,
    edges: &[u32],
    edge_indices: &[u32],
    next_class_id: &mut u32,
) {
    refine_partitions_with_limit(
        class_id,
        &mut active_classes,
        edges,
        edge_indices,
        next_class_id,
        MAX_PARALLEL_REFINEMENT_ROUNDS,
    );
}

fn refine_partitions_with_limit(
    class_id: &mut [u32],
    active_classes: &mut Vec<Vec<u32>>,
    edges: &[u32],
    edge_indices: &[u32],
    next_class_id: &mut u32,
    max_parallel_rounds: usize,
) {
    for _ in 0..max_parallel_rounds {
        if active_classes.is_empty() {
            return;
        }
        let changed =
            refine_parallel_round(class_id, active_classes, edges, edge_indices, next_class_id);
        if !changed {
            return;
        }
    }

    if !active_classes.is_empty() {
        refine_valmari(class_id, active_classes, edges, edge_indices, next_class_id);
    }
}

#[inline(always)]
fn vertex_edges<'a>(v: u32, edges: &'a [u32], edge_indices: &[u32]) -> &'a [u32] {
    let start = edge_indices[v as usize] as usize;
    let end = edge_indices[v as usize + 1] as usize;
    &edges[start..end]
}

#[inline(always)]
fn same_edge_classes(
    a: u32,
    b: u32,
    class_id: &[u32],
    edges: &[u32],
    edge_indices: &[u32],
) -> bool {
    let ea = vertex_edges(a, edges, edge_indices);
    let eb = vertex_edges(b, edges, edge_indices);
    debug_assert_eq!(ea.len(), eb.len());
    ea.iter()
        .zip(eb.iter())
        .all(|(&ta, &tb)| class_id[ta as usize] == class_id[tb as usize])
}

fn hash_edge_classes(v: u32, class_id: &[u32], edges: &[u32], edge_indices: &[u32]) -> u64 {
    let mut hasher = foldhash::fast::FixedState::default().build_hasher();
    for &target in vertex_edges(v, edges, edge_indices) {
        hasher.write_u32(class_id[target as usize]);
    }
    hasher.finish()
}

struct SplitResult {
    kept_classes: Vec<Vec<u32>>,
    updates: Vec<(u32, u32)>,
}

fn refine_parallel_round(
    class_id: &mut [u32],
    active_classes: &mut Vec<Vec<u32>>,
    edges: &[u32],
    edge_indices: &[u32],
    next_class_id: &mut u32,
) -> bool {
    verbose_timing_phase!("Refine ICF parallel round");
    let next_id = AtomicU32::new(*next_class_id);

    let chunk_size = active_classes
        .len()
        .div_ceil(rayon::current_num_threads() * 8)
        .max(64);
    let results: Vec<SplitResult> = active_classes
        .par_chunks(chunk_size)
        .map(|chunk| {
            verbose_timing_phase!("Refine ICF classes chunk");
            let mut kept_classes = Vec::new();
            let mut updates = Vec::new();
            for members in chunk {
                if members.len() == 2 {
                    let a = members[0];
                    let b = members[1];
                    if same_edge_classes(a, b, class_id, edges, edge_indices) {
                        kept_classes.push(members.clone());
                    } else {
                        let new_id = next_id.fetch_add(1, Ordering::Relaxed);
                        updates.push((b, new_id));
                    }
                    continue;
                }

                let first = members[0];
                if members[1..]
                    .iter()
                    .all(|&u| same_edge_classes(first, u, class_id, edges, edge_indices))
                {
                    kept_classes.push(members.clone());
                    continue;
                }

                let mut hashed: Vec<(u64, u32)> = members
                    .iter()
                    .map(|&v| (hash_edge_classes(v, class_id, edges, edge_indices), v))
                    .collect();
                hashed.sort_unstable_by_key(|&(h, _)| h);

                let mut sub_classes: Vec<Vec<u32>> = Vec::new();
                let mut i = 0;
                while i < hashed.len() {
                    let h = hashed[i].0;
                    let run_start = i;
                    while i < hashed.len() && hashed[i].0 == h {
                        i += 1;
                    }
                    let base_len = sub_classes.len();
                    for &(_, v) in &hashed[run_start..i] {
                        if let Some(group) = sub_classes[base_len..]
                            .iter_mut()
                            .find(|g| same_edge_classes(g[0], v, class_id, edges, edge_indices))
                        {
                            group.push(v);
                        } else {
                            sub_classes.push(vec![v]);
                        }
                    }
                }

                // Keep the largest sub-class on the existing class ID to minimize writes.
                let largest_idx = sub_classes
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, g)| g.len())
                    .map_or(0, |(idx, _)| idx);

                for (idx, group) in sub_classes.into_iter().enumerate() {
                    if idx != largest_idx {
                        let new_id = next_id.fetch_add(1, Ordering::Relaxed);
                        for &v in &group {
                            updates.push((v, new_id));
                        }
                    }
                    if group.len() >= 2 {
                        kept_classes.push(group);
                    }
                }
            }

            SplitResult {
                kept_classes,
                updates,
            }
        })
        .collect();

    let new_next_id = next_id.into_inner();
    let changed = new_next_id != *next_class_id;
    *next_class_id = new_next_id;

    if !changed {
        return false;
    }

    verbose_timing_phase!("Apply ICF round updates");
    active_classes.clear();
    for result in results {
        for (v, cid) in result.updates {
            class_id[v as usize] = cid;
        }
        active_classes.extend(result.kept_classes);
    }

    true
}

/// Array-based refinable partition from Valmari (2012), "Fast brief practical DFA minimization".
struct RefinablePartition {
    num_sets: usize,
    elems: Vec<u32>,
    loc: Vec<u32>,
    sidx: Vec<u32>,
    first: Vec<u32>,
    past: Vec<u32>,
    marked: Vec<u32>,
    touched: Vec<u32>,
}

impl RefinablePartition {
    fn from_groups(num_elems: usize, groups: &[Vec<u32>]) -> Self {
        let mut elems = Vec::with_capacity(num_elems);
        let mut loc = vec![0u32; num_elems];
        let mut sidx = vec![0u32; num_elems];
        let mut first = Vec::with_capacity(groups.len());
        let mut past = Vec::with_capacity(groups.len());

        for (set_id, group) in groups.iter().enumerate() {
            first.push(elems.len() as u32);
            for &e in group {
                loc[e as usize] = elems.len() as u32;
                sidx[e as usize] = set_id as u32;
                elems.push(e);
            }
            past.push(elems.len() as u32);
        }

        let num_sets = groups.len();
        Self {
            num_sets,
            elems,
            loc,
            sidx,
            first,
            past,
            marked: vec![0; num_sets],
            touched: Vec::new(),
        }
    }

    #[inline(always)]
    fn mark(&mut self, e: u32) {
        let s = self.sidx[e as usize] as usize;
        let l = self.loc[e as usize] as usize;
        let f = (self.first[s] + self.marked[s]) as usize;
        if l < f {
            return;
        }
        if l != f {
            let other = self.elems[f];
            self.elems[f] = e;
            self.elems[l] = other;
            self.loc[e as usize] = f as u32;
            self.loc[other as usize] = l as u32;
        }
        if self.marked[s] == 0 {
            self.touched.push(s as u32);
        }
        self.marked[s] += 1;
    }

    fn split(&mut self) {
        let touched_len = self.touched.len();
        for idx in 0..touched_len {
            let set = self.touched[idx] as usize;
            let marked_count = self.marked[set];
            self.marked[set] = 0;

            let first = self.first[set];
            let past = self.past[set];
            let size = past - first;
            if marked_count == 0 || marked_count == size {
                continue;
            }

            let split_point = first + marked_count;
            let new_set = self.num_sets as u32;
            self.num_sets += 1;

            // Keep the larger half in `set` and assign the smaller half to `new_set` so every
            // element moves into a new set at most log2(n) times.
            let (new_first, new_past) = if marked_count <= size - marked_count {
                self.first[set] = split_point;
                (first, split_point)
            } else {
                self.past[set] = split_point;
                (split_point, past)
            };

            self.first.push(new_first);
            self.past.push(new_past);
            self.marked.push(0);

            for pos in new_first..new_past {
                let elem = self.elems[pos as usize];
                self.sidx[elem as usize] = new_set;
            }
        }
        self.touched.clear();
    }
}

/// Refines the remaining active classes to their exact fixpoint in O(n + m log m) time using
/// Valmari's dual refinable partition algorithm.
fn refine_valmari(
    class_id: &mut [u32],
    active_classes: &[Vec<u32>],
    edges: &[u32],
    edge_indices: &[u32],
    next_class_id: &mut u32,
) {
    verbose_timing_phase!("Refine ICF Valmari");
    let mut global_to_local = vec![u32::MAX; class_id.len()];
    let mut local_to_global = Vec::new();
    let mut local_groups = Vec::with_capacity(active_classes.len());

    for members in active_classes {
        let mut group = Vec::with_capacity(members.len());
        for &v in members {
            let local_id = local_to_global.len() as u32;
            global_to_local[v as usize] = local_id;
            local_to_global.push(v);
            group.push(local_id);
        }
        local_groups.push(group);
    }

    let num_states = local_to_global.len();
    if num_states == 0 {
        return;
    }

    let mut blocks = RefinablePartition::from_groups(num_states, &local_groups);

    // Collect transitions out of active vertices. Edges targeting finalized (non-active) vertices
    // still participate in initial cord partitioning so vertices split in the last parallel round
    // still propagate into `blocks`, while only active targets need incoming edges for later
    // block splits.
    let mut tail: Vec<u32> = Vec::new();
    let mut head: Vec<u32> = Vec::new();
    let mut cord_keys: Vec<(u32, bool, u32, u32)> = Vec::new();

    for (local_u, &global_u) in local_to_global.iter().enumerate() {
        for (edge_pos, &global_v) in vertex_edges(global_u, edges, edge_indices)
            .iter()
            .enumerate()
        {
            let local_v = global_to_local[global_v as usize];
            let trans = tail.len() as u32;
            tail.push(local_u as u32);
            head.push(local_v);
            if local_v == u32::MAX {
                cord_keys.push((edge_pos as u32, false, class_id[global_v as usize], trans));
            } else {
                cord_keys.push((edge_pos as u32, true, blocks.sidx[local_v as usize], trans));
            }
        }
    }

    let num_edges = tail.len();
    if num_edges == 0 {
        return;
    }

    // Build incoming transition CSR indexed by active head state.
    let mut in_first = vec![0u32; num_states + 1];
    let mut active_edge_count = 0usize;
    for &target_state in &head {
        if target_state != u32::MAX {
            in_first[target_state as usize + 1] += 1;
            active_edge_count += 1;
        }
    }
    for idx in 1..=num_states {
        in_first[idx] += in_first[idx - 1];
    }
    let mut in_trans = vec![0u32; active_edge_count];
    let mut in_cursor = in_first[..num_states].to_vec();
    for (trans, &target_state) in head.iter().enumerate() {
        if target_state != u32::MAX {
            let pos = in_cursor[target_state as usize] as usize;
            in_trans[pos] = trans as u32;
            in_cursor[target_state as usize] += 1;
        }
    }

    // Partition transitions into initial cords by (edge_pos, target class).
    cord_keys
        .sort_unstable_by_key(|&(label, is_active, target_cls, _)| (label, is_active, target_cls));
    let mut cord_groups: Vec<Vec<u32>> = Vec::new();
    let mut key_idx = 0;
    while key_idx < cord_keys.len() {
        let key = (
            cord_keys[key_idx].0,
            cord_keys[key_idx].1,
            cord_keys[key_idx].2,
        );
        let mut group = Vec::new();
        while key_idx < cord_keys.len()
            && (
                cord_keys[key_idx].0,
                cord_keys[key_idx].1,
                cord_keys[key_idx].2,
            ) == key
        {
            group.push(cord_keys[key_idx].3);
            key_idx += 1;
        }
        cord_groups.push(group);
    }

    let mut cords = RefinablePartition::from_groups(num_edges, &cord_groups);
    let mut b_cursor = blocks.num_sets;
    let mut c_cursor = 0;

    while c_cursor < cords.num_sets {
        let cord = c_cursor;
        c_cursor += 1;
        for pos in cords.first[cord]..cords.past[cord] {
            let trans = cords.elems[pos as usize] as usize;
            blocks.mark(tail[trans]);
        }
        blocks.split();

        while b_cursor < blocks.num_sets {
            let block = b_cursor;
            b_cursor += 1;
            for pos in blocks.first[block]..blocks.past[block] {
                let state = blocks.elems[pos as usize] as usize;
                for edge_idx in in_first[state]..in_first[state + 1] {
                    cords.mark(in_trans[edge_idx as usize]);
                }
            }
            cords.split();
        }
    }

    // Write refined block IDs back into `class_id`. Initial block indices keep their existing ID,
    // while newly created blocks receive fresh IDs.
    let initial_num_blocks = active_classes.len();
    for block in initial_num_blocks..blocks.num_sets {
        let new_id = *next_class_id;
        *next_class_id += 1;
        for pos in blocks.first[block]..blocks.past[block] {
            let local_q = blocks.elems[pos as usize] as usize;
            class_id[local_to_global[local_q] as usize] = new_id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical_partition(class_id: &[u32]) -> Vec<Vec<u32>> {
        let mut by_class: hashbrown::HashMap<u32, Vec<u32>> = hashbrown::HashMap::new();
        for (v, &cid) in class_id.iter().enumerate() {
            by_class.entry(cid).or_default().push(v as u32);
        }
        let mut groups: Vec<Vec<u32>> = by_class
            .into_values()
            .map(|mut g| {
                g.sort_unstable();
                g
            })
            .collect();
        groups.sort();
        groups
    }

    #[test]
    fn valmari_fallback_handles_deep_chain() {
        // Two chains of length 1000 that differ only at the last vertex.
        let len = 1000usize;
        let n = len * 2;
        let mut class_id = vec![0u32; n];
        class_id[len - 1] = 1;
        class_id[n - 1] = 2;

        let mut edges = Vec::new();
        let mut edge_indices = Vec::with_capacity(n + 1);
        edge_indices.push(0);
        for i in 0..n {
            if i != len - 1 && i != n - 1 {
                edges.push((i + 1) as u32);
            }
            edge_indices.push(edges.len() as u32);
        }

        let mut active = vec![
            (0..len - 1)
                .chain(len..n - 1)
                .map(|i| i as u32)
                .collect::<Vec<_>>(),
        ];
        let mut next_id = 3;
        refine_partitions_with_limit(
            &mut class_id,
            &mut active,
            &edges,
            &edge_indices,
            &mut next_id,
            4,
        );

        // Every vertex in the two chains must end up in its own singleton class.
        let groups = canonical_partition(&class_id);
        assert_eq!(groups.len(), n);
    }

    #[test]
    fn parallel_and_valmari_agree_on_generated_graphs() {
        // Simple xorshift64 PRNG so the test is deterministic without extra dependencies.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next_u64 = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for case in 0..64 {
            let n = 12 + (case % 40);
            let num_initial_classes = 2 + (case % 4);
            let out_deg = 1 + (case % 3);

            let mut init_class = vec![0u32; n];
            let mut groups_by_cls = vec![Vec::new(); num_initial_classes];
            for (v, cid) in init_class.iter_mut().enumerate() {
                let c = (next_u64() as usize) % num_initial_classes;
                *cid = c as u32;
                groups_by_cls[c].push(v as u32);
            }

            let mut edges = Vec::with_capacity(n * out_deg);
            let mut edge_indices = Vec::with_capacity(n + 1);
            edge_indices.push(0);
            for _ in 0..n {
                for _ in 0..out_deg {
                    edges.push(((next_u64() as usize) % n) as u32);
                }
                edge_indices.push(edges.len() as u32);
            }

            let active_init: Vec<Vec<u32>> =
                groups_by_cls.into_iter().filter(|g| g.len() >= 2).collect();

            // Pure parallel refinement (high round limit).
            let mut class_par = init_class.clone();
            let mut active_par = active_init.clone();
            let mut next_par = num_initial_classes as u32;
            refine_partitions_with_limit(
                &mut class_par,
                &mut active_par,
                &edges,
                &edge_indices,
                &mut next_par,
                n + 1,
            );

            // Hybrid hitting Valmari immediately after 1 parallel round.
            let mut class_val = init_class.clone();
            let mut active_val = active_init.clone();
            let mut next_val = num_initial_classes as u32;
            refine_partitions_with_limit(
                &mut class_val,
                &mut active_val,
                &edges,
                &edge_indices,
                &mut next_val,
                1,
            );

            assert_eq!(
                canonical_partition(&class_par),
                canonical_partition(&class_val),
                "Mismatch on generated graph case {case}"
            );
        }
    }
}
