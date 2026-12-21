//! Incremental linking support. The command line can replay replacement batches with
//! `--wild-incremental-batch`.
//!
//! Example usage:
//!
//! ```no_run
//! # fn example(linker: &libwild::Linker, args: &libwild::Args) -> libwild::error::Result {
//! let mut session = linker.run_incremental(args)?;
//! session.update(&[libwild::incremental::Replacement {
//!     current_path: "module.o",
//!     replacement_path: "module.new.o",
//! }])?;
//! # Ok(())
//! # }
//! ```
//!
//! Not supported:
//!
//! - Debug information. Links require `--strip-debug` or `--strip-all`.
//! - New dynamic exports or changes to existing dynamic symbol records.
//! - New canonical PLT entries and TLS entries.
//! - Growth beyond initial per-part allocations.
//! - Static PIE or shared-library output. Dynamically linked PIE executables are supported.
//! - Non ELF platforms
//! - Architectures other than x86-64. These are made complex by things like thunks.
//! - Garbage collection. `--no-gc-sections` is currently required.
//! - Changes to TLS definitions or IFUNC definitions.
//! - Changes to COMDAT group signatures or selection. Replacements preserve each input's original
//!   winning and discarded groups. Non-COMDAT section groups are not supported.
//! - Changes to archive extraction.
//! - Linker scripts other than input-only scripts
//! - Version scripts
//! - `--wrap`
//! - `--emit-relocs`
//! - Changes to allocated parts' types or flags, surviving global symbols' types, bindings, or
//!   visibility, `-init`/`-fini` symbols, or unsupported dependent sections.
//! - Build IDs. Links require `--build-id=none`.
//! - Non-mmapped output.
//! - RELR packing. Runtime relocations use reusable slots in the existing RELA table.
//! - Changes to non-allocated comments.
//! - Identical code folding (`--icf=all`).
//!
//! Some things are done differently when incremental linking is active:
//!
//! - String merging is disabled.
//! - STT_FILE symbols are dropped. These require keeping an object's locals together which would
//!   make updating symtab more costly.

use crate::Args;
use crate::FileSystem;
use crate::LinkedOutput;
use crate::Linker;
use crate::OsFileSystem;
use crate::OutputFileData;
use crate::alignment::Alignment;
use crate::bail;
use crate::comdat::ObjectSectionGroups;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Result;
use crate::grouping::SequencedInputObject;
use crate::hash::PassThroughHasher;
use crate::incremental_elf;
use crate::input_data::FileId;
use crate::layout::FileLayout;
use crate::layout::Layout;
use crate::layout::ObjectLayout;
use crate::layout::ObjectSymbolValue;
use crate::layout::Resolution;
use crate::layout::Section;
use crate::layout::SectionResolution;
use crate::output_section_id::OutputSections;
use crate::output_section_part_map::OutputSectionPartMap;
use crate::parsing::ParsedInputObject;
use crate::part_id::PartId;
use crate::platform::ObjectFile as _;
use crate::platform::Platform;
use crate::platform::Symbol as _;
use crate::resolution::SectionSlot;
use crate::symbol::PreHashedSymbolName;
use crate::symbol_db::SymbolId;
use crate::timing::timing_phase;
use crate::timing::verbose_timing_phase;
use hashbrown::HashMap;
use hashbrown::HashSet;
use object::SectionIndex;
use object::SymbolIndex;
use rayon::iter::IntoParallelIterator as _;
use rayon::iter::IntoParallelRefIterator as _;
use rayon::iter::ParallelIterator as _;
use rayon::slice::ParallelSlice as _;
use smallvec::SmallVec;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;

/// Incremental linking options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// 0-100. How much additional space to reserve in selected output parts as a percentage of the
    /// initial reservation.
    pub reserve_percent: u32,

    /// Minimum number of bytes to reserve in each selected output part.
    pub reserve_minimum: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            reserve_percent: 10,
            reserve_minimum: 256,
        }
    }
}

impl Options {
    pub(crate) fn extra_capacity(self, size: u64) -> Result<u64> {
        Ok(size
            .checked_mul(u64::from(self.reserve_percent))
            .context("Incremental reserve size overflow")?
            .div_ceil(100)
            .max(self.reserve_minimum))
    }
}

/// A direct input object and the file that replaces it in an incremental update.
#[derive(Debug)]
pub struct Replacement<P = PathBuf> {
    pub current_path: P,
    pub replacement_path: P,
}

