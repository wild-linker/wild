use crate::alignment::Alignment;
use crate::args::elf::IcfMode;
use crate::elf::CieKey;
use crate::elf::EhFrameEntries;
use crate::elf::Elf;
use crate::elf::ElfClass;
use crate::elf::ExceptionFrames;
use crate::elf::FDE_PC_BEGIN_OFFSET;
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
use crate::platform::Arch;
use crate::platform::FrameIndex;
use crate::platform::ObjectFile as _;
use crate::platform::Platform as _;
use crate::platform::Relocation;
use crate::platform::RelocationSequence as _;
use crate::platform::SectionHeader as _;
use crate::platform::Symbol as _;
use crate::resolution::IcfLeader;
use crate::resolution::SectionSlot;
use crate::string_merging;
use crate::string_merging::BucketOffset;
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
use linker_utils::elf::RelocationKind;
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
use std::cmp::Reverse;
use std::hash::BuildHasher as _;
use std::hash::Hash as _;
use std::hash::Hasher as _;
use std::io::BufWriter;
use std::io::Write as _;
use std::mem::take;
use std::sync::atomic::AtomicU8;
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
    last_frame: Option<FrameIndex>,

    // A hash of the size and the first bytes of the section, which identical sections agree on.
    sample_hash: u64,
}

const SAMPLE_SIZE: usize = 128;

/// Records which hashes were inserted more than once. A hash that was inserted once might be
/// reported as repeated, but never the other way around.
struct RepeatFilter {
    // Two bits per slot.
    slots: Vec<AtomicU8>,
    mask: usize,
}

impl RepeatFilter {
    const SEEN: u8 = 1;
    const REPEATED: u8 = 2;

    fn new(hashes: impl IndexedParallelIterator<Item = u64>) -> Self {
        let num_slots = (hashes.len() * 16).next_power_of_two().max(4);
        let filter = Self {
            slots: (0..num_slots / 4).map(|_| AtomicU8::new(0)).collect(),
            mask: num_slots - 1,
        };
        hashes.for_each(|hash| {
            let (slots, shift) = filter.slot(hash);
            if slots.load(Ordering::Relaxed) & (Self::REPEATED << shift) == 0
                && slots.fetch_or(Self::SEEN << shift, Ordering::Relaxed) & (Self::SEEN << shift)
                    != 0
            {
                slots.fetch_or(Self::REPEATED << shift, Ordering::Relaxed);
            }
        });
        filter
    }

    fn slot(&self, hash: u64) -> (&AtomicU8, u32) {
        let slot = hash as usize & self.mask;
        (&self.slots[slot / 4], (slot % 4 * 2) as u32)
    }

