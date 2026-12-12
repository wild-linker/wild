use crate::alignment::Alignment;
use crate::args::elf::IcfMode;
use crate::elf;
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
use crate::value_flags::ValueFlags;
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
enum RelocTarget {
    None(i64),
    FixedSymbol(SymbolId, i64),
    MergedString(OutputSectionId, u32, i64),
    FixedSection(InputSectionId, i64),
    /// A section that might itself be folded. Which section it is gets compared by refinement.
    Eligible(i64),
}

type CieKey<'data> = (
    &'data [u8],
    SmallVec<[(u32, object::elf::RelocationType, Option<SymbolId>, i64); 1]>,
);

/// Two sections are identical if they have the same sequence of parts and the eligible sections
/// that they refer to are identical.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum KeyPart<'data> {
    Header {
        output_section_id: OutputSectionId,
        sh_type: linker_utils::elf::SectionType,
        sh_flags: u64,
    },
    Bytes(&'data [u8]),
    Fde {
        cie_id: u32,
        pc_begin_offset: u64,
        num_relocations: usize,
    },
    Relocation {
        offset: u64,
        r_type: object::elf::RelocationType,
        target: RelocTarget,
    },
}

struct CandidateClass {
    members: Vec<u32>,

    /// The eligible sections that each member refers to, one member after another. Every member
    /// refers to the same number of sections.
    edges: Vec<u32>,
}

struct InitialPartition {
    class_id: Vec<u32>,
    candidates: Vec<u32>,
    active_classes: Vec<Vec<u32>>,
    edges: Vec<u32>,
    edge_indices: Vec<u32>,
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

    /// Returns what a relocation refers to and, if that's an eligible section, which one.
    fn classify_target(
        &self,
        src_obj: &ObjectLayoutState<'data, Elf<C>>,
        symbol: Option<object::SymbolIndex>,
        addend: i64,
    ) -> Result<(RelocTarget, Option<u32>)> {
        let Some(sym_index) = symbol else {
            return Ok((RelocTarget::None(addend), None));
        };

        let local_sym_id = src_obj.symbol_id_range.input_to_id(sym_index);
        let def_sym_id = self.symbol_db.definition(local_sym_id);
        let mut flags = self.per_symbol_flags.flags_for_symbol(def_sym_id);
        flags.merge(self.per_symbol_flags.flags_for_symbol(local_sym_id));

        // Interposable symbols may be preempted at runtime, so references to distinct
        // interposable symbols must remain distinct. A size relocation resolves to the size of its
        // symbol, so symbols that have one must remain distinct too.
        if flags.is_interposable()
            || flags.is_dynamic()
            || flags.is_ifunc()
            || flags.is_absolute()
            || flags.contains(ValueFlags::SYMBOL_SIZE)
        {
            return Ok((RelocTarget::FixedSymbol(def_sym_id, addend), None));
        }

        let target_file_id = self.symbol_db.file_id_for_symbol(def_sym_id);
        let FileLayoutState::Object(target_obj) =
            &self.groups[target_file_id.group()].files[target_file_id.file()]
        else {
            return Ok((RelocTarget::FixedSymbol(def_sym_id, addend), None));
        };

        let target_local_idx = target_obj.symbol_id_range.id_to_input(def_sym_id);
        let target_sym = target_obj.object.symbol(target_local_idx)?;
        let Some(target_sec_idx) = target_obj
            .object
            .symbol_section(target_sym, target_local_idx)?
        else {
            return Ok((RelocTarget::FixedSymbol(def_sym_id, addend), None));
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
            return Ok((
                RelocTarget::MergedString(out_sec, bucket_off, residual),
                None,
            ));
        }

        let sym_offset = target_obj
            .object
            .symbol_offset_in_section(target_sym, target_sec_idx)?;
        let offset_plus_addend = (sym_offset as i64).wrapping_add(addend);
        let target_sec_id = target_obj.section_id_range.input_to_id(target_sec_idx);
        let target_icf_idx = self.section_id_to_icf_idx[target_sec_id.as_usize()];
        if target_icf_idx == NOT_ELIGIBLE {
            Ok((
                RelocTarget::FixedSection(target_sec_id, offset_plus_addend),
                None,
            ))
        } else {
            Ok((
                RelocTarget::Eligible(offset_plus_addend),
                Some(target_icf_idx),
            ))
        }
    }