pub(crate) fn parse_batch(value: &str) -> Result<Vec<Replacement>> {
    value
        .split(',')
        .map(|replacement| {
            let (old, new) = replacement
                .split_once('=')
                .context("Incremental replacements require current-path=replacement-path")?;

            ensure!(
                !old.is_empty() && !new.is_empty() && !new.contains('='),
                "Invalid incremental replacement `{replacement}`"
            );

            Ok(Replacement {
                current_path: PathBuf::from(old),
                replacement_path: PathBuf::from(new),
            })
        })
        .collect()
}

/// A session for incrementally linking a single output.
pub struct Session<'data, F: FileSystem = OsFileSystem> {
    inner: incremental_elf::Session<'data, F>,
    valid: bool,
    update_number: u64,
}

impl<F: FileSystem> Linker<F> {
    pub(crate) fn run_incremental_batches(&self, args: &Args) -> Result {
        let mut session = self.run_incremental(args)?;

        for (index, batch) in args.common().incremental_batches.iter().enumerate() {
            session
                .update(batch)
                .with_context(|| format!("Incremental batch {}", index + 1))?;
        }

        Ok(())
    }

    /// Performs the initial link and captures state required for incremental linking. See
    /// [`crate::incremental`] for restrictions.
    pub fn run_incremental<'data>(&'data self, args: &'data Args) -> Result<Session<'data, F>> {
        self.run_incremental_with_options(args, Options::default())
    }

    /// Performs an initial incremental link with a configurable space reserve.
    pub fn run_incremental_with_options<'data>(
        &'data self,
        args: &'data Args,
        options: Options,
    ) -> Result<Session<'data, F>> {
        let Args::Elf(args) = args else {
            bail!("Incremental linking only supports ELF");
        };

        Ok(Session {
            inner: incremental_elf::Session::new(self, args, options)?,
            valid: true,
            update_number: 0,
        })
    }
}

impl<F: FileSystem> Session<'_, F> {
    /// Replaces a batch of objects with files at new paths.
    ///
    /// Each `current_path` identifies an active input - its `replacement_path` becomes the path to
    /// use in later batches. All current paths are looked up before applying the batch. Don't
    /// modify input inodes, including earlier replacements. Replace whole files instead.
    ///
    /// On error, the session will be invalidated and a full relink will be required.
    pub fn update<P: AsRef<Path>>(&mut self, paths: &[Replacement<P>]) -> Result {
        let _thread_guard = crate::timing::enter_linker_thread();
        self.update_number += 1;
        timing_phase!("Incremental update", update = self.update_number);

        ensure!(
            self.valid,
            "Incremental session is invalid after an update failure"
        );

        if paths.is_empty() {
            return Ok(());
        }

        self.valid = false;
        let mut output = self.inner.update(paths)?;

        {
            timing_phase!("Commit incremental output");
            output.finish_writing()?;
            output.commit();
        }

        self.valid = true;
        Ok(())
    }
}

pub(super) struct ReferenceIndex<'data> {
    pub(super) names: NameReferences<'data>,
    pub(super) dependents: DependentReferences,
    objects: HashMap<FileId, ObjectReferences<'data>>,
}