    fn is_repeated(&self, hash: u64) -> bool {
        let (slots, shift) = self.slot(hash);
        slots.load(Ordering::Relaxed) & (Self::REPEATED << shift) != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RelocTarget {
    None,
    Symbol(SymbolId),
    MergedString(OutputSectionId, BucketOffset),
    Section(InputSectionId),
    /// A section that might itself be folded. Which section it is gets compared by refinement.
    Eligible,
}

/// Two sections are identical if they have the same sequence of parts and the eligible sections
/// that they refer to are identical.
#[derive(PartialEq, Eq, Hash)]
enum KeyPart<'data> {
    Header {
        output_section_id: OutputSectionId,
        sh_type: linker_utils::elf::SectionType,
        sh_flags: u64,
    },
    Bytes(&'data [u8]),
    Cie(CieKey<'data>),
    /// The offset in the section that an FDE starts at.
    PcBegin(i64),
    Relocation {
        offset: u64,
        r_type: object::elf::RelocationType,
        target: RelocTarget,
        addend: i64,
        indirect_addend: i64,
    },
}

/// Other kinds add the addend to something that belongs to the symbol, e.g. its GOT entry.
fn addend_applies_to_symbol(kind: RelocationKind) -> bool {
    matches!(
        kind,
        RelocationKind::Absolute
            | RelocationKind::AbsoluteSet
            | RelocationKind::AbsoluteSetWord6
            | RelocationKind::AbsoluteAddition
            | RelocationKind::AbsoluteAdditionWord6
            | RelocationKind::AbsoluteSubtraction
            | RelocationKind::AbsoluteSubtractionWord6
            | RelocationKind::AbsoluteLowPart
            | RelocationKind::PairSubtractionULEB128RiscV
            | RelocationKind::PairSubtractionULEB128LoongArch
            | RelocationKind::Relative
            | RelocationKind::RelativeLoongArchHigh
            | RelocationKind::RelativeRiscVLow12
            | RelocationKind::SymRelGotBase
            | RelocationKind::DtpOff
            | RelocationKind::TpOff
            | RelocationKind::TpOffNeg
    )
}

/// Sections that are identical as far as we know.
struct Class {
    members: Vec<u32>,

    /// The eligible sections that each member refers to, one member after another. Every member
    /// refers to the same number of sections.
    edges: Vec<u32>,
}

impl Class {
    /// Splits the class so that members stay together only if the sections that they refer to are
    /// in the same classes.
    fn split(self, class_ids: &[u32]) -> Vec<Class> {
        let degree = self.edges.len() / self.members.len();
        let edges = |i: usize| &self.edges[i * degree..(i + 1) * degree];
        let targets = |i: usize| edges(i).iter().map(|&target| class_ids[target as usize]);

        if (1..self.members.len()).all(|i| targets(i).eq(targets(0))) {
            return vec![self];
        }

        let mut order: Vec<usize> = (0..self.members.len()).collect();
        order.sort_by(|&a, &b| targets(a).cmp(targets(b)));
        order
            .chunk_by(|&a, &b| targets(a).eq(targets(b)))
            .map(|part| Class {
                members: part.iter().map(|&i| self.members[i]).collect(),
                edges: part.iter().flat_map(|&i| edges(i)).copied().collect(),
            })
            .collect()
    }
}

struct IcfContext<'a, 'data, C: ElfClass> {
    groups: &'a [GroupState<'data, Elf<C>>],
    symbol_db: &'a SymbolDb<'data, Elf<C>>,
    per_symbol_flags: &'a PerSymbolFlags,
    merged_strings: &'a OutputSectionMap<MergedStringsSection<'data>>,
    sections: &'a [EligibleSection],

    /// Indexes into `sections`, or `NOT_ELIGIBLE`. Indexed by `InputSectionId`.
    section_id_to_icf_idx: Vec<AtomicU32>,
}

impl<'data, C: ElfClass> IcfContext<'_, 'data, C> {
    /// Returns what a relocation refers to and the addend relative to that.
    fn classify_target(
        &self,
        src_obj: &ObjectLayoutState<'data, Elf<C>>,
        symbol: Option<object::SymbolIndex>,
        addend: i64,
    ) -> Result<(RelocTarget, i64)> {
        let Some(sym_index) = symbol else {
            return Ok((RelocTarget::None, addend));
        };

        let local_sym_id = src_obj.symbol_id_range.input_to_id(sym_index);
        let def_sym_id = self.symbol_db.definition(local_sym_id);
        let by_symbol = (RelocTarget::Symbol(def_sym_id), addend);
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
            return Ok(by_symbol);
        }

        let file_id = self.symbol_db.file_id_for_symbol(def_sym_id);
        let FileLayoutState::Object(obj) = &self.groups[file_id.group()].files[file_id.file()]
        else {
            return Ok(by_symbol);
        };

        let symbol_index = obj.symbol_id_range.id_to_input(def_sym_id);
        let symbol = obj.object.symbol(symbol_index)?;
        let Some(section_index) = obj.object.symbol_section(symbol, symbol_index)? else {
            return Ok(by_symbol);
        };

        if let SectionSlot::MergeStrings(merge_slot) = &obj.sections[section_index.0]
            && let Ok((section_id, string_offset, addend)) =
                string_merging::find_merged_string::<Elf<C>>(
                    symbol,
                    section_index,
                    *merge_slot,
                    addend,
                    obj.object,
                    &self.symbol_db.section_part_ids,
                    obj.section_id_range,
                    self.merged_strings,
                )
        {
            return Ok((RelocTarget::MergedString(section_id, string_offset), addend));
        }

        let offset = obj.object.symbol_offset_in_section(symbol, section_index)?;
        Ok((
            RelocTarget::Section(obj.section_id_range.input_to_id(section_index)),
            (offset as i64).wrapping_add(addend),
        ))
    }