    /// Calls `visit` with each part of the key of a section, together with the eligible section
    /// that the part refers to, if any. Stops and returns false if `visit` returns false.
    fn visit_key(
        &self,
        icf_idx: usize,
        mut visit: impl FnMut(KeyPart<'data>, Option<u32>) -> bool,
    ) -> Result<bool> {
        let sec = self.sections[icf_idx];
        let obj = self.object(sec.file_id);
        let sec_idx: object::SectionIndex = sec.section_index.into();
        let header = obj.object.section(sec_idx)?;

        let header_part = KeyPart::Header {
            output_section_id: sec.output_section_id,
            sh_type: header.sh_type(LittleEndian),
            sh_flags: header.sh_flags(LittleEndian).0 & !object::elf::SHF_GROUP.0,
        };
        if !visit(header_part, None)
            || !visit(KeyPart::Bytes(obj.object.raw_section_data(header)?), None)
        {
            return Ok(false);
        }

        let cie_ids = &self.cie_icf_ids[sec.file_id.group()][sec.file_id.file()];
        for &fde_idx in &self.fdes_by_section[icf_idx] {
            let fde = &obj.format_specific.icf_fdes[fde_idx as usize];
            let fde_part = KeyPart::Fde {
                cie_id: cie_ids[fde.cie_index as usize],
                pc_begin_offset: fde.pc_begin_offset,
                num_relocations: fde.relocations.len(),
            };
            if !visit(fde_part, None) || !visit(KeyPart::Bytes(fde.bytes_after_header), None) {
                return Ok(false);
            }
            for rel in &fde.relocations {
                let (target, eligible) = self.classify_target(obj, rel.symbol, rel.addend)?;
                let part = KeyPart::Relocation {
                    offset: rel.offset_in_entry.into(),
                    r_type: rel.r_type,
                    target,
                };
                if !visit(part, eligible) {
                    return Ok(false);
                }
            }
        }

        let mut keep_going = true;
        obj.relocations(sec_idx)?.for_each(|rel| {
            if keep_going {
                let (target, eligible) = self.classify_target(obj, rel.symbol(), rel.addend())?;
                let part = KeyPart::Relocation {
                    offset: rel.offset(),
                    r_type: rel.raw_type(),
                    target,
                };
                keep_going = visit(part, eligible);
            }
            Ok(RelocationModifier::Normal)
        })?;

        Ok(keep_going)
    }

    fn hash_section(&self, icf_idx: usize) -> Result<u64> {
        let mut hasher = foldhash::fast::FixedState::default().build_hasher();
        self.visit_key(icf_idx, |part, _| {
            part.hash(&mut hasher);
            true
        })?;
        Ok(hasher.finish())
    }

    /// Returns the key of a section and the eligible sections that it refers to.
    fn section_key(&self, icf_idx: usize) -> Result<(Vec<KeyPart<'data>>, Vec<u32>)> {
        let mut key = Vec::new();
        let mut edges = Vec::new();
        self.visit_key(icf_idx, |part, eligible| {
            key.push(part);
            edges.extend(eligible);
            true
        })?;
        Ok((key, edges))
    }

    /// On a match, `edges` is set to the eligible sections that the section refers to.
    fn has_key(
        &self,
        icf_idx: usize,
        key: &[KeyPart<'data>],
        edges: &mut Vec<u32>,
    ) -> Result<bool> {
        edges.clear();
        let mut expected = key.iter();
        let matched = self.visit_key(icf_idx, |part, eligible| {
            edges.extend(eligible);
            expected.next() == Some(&part)
        })?;
        Ok(matched && expected.next().is_none())
    }

    fn verify_hash_run(&self, run: &[(u64, u32)]) -> Result<Vec<CandidateClass>> {
        let mut classes: SmallVec<[(Vec<KeyPart<'data>>, CandidateClass); 1]> = SmallVec::new();
        let mut scratch = Vec::new();

        'sections: for &(_, idx) in run {
            for (key, class) in &mut classes {
                if self.has_key(idx as usize, key, &mut scratch)? {
                    class.members.push(idx);
                    class.edges.extend_from_slice(&scratch);
                    continue 'sections;
                }
            }
            let (key, edges) = self.section_key(idx as usize)?;
            classes.push((
                key,
                CandidateClass {
                    members: vec![idx],
                    edges,
                },
            ));
        }

        Ok(classes
            .into_iter()
            .map(|(_, class)| class)
            .filter(|class| class.members.len() >= 2)
            .collect())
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
    let GatheredSections {
        sections,
        section_id_to_icf_idx,
        fdes_by_section,
    } = gather_eligible_sections(groups, symbol_db, output_sections)?;

    if sections.len() < 2 {
        return Ok(false);
    }

    let InitialPartition {
        mut class_id,
        candidates,
        active_classes,
        edges,
        edge_indices,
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

    if candidates.is_empty() {
        return Ok(false);
    }

    if !active_classes.is_empty() {
        verbose_timing_phase!("Refine ICF partitions");
        refine_partitions(&mut class_id, active_classes, &edges, &edge_indices);
    }

    // Only a section that started out in a class with another section can still be in one.
    let final_classes: Vec<Vec<u32>> = {
        verbose_timing_phase!("Group final ICF classes");
        let mut by_class: Vec<(u32, u32)> = candidates
            .iter()
            .map(|&v| (class_id[v as usize], v))
            .collect();
        by_class.sort_unstable();
        let mut classes: Vec<Vec<u32>> = by_class
            .chunk_by(|a, b| a.0 == b.0)
            .filter(|class| class.len() >= 2)
            .map(|class| class.iter().map(|&(_, v)| v).collect())
            .collect();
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
        thunk_layout_builder,
        &sections,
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

    let mut hashes: Vec<(u64, u32)> = {
        verbose_timing_phase!("Hash ICF sections");
        (0..n as u32)
            .into_par_iter()
            .map(|idx| Ok((ctx.hash_section(idx as usize)?, idx)))
            .collect::<Result<_>>()?
    };
    hashes.par_sort_unstable();

    let classes: Vec<Vec<CandidateClass>> = {
        verbose_timing_phase!("Verify ICF hash matches");
        hashes
            .par_chunk_by(|a, b| a.0 == b.0)
            .filter(|run| run.len() >= 2)
            .map(|run| ctx.verify_hash_run(run))
            .collect::<Result<_>>()?
    };

    verbose_timing_phase!("Assign initial ICF class IDs");

    let mut class_id: Vec<u32> = (0..n as u32).collect();
    let mut edge_indices = vec![0u32; n + 1];
    for class in classes.iter().flatten() {
        let degree = (class.edges.len() / class.members.len()) as u32;
        for &v in &class.members {
            class_id[v as usize] = class.members[0];
            edge_indices[v as usize + 1] = degree;
        }
    }
    for i in 1..=n {
        edge_indices[i] += edge_indices[i - 1];
    }

    let mut edges = vec![0u32; edge_indices[n] as usize];
    let mut candidates = Vec::new();
    let mut active_classes = Vec::new();
    for class in classes.into_iter().flatten() {
        candidates.extend_from_slice(&class.members);
        if class.edges.is_empty() {
            continue;
        }
        let degree = class.edges.len() / class.members.len();
        for (&v, targets) in class.members.iter().zip(class.edges.chunks_exact(degree)) {
            let start = edge_indices[v as usize] as usize;
            edges[start..start + degree].copy_from_slice(targets);
        }
        active_classes.push(class.members);
    }

    Ok(InitialPartition {
        class_id,
        candidates,
        active_classes,
        edges,
        edge_indices,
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

/// Marks all but the first section of each class as folded into the first. Space for sections and
/// for their exception frames hasn't been allocated yet, that's done by `finalise_sizes` based on
/// which sections are still loaded, so with the exception of dynamic relocations, there's nothing
/// that needs to be undone here.
fn apply_folding<'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    groups: &mut [GroupState<'data, Elf<C>>],
    symbol_db: &mut SymbolDb<'data, Elf<C>>,
    per_symbol_flags: &PerSymbolFlags,
    thunk_layout_builder: Option<&ThunkLayoutBuilder>,
    sections: &[EligibleSection],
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
                symbol_db.section_part_ids[leader.input_section_id.as_usize()] = leader
                    .output_section_id
                    .regular_part_id::<Elf<C>>(max_align);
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
                let SectionSlot::Loaded(_) = obj.sections[sec_idx.0] else {
                    unreachable!();
                };
                let part_id = section_part_ids[sec_info.input_section_id.as_usize()];

                // Dynamic relocations are still allocated when the section is loaded, so we need
                // to undo those allocations.
                undo_section_dynamic_relocations::<C, A>(
                    obj,
                    &mut group.common,
                    sec_idx,
                    part_id,
                    sym_db_ref,
                    per_symbol_flags,
                )?;

                // With --emit-relocs, drop the relocation section that goes with this section.
                if sym_db_ref.args.emit_relocs
                    && let Some(rela_sec_idx) =
                        Elf::<C>::relocation_section(&obj.relocations, sec_idx)
                    && let SectionSlot::Loaded(_) = obj.sections[rela_sec_idx.0]
                {
                    obj.sections[rela_sec_idx.0] = SectionSlot::Discard;
                }

                obj.erratum_sections.remove(&sec_idx.0);
                obj.format_specific
                    .erratum_sections
                    .remove(&sec_info.section_index);

                if let Some(tb) = thunk_layout_builder
                    && part_id != tb.primary_function_part_id()
                    && leader_part_id == tb.primary_function_part_id()
                {
                    // A non-primary section was folded into a primary-part leader, so ensure its
                    // canonical symbols are tracked if referenced from non-primary code.
                    for (local_sym_idx, sym) in obj.object.enumerate_symbols() {
                        let sym_id = obj.symbol_id_range.input_to_id(local_sym_idx);
                        if sym_db_ref.is_canonical(sym_id)
                            && obj.object.symbol_section(sym, local_sym_idx)? == Some(sec_idx)
                        {
                            tb.add_non_primary_referenced_symbol(sym_id);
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
fn refine_partitions(
    class_id: &mut [u32],
    mut active_classes: Vec<Vec<u32>>,
    edges: &[u32],
    edge_indices: &[u32],
) {
    // Initial class IDs are vertex indices, so new classes take IDs from the vertex count upwards.
    let mut next_class_id = class_id.len() as u32;

    while !active_classes.is_empty() {
        let changed = refine_parallel_round(
            class_id,
            &mut active_classes,
            edges,
            edge_indices,
            &mut next_class_id,
        );
        if !changed {
            break;
        }
    }
}

fn edge_classes(
    v: u32,
    class_id: &[u32],
    edges: &[u32],
    edge_indices: &[u32],
) -> impl Iterator<Item = u32> {
    let start = edge_indices[v as usize] as usize;
    let end = edge_indices[v as usize + 1] as usize;
    edges[start..end]
        .iter()
        .map(|&target| class_id[target as usize])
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
    let classes_of = |v| edge_classes(v, class_id, edges, edge_indices);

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
                let first = members[0];
                if members[1..]
                    .iter()
                    .all(|&v| classes_of(v).eq(classes_of(first)))
                {
                    kept_classes.push(members.clone());
                    continue;
                }

                let mut sorted = members.clone();
                sorted.sort_unstable_by(|&a, &b| classes_of(a).cmp(classes_of(b)));
                let sub_classes: Vec<&[u32]> = sorted
                    .chunk_by(|&a, &b| classes_of(a).eq(classes_of(b)))
                    .collect();

                // Keep the largest sub-class on the existing class ID to minimize writes.
                let largest = (0..sub_classes.len()).max_by_key(|&i| sub_classes[i].len());

                for (i, sub_class) in sub_classes.into_iter().enumerate() {
                    if Some(i) != largest {
                        let new_id = next_id.fetch_add(1, Ordering::Relaxed);
                        updates.extend(sub_class.iter().map(|&v| (v, new_id)));
                    }
                    if sub_class.len() >= 2 {
                        kept_classes.push(sub_class.to_vec());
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