impl<'data> ReferenceIndex<'data> {
    pub(super) fn collect<P: Platform>(
        layout: &Layout<'data, P>,
        collect_object: impl Fn(&ObjectLayout<'data, P>, &Layout<P>) -> Result<ObjectReferences<'data>>
        + Sync,
    ) -> Result<Self> {
        let objects = {
            verbose_timing_phase!("Collect incremental object references");

            layout
                .group_layouts
                .par_iter()
                .flat_map_iter(|group| &group.files)
                .filter_map(|file| {
                    let FileLayout::Object(object) = file else {
                        return None;
                    };

                    Some(collect_object(object, layout).map(|refs| (object.file_id, refs)))
                })
                .collect::<Result<Vec<_>>>()?
        };

        Ok(Self::from_objects(objects))
    }

    pub(super) fn dependent_writes<P: Platform>(
        &self,
        layout: &Layout<P>,
        updates: impl IntoIterator<Item = SymbolId>,
        removed: &HashSet<SymbolId>,
        destination: impl Fn(&ObjectLayout<P>, SectionIndex, &Layout<P>) -> Result<Range<usize>>,
    ) -> Result<Vec<ObjectWrite>> {
        timing_phase!("Find dependent writes");
        self.validate_removed_symbols_unreferenced(layout, removed)?;
        let mut writes = Vec::new();

        for (file_id, sections) in self.affected_sections(updates) {
            let FileLayout::Object(object) = layout.file_layout(file_id) else {
                unreachable!();
            };

            let mut destinations = Vec::new();

            for index in sections {
                destinations.push((index, destination(object, index, layout)?));
            }

            if !destinations.is_empty() {
                writes.push(ObjectWrite {
                    file_id,
                    destinations,
                });
            }
        }

        Ok(writes)
    }

    pub(super) fn affected_sections(
        &self,
        symbols: impl IntoIterator<Item = SymbolId>,
    ) -> HashMap<FileId, HashSet<SectionIndex>> {
        let mut affected = HashMap::<FileId, HashSet<SectionIndex>>::new();

        for id in symbols {
            if let Some(references) = self.dependents.get(id) {
                for reference in references {
                    affected
                        .entry(reference.object)
                        .or_default()
                        .insert(reference.section);
                }
            }
        }

        affected
    }

    pub(super) fn validate_removed_symbols_unreferenced<P: Platform>(
        &self,
        layout: &Layout<P>,
        removed: &HashSet<SymbolId>,
    ) -> Result {
        for &id in removed {
            if let Some(references) = self.dependents.get(id)
                && let Some(reference) = references.first()
            {
                let FileLayout::Object(object) = layout.file_layout(reference.object) else {
                    unreachable!();
                };

                bail!(
                    "Cannot remove `{}`: referenced by section `{}` in {}",
                    layout.symbol_db.symbol_name_for_display(id),
                    object.object.section_display_name(reference.section),
                    object.input
                );
            }
        }

        Ok(())
    }

    pub(super) fn from_objects(objects: Vec<(FileId, ObjectReferences<'data>)>) -> Self {
        verbose_timing_phase!("Assemble incremental reference index");

        let dependents = {
            verbose_timing_phase!("Index incremental dependencies");
            DependentReferences::new(&objects)
        };

        let names = {
            verbose_timing_phase!("Index incremental names");
            NameReferences::new(&objects)
        };

        Self {
            names,
            dependents,
            objects: objects.into_iter().collect(),
        }
    }

    pub(super) fn add_object(&mut self, file_id: FileId, references: ObjectReferences<'data>) {
        for &(target, section) in &references.dependencies {
            self.dependents.insert(
                target,
                SectionReference {
                    object: file_id,
                    section,
                },
            );
        }

        for &name in &references.names {
            self.names.add_name(name);
        }

        self.objects.insert(file_id, references);
    }

    pub(super) fn remove_object(&mut self, file_id: FileId) {
        let references = self.objects.remove(&file_id).unwrap();

        let targets = references
            .dependencies
            .into_iter()
            .map(|(target, _)| target)
            .collect::<HashSet<_>>();

        for target in targets {
            self.dependents.remove_object(target, file_id);
        }

        for name in references.names {
            self.names.remove_name(name);
        }
    }
}

#[derive(Default)]
pub(super) struct ObjectReferences<'data> {
    pub(super) names: HashSet<PreHashedSymbolName<'data>, PassThroughHasher>,
    pub(super) dependencies: Vec<(SymbolId, SectionIndex)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct SectionReference {
    pub(super) object: FileId,
    pub(super) section: SectionIndex,
}

pub(super) struct DependentReferences {
    shards: Vec<DependencyShard>,
}

type DependencyShard = HashMap<SymbolId, SmallVec<[SectionReference; 1]>>;

impl DependentReferences {
    const SHARD_COUNT: usize = 64;

    fn new(objects: &[(FileId, ObjectReferences<'_>)]) -> Self {
        let partitions: Vec<_> = {
            verbose_timing_phase!("Partition incremental dependencies");

            objects
                .par_chunks(objects.len().div_ceil(rayon::current_num_threads()).max(1))
                .map(Self::partition_by_shard)
                .collect()
        };

        let shards = {
            verbose_timing_phase!("Build incremental dependency shards");

            (0..Self::SHARD_COUNT)
                .into_par_iter()
                .map(|index| {
                    let mut shard = DependencyShard::default();

                    for partitions in &partitions {
                        for &(target, reference) in &partitions[index] {
                            shard.entry(target).or_default().push(reference);
                        }
                    }

                    shard
                })
                .collect()
        };

        Self { shards }
    }

    fn partition_by_shard(
        objects: &[(FileId, ObjectReferences<'_>)],
    ) -> Vec<Vec<(SymbolId, SectionReference)>> {
        let mut counts = [0; Self::SHARD_COUNT];

        for (_, references) in objects {
            for &(target, _) in &references.dependencies {
                counts[Self::shard_index(target)] += 1;
            }
        }

        let mut partitions: Vec<_> = counts.into_iter().map(Vec::with_capacity).collect();

        for (file_id, references) in objects {
            for &(target, section) in &references.dependencies {
                partitions[Self::shard_index(target)].push((
                    target,
                    SectionReference {
                        object: *file_id,
                        section,
                    },
                ));
            }
        }

        partitions
    }

    fn shard_index(target: SymbolId) -> usize {
        target.as_usize() % Self::SHARD_COUNT
    }

    pub(super) fn get(&self, target: SymbolId) -> Option<&[SectionReference]> {
        self.shards[Self::shard_index(target)]
            .get(&target)
            .map(|references| references.as_slice())
    }

    fn insert(&mut self, target: SymbolId, reference: SectionReference) {
        self.shards[Self::shard_index(target)]
            .entry(target)
            .or_default()
            .push(reference);
    }

    fn remove_object(&mut self, target: SymbolId, file_id: FileId) {
        let shard = &mut self.shards[Self::shard_index(target)];
        let references = shard.get_mut(&target).unwrap();
        references.retain(|reference| reference.object != file_id);

        if references.is_empty() {
            shard.remove(&target);
        }
    }
}

type NameShard<'data> = HashMap<PreHashedSymbolName<'data>, usize, PassThroughHasher>;

pub(super) struct NameReferences<'data> {
    shards: Vec<NameShard<'data>>,
}

impl<'data> NameReferences<'data> {
    const SHARD_COUNT: usize = 64;

    fn new(objects: &[(FileId, ObjectReferences<'data>)]) -> Self {
        let partitions: Vec<_> = {
            verbose_timing_phase!("Partition incremental names");

            objects
                .par_chunks(objects.len().div_ceil(rayon::current_num_threads()).max(1))
                .map(Self::partition_by_shard)
                .collect()
        };

        let shards = {
            verbose_timing_phase!("Build incremental name shards");

            (0..Self::SHARD_COUNT)
                .into_par_iter()
                .map(|index| {
                    let mut shard = NameShard::default();

                    for partitions in &partitions {
                        for &name in &partitions[index] {
                            *shard.entry(name).or_default() += 1;
                        }
                    }

                    shard
                })
                .collect()
        };

        Self { shards }
    }

    fn partition_by_shard(
        objects: &[(FileId, ObjectReferences<'data>)],
    ) -> Vec<Vec<PreHashedSymbolName<'data>>> {
        let mut counts = [0; Self::SHARD_COUNT];

        for (_, object) in objects {
            for &name in &object.names {
                counts[Self::shard_index(name.hash())] += 1;
            }
        }

        let mut partitions: Vec<_> = counts.into_iter().map(Vec::with_capacity).collect();

        for (_, object) in objects {
            for &name in &object.names {
                partitions[Self::shard_index(name.hash())].push(name);
            }
        }

        partitions
    }

    fn shard_index(hash: u64) -> usize {
        // Leave the hash table's low bucket bits and high tag bits unconstrained.
        (hash >> 32) as usize % Self::SHARD_COUNT
    }

    pub(super) fn add_name(&mut self, name: PreHashedSymbolName<'data>) {
        *self.shards[Self::shard_index(name.hash())]
            .entry(name)
            .or_default() += 1;
    }

    fn remove_name(&mut self, name: PreHashedSymbolName<'data>) {
        let shard = &mut self.shards[Self::shard_index(name.hash())];
        let count = shard.get_mut(&name).unwrap();
        *count -= 1;

        if *count == 0 {
            shard.remove(&name);
        }
    }

    pub(super) fn contains(&self, name: PreHashedSymbolName<'_>) -> bool {
        self.shards[Self::shard_index(name.hash())].contains_key(&name)
    }
}

pub(super) struct FreeList<A> {
    pub(super) parts: HashMap<PartId, Vec<Allocation<A>>>,
}

impl<A> Default for FreeList<A> {
    fn default() -> Self {
        Self {
            parts: HashMap::new(),
        }
    }
}

impl<A: Copy + Eq> FreeList<A> {
    pub(super) fn release_for_replacement(
        &mut self,
        allocations: impl IntoIterator<Item = (PartId, Allocation<A>)>,
        clear_ranges: &mut Vec<Allocation<A>>,
    ) -> HashMap<PartId, u64> {
        let mut preferred = HashMap::<PartId, u64>::new();

        for (part, allocation) in allocations {
            preferred
                .entry(part)
                .and_modify(|address| *address = (*address).min(allocation.address))
                .or_insert(allocation.address);

            clear_ranges.push(allocation);
            self.release(part, allocation);
        }

        preferred
    }

    pub(super) fn release(&mut self, part: PartId, allocation: Allocation<A>) {
        if allocation.capacity == 0 {
            return;
        }

        let ranges = self.parts.entry(part).or_default();
        let mut index = ranges.partition_point(|range| range.address < allocation.address);
        ranges.insert(index, allocation);

        if index > 0 && ranges[index - 1].can_merge(ranges[index]) {
            let capacity = ranges.remove(index).capacity;
            index -= 1;
            ranges[index].capacity += capacity;
        }

        if index + 1 < ranges.len() && ranges[index].can_merge(ranges[index + 1]) {
            ranges[index].capacity += ranges.remove(index + 1).capacity;
        }
    }

    pub(super) fn allocate(
        &mut self,
        part: PartId,
        capacity: usize,
        alignment: Alignment,
        attributes: A,
        preferred: Option<u64>,
    ) -> Option<Allocation<A>> {
        let ranges = self.parts.get_mut(&part)?;

        let fits = |range: &Allocation<A>, address: u64| {
            range.attributes == attributes
                && address.is_multiple_of(alignment.value())
                && address.checked_sub(range.address).is_some_and(|offset| {
                    offset <= range.capacity as u64
                        && capacity as u64 <= range.capacity as u64 - offset
                })
        };

        let (index, address) = preferred
            .and_then(|address| {
                ranges
                    .iter()
                    .position(|range| fits(range, address))
                    .map(|index| (index, address))
            })
            .or_else(|| {
                ranges.iter().enumerate().find_map(|(index, range)| {
                    let address = alignment.align_up(range.address);
                    fits(range, address).then_some((index, address))
                })
            })?;

        let range = ranges.remove(index);
        let offset = (address - range.address) as usize;
        let end = offset + capacity;

        if end < range.capacity {
            ranges.insert(index, range.slice(end, range.capacity - end));
        }

        if offset > 0 {
            ranges.insert(index, range.slice(0, offset));
        }

        Some(range.slice(offset, capacity))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Allocation<A> {
    pub(super) address: u64,
    pub(super) file_offset: Option<usize>,
    pub(super) capacity: usize,
    pub(super) attributes: A,
}

impl<A: Copy + Eq> Allocation<A> {
    fn slice(self, offset: usize, capacity: usize) -> Self {
        Self {
            address: self.address + offset as u64,
            file_offset: self.file_offset.map(|start| start + offset),
            capacity,
            ..self
        }
    }

    fn can_merge(self, next: Self) -> bool {
        self.address + self.capacity as u64 == next.address
            && self.file_offset.map(|start| start + self.capacity) == next.file_offset
            && self.attributes == next.attributes
    }
}

pub(super) fn clear_output_ranges<A>(output: &mut [u8], allocations: &[Allocation<A>]) -> Result {
    timing_phase!("Clear released output ranges");

    for allocation in allocations {
        let Some(start) = allocation.file_offset else {
            continue;
        };

        let range = start..start + allocation.capacity;

        output
            .get_mut(range)
            .context("Incremental output allocation is outside the output")?
            .fill(0);
    }

    Ok(())
}

pub(super) fn replacement_symbol_id<P: Platform>(
    object: &ObjectLayout<P>,
    index: SymbolIndex,
    layout: &Layout<P>,
) -> SymbolId {
    let id = object.symbol_id_range.input_to_id(index);

    if layout.symbol_db.is_undefined(id) {
        id
    } else {
        layout.symbol_db.definition(id)
    }
}

#[derive(Default)]
pub(super) struct RangeAllocator {
    ranges: Vec<Range<usize>>,
}

impl RangeAllocator {
    pub(super) fn release(&mut self, mut range: Range<usize>) {
        if range.is_empty() {
            return;
        }

        let mut index = self.ranges.partition_point(|free| free.start < range.start);

        if index > 0 && self.ranges[index - 1].end == range.start {
            index -= 1;
            range.start = self.ranges.remove(index).start;
        }

        if index < self.ranges.len() && self.ranges[index].start == range.end {
            range.end = self.ranges.remove(index).end;
        }

        self.ranges.insert(index, range);
    }

    pub(super) fn allocate(&mut self, size: usize, preferred: usize) -> Option<Range<usize>> {
        self.allocate_with_minimum_remainder(size, preferred, 0)
    }

    pub(super) fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }

    pub(super) fn allocate_with_minimum_remainder(
        &mut self,
        size: usize,
        preferred: usize,
        minimum: usize,
    ) -> Option<Range<usize>> {
        if size == 0 {
            return Some(preferred..preferred);
        }

        let (index, start) = self
            .ranges
            .iter()
            .position(|range| {
                range.start <= preferred
                    && preferred <= range.end
                    && size <= range.end - preferred
                    && (preferred == range.start || preferred - range.start >= minimum)
            })
            .map(|index| (index, preferred))
            .or_else(|| {
                self.ranges
                    .iter()
                    .position(|range| range.len() >= size)
                    .map(|index| (index, self.ranges[index].start))
            })?;

        let range = self.ranges.remove(index);
        let mut end = start + size;

        if range.end - end < minimum {
            end = range.end;
        }

        if end < range.end {
            self.ranges.insert(index, end..range.end);
        }

        if range.start < start {
            self.ranges.insert(index, range.start..start);
        }

        Some(start..end)
    }
}

pub(super) struct InputObject<S> {
    pub(super) path: PathBuf,
    pub(super) original_file_id: FileId,
    pub(super) current_file_id: FileId,
    pub(super) state: Option<S>,
}

impl<S> InputObject<S> {
    pub(super) fn collect<P: Platform, F: FileSystem>(
        layout: &Layout<P>,
        file_system: &F,
    ) -> Result<Vec<Self>> {
        let mut objects = Vec::new();

        for file in layout.group_layouts.iter().flat_map(|group| &group.files) {
            let FileLayout::Object(object) = file else {
                continue;
            };

            if object.input.entry.is_some() {
                continue;
            }

            let path = file_system.absolute_path(object.input.file.filename)?;

            objects.push(Self {
                path,
                original_file_id: object.file_id,
                current_file_id: object.file_id,
                state: None,
            });
        }

        Ok(objects)
    }

    pub(super) fn replacement_indices<F: FileSystem, P: AsRef<Path>>(
        objects: &[Self],
        file_system: &F,
        paths: &[Replacement<P>],
    ) -> Result<Vec<(usize, PathBuf)>> {
        let mut seen = HashSet::new();
        let mut indices = Vec::with_capacity(paths.len());

        for replacement in paths {
            let path = file_system.absolute_path(replacement.current_path.as_ref())?;
            let index = Self::find(objects, &path)?;
            ensure!(seen.insert(index), "Duplicate object in update");
            indices.push((
                index,
                file_system.absolute_path(replacement.replacement_path.as_ref())?,
            ));
        }

        indices.sort_unstable_by_key(|(index, _)| *index);
        Ok(indices)
    }

    fn find(objects: &[Self], path: &Path) -> Result<usize> {
        let mut matches = objects
            .iter()
            .enumerate()
            .filter(|(_, object)| object.path == path);

        let (index, _) = matches
            .next()
            .with_context(|| format!("Not a direct input object: {}", path.display()))?;

        ensure!(
            matches.next().is_none(),
            "Ambiguous input object: {}",
            path.display()
        );

        Ok(index)
    }
}

impl<'data> ObjectReferences<'data> {
    pub(super) fn collect<P: Platform>(
        object: &ObjectLayout<'data, P>,
        layout: &Layout<P>,
        mut collect_symbols: impl FnMut(SectionIndex, &mut HashSet<SymbolIndex>) -> Result,
    ) -> Result<Self> {
        let mut references = Self::default();
        let mut symbols = HashSet::new();
        let mut targets = HashSet::new();
        let mut seen_names = vec![false; object.symbol_id_range.len()];

        for (index, _) in object.object.enumerate_sections() {
            if matches!(
                object.sections[index.0],
                SectionSlot::Discard | SectionSlot::Unloaded(_)
            ) {
                continue;
            }

            symbols.clear();
            targets.clear();

            collect_symbols(index, &mut symbols)?;

            for &symbol_index in &symbols {
                let symbol = object.object.symbol(symbol_index)?;

                if symbol.is_local() {
                    continue;
                }

                if symbol.is_undefined()
                    && !std::mem::replace(&mut seen_names[symbol_index.0], true)
                {
                    references.names.insert(PreHashedSymbolName::from_raw(
                        &P::parse_raw_symbol_name(object.object.symbol_name(symbol)?),
                    ));
                }

                let id = object.symbol_id_range.input_to_id(symbol_index);
                targets.insert(layout.symbol_db.definition(id));
            }

            for &target in &targets {
                references.dependencies.push((target, index));
            }
        }

        Ok(references)
    }
}

pub(super) struct ComdatSelection {
    selections: HashMap<Vec<u8>, bool>,
}

impl ComdatSelection {
    pub(super) fn capture<P: Platform>(object: &ObjectLayout<P>) -> Result<Self> {
        let mut comdat_selection = HashMap::new();

        for group in &object.section_groups.groups {
            ensure!(
                group.is_comdat,
                "Non-COMDAT section groups are not supported"
            );

            let name = object
                .object
                .symbol_name(object.object.symbol(group.signature_symbol)?)?;

            ensure!(
                comdat_selection
                    .insert(
                        name.to_vec(),
                        !object.section_groups.is_discarded(group.index.into())
                    )
                    .is_none(),
                "Duplicate COMDAT signature `{}`",
                String::from_utf8_lossy(name)
            );
        }

        Ok(Self {
            selections: comdat_selection,
        })
    }

    pub(super) fn restore<'data, P: Platform>(
        &self,
        object: &P::File<'data>,
    ) -> Result<ObjectSectionGroups<'data>> {
        let mut remaining_signatures = self.selections.clone();

        let section_groups = ObjectSectionGroups::from_selection(
            object.section_groups()?,
            object.num_sections(),
            |group| {
                ensure!(
                    group.is_comdat,
                    "Non-COMDAT section groups are not supported"
                );

                let name = object.symbol_name(object.symbol(group.signature_symbol)?)?;

                remaining_signatures.remove(name).with_context(|| {
                    format!(
                        "COMDAT signature `{}` was added or duplicated",
                        String::from_utf8_lossy(name)
                    )
                })
            },
        )?;

        ensure!(
            remaining_signatures.is_empty(),
            "COMDAT signatures cannot be removed"
        );
        Ok(section_groups)
    }
}

pub(super) fn defined_symbol_value<P: Platform>(
    object: &P::File<'_>,
    index: SymbolIndex,
    section_resolutions: &[SectionResolution],
) -> Result<u64> {
    let symbol = object.symbol(index)?;

    ensure!(!symbol.is_undefined(), "Symbol has no supported definition");

    if let Some(section) = object.symbol_section(symbol, index)? {
        ensure!(
            object.symbol_offset_in_section(symbol, section)?
                <= object.section_size(object.section(section)?)?,
            "Symbol lies outside its section"
        );
    }

    match crate::layout::object_symbol_value::<P>(
        object,
        symbol,
        index,
        section_resolutions,
        &Default::default(),
    )? {
        ObjectSymbolValue::Value(value) => Ok(value),
        ObjectSymbolValue::Common(_) => bail!("Common symbols are not supported"),
        ObjectSymbolValue::UnloadedSection(_) => {
            bail!("Symbol is defined outside allocated sections")
        }
    }
}

pub(super) fn reserve<P: Platform>(
    output_sections: &OutputSections<P>,
    sizes: &mut OutputSectionPartMap<u64>,
    reserve_capacity: impl Fn(PartId, u64) -> Result<Option<u64>>,
) -> Result<Vec<(PartId, Range<u64>)>> {
    let mut reserved = Vec::new();

    for (part, &size) in sizes.iter() {
        if size == 0 {
            continue;
        }

        let Some(capacity) = reserve_capacity(part, size)? else {
            continue;
        };

        if capacity == 0 {
            continue;
        }

        let mask = part.alignment(output_sections).value() - 1;

        let start = size
            .checked_add(mask)
            .context("Incremental reserve alignment overflow")?
            & !mask;

        let end = start
            .checked_add(capacity)
            .and_then(|end| end.checked_add(mask))
            .context("Incremental reserve size overflow")?
            & !mask;

        reserved.push((part, start..end));
    }

    for (part, range) in &reserved {
        *sizes.get_mut(*part) = range.end;
    }

    Ok(reserved)
}

#[derive(Clone, Copy)]
pub(super) struct SectionAllocationRequest<A> {
    pub(super) size: u64,
    pub(super) attributes: A,
    pub(super) file_backed: bool,
}

pub(super) struct SectionAllocator<'a, A> {
    pub(super) free: &'a mut FreeList<A>,
    pub(super) preferred: HashMap<PartId, u64>,
}

impl<A: Copy + Eq> SectionAllocator<'_, A> {
    pub(super) fn allocate<P: Platform>(
        &mut self,
        request: SectionAllocationRequest<A>,
        name: &[u8],
        part: PartId,
        alignment: Alignment,
        layout: &Layout<P>,
    ) -> Result<Option<Allocation<A>>> {
        let SectionAllocationRequest {
            size,
            attributes,
            file_backed,
        } = request;
        let capacity = usize::try_from(Section { size }.capacity(part, &layout.output_sections))?;
        let preferred = self.preferred.get(&part).copied();

        let allocation = if size == 0 {
            let Some(address) =
                preferred.or_else(|| self.free.parts.get(&part)?.first().map(|a| a.address))
            else {
                return Ok(None);
            };

            let output = layout.section_part_layouts.get(part);

            Allocation {
                address,
                file_offset: if file_backed {
                    Some(output.file_offset + usize::try_from(address - output.mem_offset)?)
                } else {
                    None
                },
                capacity: 0,
                attributes,
            }
        } else {
            self.free
                .allocate(part, capacity, alignment, attributes, preferred)
                .with_context(|| {
                    format!(
                        "No compatible free range for section `{}` in {} ({capacity} bytes required)",
                        String::from_utf8_lossy(name),
                        layout.output_sections.part_debug(part)
                    )
                })?
        };

        let address = allocation.address;

        ensure!(
            address.is_multiple_of(alignment.value()),
            "Section alignment cannot be satisfied"
        );

        self.preferred.insert(part, address + capacity as u64);

        Ok(Some(allocation))
    }
}

pub(super) fn section_allocation<P: Platform, A>(
    object: &ObjectLayout<P>,
    index: SectionIndex,
    attributes: A,
    file_backed: bool,
    layout: &Layout<P>,
) -> Result<(PartId, Allocation<A>)> {
    let SectionSlot::Loaded(loaded) = object.sections[index.0] else {
        bail!(
            "Section `{}` has no ordinary allocation",
            object.object.section_display_name(index)
        );
    };

    let address = object.section_resolutions[index.0]
        .address()
        .context("Section has no fixed address")?;

    let part = object.section_part_id(index, &layout.symbol_db.section_part_ids);
    let capacity = usize::try_from(loaded.capacity(part, &layout.output_sections))?;
    let output = layout.section_part_layouts.get(part);

    let file_offset = if file_backed {
        let offset = usize::try_from(
            address
                .checked_sub(output.mem_offset)
                .context("Invalid section address")?,
        )?;

        ensure!(
            offset <= output.file_size && capacity <= output.file_size - offset,
            "Section allocation exceeds output section"
        );

        Some(output.file_offset + offset)
    } else {
        None
    };

    Ok((
        part,
        Allocation {
            address,
            file_offset,
            capacity,
            attributes,
        },
    ))
}

pub(super) struct ObjectWrite {
    pub(super) file_id: FileId,
    pub(super) destinations: Vec<(SectionIndex, Range<usize>)>,
}

pub(super) fn update_global_resolution<P: Platform>(
    layout: &mut Layout<P>,
    symbol_sizes: &mut HashMap<SymbolId, u64>,
    id: SymbolId,
    address: u64,
    size: u64,
) {
    let mut resolution = layout
        .symbol_resolutions
        .get(id)
        .copied()
        .unwrap_or_else(|| Resolution::new(address, layout.flags_for_symbol(id)));

    resolution.raw_value = address;
    layout.symbol_resolutions.replace(id, Some(resolution));
    symbol_sizes.insert(id, size);
}

pub(super) fn register_replacement_symbols<'data, P: Platform>(
    linked: &mut LinkedOutput<'data, P>,
    parsed: ParsedInputObject<'data, P>,
) -> &'data SequencedInputObject<'data, P> {
    let layout = linked.layout_mut();
    let object = layout
        .symbol_db
        .add_replacement_object(parsed, &mut layout.per_symbol_flags);

    layout
        .symbol_resolutions
        .extend(std::iter::repeat_n(None, object.symbol_id_range.len()));

    object
}

pub(super) fn rebind_global_definitions<P: Platform>(
    object: &SequencedInputObject<P>,
    layout: &mut Layout<P>,
) -> Result {
    for (index, symbol) in object.parsed.object.enumerate_symbols() {
        if symbol.is_local() {
            continue;
        }

        let name = object.parsed.object.symbol_name(symbol)?;

        if let Some(target) = layout.symbol_db.get(
            &PreHashedSymbolName::from_raw(&P::parse_raw_symbol_name(name)),
            true,
        ) {
            let id = object.symbol_id_range.input_to_id(index);

            layout
                .symbol_db
                .replace_definition(id, layout.symbol_db.definition(target));
        }
    }

    Ok(())
}