    /// Calls `visit` with each part of the key of a section, together with the eligible section
    /// that the part refers to, if any.
    fn visit_key<A: Arch<Platform = Elf<C>>>(
        &self,
        section: &EligibleSection,
        visit: &mut impl FnMut(KeyPart<'data>, Option<u32>),
    ) -> Result {
        let obj = object(self.groups, section.file_id);
        let section_index = section.section_index.into();
        let header = obj.object.section(section_index)?;

        visit(
            KeyPart::Header {
                output_section_id: section.output_section_id,
                sh_type: header.sh_type(LittleEndian),
                sh_flags: header.sh_flags(LittleEndian).0 & !object::elf::SHF_GROUP.0,
            },
            None,
        );
        let section_data = obj.object.raw_section_data(header)?;
        visit(KeyPart::Bytes(section_data), None);

        obj.relocations(section_index)?
            .for_each::<A>(section_data, |rel| {
                self.visit_relocation::<A>(obj, &rel, section_data, 0, visit)?;
                Ok(RelocationModifier::Normal)
            })?;

        match &obj.format_specific.exception_frames {
            ExceptionFrames::Rela(entries) => {
                self.visit_frames::<A, _>(obj, entries, section.last_frame, visit)
            }
            ExceptionFrames::Rel(entries) => {
                self.visit_frames::<A, _>(obj, entries, section.last_frame, visit)
            }
            ExceptionFrames::Crel(entries) => {
                self.visit_frames::<A, _>(obj, entries, section.last_frame, visit)
            }
        }
    }

    fn visit_frames<A: Arch<Platform = Elf<C>>, R: Relocation<Platform = Elf<C>>>(
        &self,
        obj: &ObjectLayoutState<'data, Elf<C>>,
        entries: &EhFrameEntries<'data, R>,
        last_frame: Option<FrameIndex>,
        visit: &mut impl FnMut(KeyPart<'data>, Option<u32>),
    ) -> Result {
        let mut next_frame = last_frame;
        while let Some(frame_index) = next_frame {
            let frame = &entries.frames[frame_index.as_usize()];
            next_frame = frame.previous_frame_for_section;

            let mut relocations = frame.relocations.rel_iter();
            let Some(pc_begin) = relocations.next() else {
                continue;
            };
            let pc_begin_symbol = pc_begin
                .symbol()
                .map(|index| obj.object.symbol(index))
                .transpose()?
                .map_or(0, |symbol| symbol.value());
            let pc_begin_pos = pc_begin.offset() as usize;
            let frame_start = pc_begin_pos - FDE_PC_BEGIN_OFFSET;
            let eh_frame = obj
                .object
                .raw_section_data(obj.object.section(frame.eh_frame_section_index.into())?)?;

            let cie = &entries.cies[frame.cie_index as usize];
            visit(
                KeyPart::Cie(cie.key::<C, A>(obj.symbol_id_range, self.symbol_db)),
                None,
            );
            visit(
                KeyPart::Bytes(&eh_frame[pc_begin_pos..frame_start + frame.frame_size as usize]),
                None,
            );
            visit(
                KeyPart::PcBegin(
                    (pc_begin_symbol as i64).wrapping_add(pc_begin.addend::<A>(eh_frame)?),
                ),
                None,
            );
            for rel in relocations {
                self.visit_relocation::<A>(obj, &rel, eh_frame, frame_start as u64, visit)?;
            }
        }

        Ok(())
    }

    fn visit_relocation<A: Arch<Platform = Elf<C>>>(
        &self,
        obj: &ObjectLayoutState<'data, Elf<C>>,
        rel: &impl Relocation<Platform = Elf<C>>,
        section_data: &[u8],
        base_offset: u64,
        visit: &mut impl FnMut(KeyPart<'data>, Option<u32>),
    ) -> Result {
        let (direct_addend, indirect_addend) =
            if addend_applies_to_symbol(A::relocation_from_raw(rel.raw_type())?.kind) {
                (rel.addend::<A>(section_data)?, 0)
            } else {
                (0, rel.addend::<A>(section_data)?)
            };
        let (mut target, addend) = self.classify_target(obj, rel.symbol(), direct_addend)?;
        let mut edge = None;
        if let RelocTarget::Section(section_id) = target {
            let icf_idx = self.section_id_to_icf_idx[section_id.as_usize()].load(Ordering::Relaxed);
            if icf_idx != NOT_ELIGIBLE {
                target = RelocTarget::Eligible;
                edge = Some(icf_idx);
            }
        }
        visit(
            KeyPart::Relocation {
                offset: rel.offset() - base_offset,
                r_type: rel.raw_type(),
                target,
                addend,
                indirect_addend,
            },
            edge,
        );
        Ok(())
    }

    /// Returns the sections that have the same key as another section, grouped by key.
    fn initial_classes<A: Arch<Platform = Elf<C>>>(&self) -> Result<Vec<Class>> {
        let mut hashes: Vec<(u64, u32)> = {
            verbose_timing_phase!("Hash ICF sections");

            // Building the key is expensive, so skip sections that can't match any other.
            let filter = RepeatFilter::new(self.sections.par_iter().map(|s| s.sample_hash));
            self.sections
                .par_iter()
                .enumerate()
                .filter(|(_, section)| filter.is_repeated(section.sample_hash))
                .map(|(icf_idx, section)| {
                    let mut hasher = foldhash::fast::FixedState::default().build_hasher();
                    self.visit_key::<A>(section, &mut |part, _| part.hash(&mut hasher))?;
                    Ok((hasher.finish(), icf_idx as u32))
                })
                .collect::<Result<_>>()?
        };
        hashes.par_sort_unstable();

        verbose_timing_phase!("Verify ICF hash matches");
        let classes: Vec<Vec<Class>> = hashes
            .par_chunk_by(|a, b| a.0 == b.0)
            .filter(|run| run.len() >= 2)
            .map(|run| self.group_by_key::<A>(run))
            .collect::<Result<_>>()?;
        Ok(classes.into_iter().flatten().collect())
    }

    fn group_by_key<A: Arch<Platform = Elf<C>>>(&self, run: &[(u64, u32)]) -> Result<Vec<Class>> {
        let mut classes: Vec<(Vec<KeyPart>, Class)> = Vec::new();

        // Most sections match an existing class, so reuse these rather than reallocating them.
        let mut key = Vec::new();
        let mut edges = Vec::new();

        for &(_, icf_idx) in run {
            key.clear();
            edges.clear();
            self.visit_key::<A>(&self.sections[icf_idx as usize], &mut |part, edge| {
                key.push(part);
                edges.extend(edge);
            })?;

            if let Some((_, class)) = classes.iter_mut().find(|(other, _)| *other == key) {
                class.members.push(icf_idx);
                class.edges.append(&mut edges);
            } else {
                let class = Class {
                    members: vec![icf_idx],
                    edges: take(&mut edges),
                };
                classes.push((take(&mut key), class));
            }
        }

        Ok(classes
            .into_iter()
            .map(|(_, class)| class)
            .filter(|class| class.members.len() >= 2)
            .collect())
    }
}

fn object<'a, 'data, C: ElfClass>(
    groups: &'a [GroupState<'data, Elf<C>>],
    file_id: FileId,
) -> &'a ObjectLayoutState<'data, Elf<C>> {
    match &groups[file_id.group()].files[file_id.file()] {
        FileLayoutState::Object(obj) => obj,
        _ => unreachable!("ICF section must belong to an Object file"),
    }
}

pub(crate) fn icf_sections_elf<'data, C: ElfClass, A: Arch<Platform = Elf<C>>>(
    groups: &mut [GroupState<'data, Elf<C>>],
    symbol_db: &SymbolDb<'data, Elf<C>>,
    per_symbol_flags: &PerSymbolFlags,
    output_sections: &OutputSections<'data, Elf<C>>,
    merged_strings: &OutputSectionMap<MergedStringsSection<'data>>,
    thunk_layout_builder: Option<&ThunkLayoutBuilder>,
) -> Result<bool> {
    if symbol_db.args.icf == IcfMode::None || symbol_db.args.should_output_partial_object {
        return Ok(false);
    }

    timing_phase!("Identical code folding");

    let sections = gather_eligible_sections(groups, symbol_db, output_sections)?;

    let section_id_to_icf_idx = index_by_section_id(&sections, symbol_db.section_part_ids.len());

    let classes = IcfContext {
        groups,
        symbol_db,
        per_symbol_flags,
        merged_strings,
        sections: &sections,
        section_id_to_icf_idx,
    }
    .initial_classes::<A>()?;

    let mut classes: Vec<Vec<u32>> = refine_classes(classes, sections.len())
        .into_iter()
        .map(|class| {
            // Sections get folded into the first one, so it needs the largest alignment.
            let mut members = class.members;
            members.sort_by_key(|&member| Reverse(sections[member as usize].alignment));
            members
        })
        .collect();

    if classes.is_empty() {
        return Ok(false);
    }
    classes.sort_unstable_by_key(|members| members[0]);

    if symbol_db.args.print_icf_sections {
        print_icf_sections(groups, &sections, &classes)?;
    }

    apply_folding::<C, A>(groups, symbol_db, thunk_layout_builder, &sections, &classes)?;

    Ok(true)
}

/// Splits classes until members of the same class only refer to members of the same classes.
fn refine_classes(mut classes: Vec<Class>, num_sections: usize) -> Vec<Class> {
    verbose_timing_phase!("Refine ICF classes");

    // A class is identified by its first member.
    let mut class_ids: Vec<u32> = (0..num_sections as u32).collect();

    loop {
        for class in &classes {
            for &member in &class.members {
                class_ids[member as usize] = class.members[0];
            }
        }
        classes.retain(|class| class.members.len() >= 2);

        let num_classes = classes.len();
        classes = classes
            .into_par_iter()
            .flat_map_iter(|class| class.split(&class_ids))
            .collect();

        if classes.len() == num_classes {
            return classes;
        }
    }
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
    if !header.is_alloc() || header.is_writable() || header.is_no_bits() || header.is_tls() {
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

fn gather_eligible_sections<'data, C: ElfClass>(
    groups: &[GroupState<'data, Elf<C>>],
    symbol_db: &SymbolDb<'data, Elf<C>>,
    output_sections: &OutputSections<'data, Elf<C>>,
) -> Result<Vec<EligibleSection>> {
    verbose_timing_phase!("Gather ICF sections");

    let by_group: Vec<Vec<EligibleSection>> = groups
        .par_iter()
        .map(|group| {
            let mut out = Vec::new();
            for file in &group.files {
                let FileLayoutState::Object(obj) = file else {
                    continue;
                };
                let last_frames = match &obj.format_specific.exception_frames {
                    ExceptionFrames::Rela(entries) => last_frame_by_section(entries),
                    ExceptionFrames::Rel(entries) => last_frame_by_section(entries),
                    ExceptionFrames::Crel(entries) => last_frame_by_section(entries),
                };

                for (idx, slot) in obj.sections.iter().enumerate() {
                    let section_index = object::SectionIndex(idx);
                    if !is_eligible_section(obj, section_index, slot)? {
                        continue;
                    }
                    let input_section_id = obj.section_id_range.input_to_id(section_index);
                    let part_id = symbol_db.section_part_ids[input_section_id.as_usize()];
                    let data = obj
                        .object
                        .raw_section_data(obj.object.section(section_index)?)?;
                    let sample = &data[..data.len().min(SAMPLE_SIZE)];
                    let section_index = section_index.into();
                    out.push(EligibleSection {
                        file_id: obj.file_id,
                        section_index,
                        input_section_id,
                        output_section_id: part_id.output_section_id::<Elf<C>>(),
                        alignment: part_id.alignment(output_sections),
                        last_frame: last_frames.get(&section_index).copied(),
                        sample_hash: foldhash::fast::FixedState::default()
                            .hash_one((data.len(), sample)),
                    });
                }
            }
            Ok(out)
        })
        .collect::<Result<_>>()?;

    Ok(by_group.into_iter().flatten().collect())
}

fn index_by_section_id(sections: &[EligibleSection], num_section_ids: usize) -> Vec<AtomicU32> {
    verbose_timing_phase!("Index ICF sections");

    let index: Vec<AtomicU32> = (0..num_section_ids)
        .into_par_iter()
        .map(|_| AtomicU32::new(NOT_ELIGIBLE))
        .collect();
    sections
        .par_iter()
        .enumerate()
        .for_each(|(icf_idx, section)| {
            index[section.input_section_id.as_usize()].store(icf_idx as u32, Ordering::Relaxed);
        });
    index
}

fn last_frame_by_section<R: Relocation>(
    entries: &EhFrameEntries<R>,
) -> HashMap<InputSectionIndex, FrameIndex> {
    entries
        .frames
        .iter()
        .enumerate()
        .map(|(i, frame)| (frame.target_section, FrameIndex::from_usize(i)))
        .collect()
}

fn print_icf_sections<C: ElfClass>(
    groups: &[GroupState<'_, Elf<C>>],
    sections: &[EligibleSection],
    classes: &[Vec<u32>],
) -> Result {
    let mut out = BufWriter::new(std::io::stdout().lock());
    for members in classes {
        for (i, &member) in members.iter().enumerate() {
            let section = &sections[member as usize];
            let obj = object(groups, section.file_id);
            let action = if i == 0 {
                "selected section"
            } else {
                "  removing identical section"
            };
            writeln!(
                out,
                "{action} {}:({})",
                obj.input,
                obj.object
                    .section_display_name(section.section_index.into())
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
    symbol_db: &SymbolDb<'data, Elf<C>>,
    thunk_layout_builder: Option<&ThunkLayoutBuilder>,
    sections: &[EligibleSection],
    classes: &[Vec<u32>],
) -> Result {
    verbose_timing_phase!("Apply ICF folding");

    // Group folded sections by owning group so each group can be updated in parallel.
    let mut folded_by_group = vec![Vec::new(); groups.len()];
    for members in classes {
        let leader = sections[members[0] as usize];
        for &member in &members[1..] {
            let section = sections[member as usize];
            folded_by_group[section.file_id.group()].push((section, leader));
        }
    }

    groups
        .par_iter_mut()
        .zip(folded_by_group)
        .try_for_each(|(group, folded)| {
            for (section, leader) in folded {
                let section_index: object::SectionIndex = section.section_index.into();
                let FileLayoutState::Object(obj) = &mut group.files[section.file_id.file()] else {
                    unreachable!();
                };

                if let Some(sizes) = obj
                    .format_specific
                    .dynamic_relocations
                    .remove(&section.section_index)
                {
                    sizes.deallocate::<C, A>(&mut group.common);
                }

                // With --emit-relocs, drop the relocation section that goes with this section.
                if symbol_db.args.emit_relocs
                    && let Some(rela_index) =
                        Elf::<C>::relocation_section(&obj.relocations, section_index)
                    && let SectionSlot::Loaded(_) = obj.sections[rela_index.0]
                {
                    obj.sections[rela_index.0] = SectionSlot::Discard;
                }

                obj.erratum_sections.remove(&section_index.0);
                obj.format_specific
                    .erratum_sections
                    .remove(&section.section_index);

                if let Some(builder) = thunk_layout_builder {
                    let is_primary = |section: EligibleSection| {
                        symbol_db.section_part_ids[section.input_section_id.as_usize()]
                            == builder.primary_function_part_id()
                    };
                    if !is_primary(section) && is_primary(leader) {
                        // Non-primary code might refer to the symbols of this section, which are
                        // now in the primary part.
                        for (symbol_index, symbol) in obj.object.enumerate_symbols() {
                            let symbol_id = obj.symbol_id_range.input_to_id(symbol_index);
                            if symbol_db.is_canonical(symbol_id)
                                && obj.object.symbol_section(symbol, symbol_index)?
                                    == Some(section_index)
                            {
                                builder.add_non_primary_referenced_symbol(symbol_id);
                            }
                        }
                    }
                }

                obj.sections[section_index.0] = SectionSlot::IcfFolded(IcfLeader {
                    file_id: leader.file_id,
                    section_index: leader.section_index,
                });
            }
            Ok(())
        })
}
