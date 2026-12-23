//! Exact merging and suffix merging share input splitting and offset lookup. Non-string
//! inputs are treated as a single slice for exact merging.
//!
//! Exact merging processes one output section at a time.
//!
//! Taking all the input sections for a particular output section, we group adjacent input sections
//! so that each group has a roughly similar size in bytes.
//!
//! With multiple threads, we alternate between two phases:
//!
//! Phase 1: We take the whole input sections or split string sections by looking for null
//! terminators, then we hash the resulting slices and store it in a bucket based on its hash.
//!
//! Phase 2: We take the outputs of phase 1 and insert the slices into a hashmap for the bucket
//! that the slice is in. As we do this, we compute bucket-relative offsets for each string and
//! store these into entries in a map that we set up in phase 1.
//!
//! Threads can switch between phases multiple times until all work for the section is complete. At
//! that point, we do some finishing work single-threaded such as computing the starting offset of
//! each bucket and populating a hashmap from input to output offset for any offsets that didn't fit
//! in our primary offset map.

use crate::alignment;
use crate::args::Experiment;
use crate::bail;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Result;
use crate::hash::PassThroughHashMap;
use crate::hash::PreHashed;
use crate::input_section_id::InputSectionIndex;
use crate::input_section_id::SectionIdRange;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::OutputSections;
use crate::output_section_map::OutputSectionMap;
use crate::output_section_part_map::OutputSectionPartMap;
use crate::part_id::PartId;
use crate::platform::Args as _;
use crate::platform::ObjectFile;
use crate::platform::Platform;
use crate::platform::Symbol as _;
use crate::resolution::ResolvedFile;
use crate::resolution::ResolvedGroup;
use crate::resolution::SectionSlot;
use crate::verbose_timing_phase;
use crossbeam_queue::ArrayQueue;
use crossbeam_utils::atomic::AtomicCell;
use hashbrown::HashMap;
use itertools::Itertools as _;
use rayon::Scope;
use rayon::iter::ParallelBridge;
use rayon::iter::ParallelIterator;
use rayon::slice::ParallelSliceMut;
use sharded_offset_map::OffsetMap;
use sharded_offset_map::ShardedWriter;
use std::cell::RefCell;
use std::mem::replace;
use std::mem::take;
use std::ops::Range;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use thread_local::ThreadLocal;

/// Maximum number of threads that can split and hash input sections at once. We default to allowing
/// splitting parallelism up to the number of threads, but beyond about 24 it doesn't really help.
const MAX_SPLIT_PARALLELISM: u64 = 24;

/// How large should our chunks of input bytes be.
const TARGET_GROUP_SIZE_BYTES: u64 = 140_000;

/// Setting this to a higher value increases the potential for parallelism of hash table population
/// and gives better cache performance. However, it also increases heap allocations. Changing this
/// value will result in a different ordering of strings within the output file.
const MERGE_STRING_BUCKET_BITS: usize = 4;
const MERGE_STRING_BUCKETS: usize = 1 << MERGE_STRING_BUCKET_BITS;

/// Number of input offsets to represent by a single block. A block can store up to 12 offsets. If
/// we get more than 12 offsets within a block, then we need to spill the offset to a hashmap.
/// Increasing this value decreases memory usage, however it may result in more offsets being
/// spilled to the hashmap.
const MAP_BLOCK_SIZE: u64 = 256;

pub(crate) struct StringMergeInputs<'data> {
    input_sections_by_output: OutputSectionMap<StringMergeGroup<'data>>,
}

pub(crate) trait StringMergeUnit<'data> {
    fn data(&self) -> &'data [u8];

    fn is_strings(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StringMergeSlot {
    start_input_offset: LinearInputOffset,
}

#[derive(Default)]
pub(crate) struct StringMergeGroup<'data> {
    inputs: Vec<StringMergeInputSection<'data>>,
    next_offset: LinearInputOffset,
}

impl<'data> StringMergeGroup<'data> {
    pub(crate) fn add(&mut self, unit: &impl StringMergeUnit<'data>) -> StringMergeSlot {
        let start_input_offset = self.next_offset;
        let section_data = unit.data();
        if !section_data.is_empty() {
            self.inputs.push(StringMergeInputSection {
                section_data,
                start_input_offset,
                is_string: unit.is_strings(),
            });
            self.next_offset =
                start_input_offset + (section_data.len() as u64).next_multiple_of(MAP_BLOCK_SIZE);
        }
        StringMergeSlot { start_input_offset }
    }
}

#[derive(Debug)]
pub(crate) struct SectionStringMergeUnit<'data> {
    pub(crate) index: InputSectionIndex,
    pub(crate) section_data: &'data [u8],
    pub(crate) is_strings: bool,
}

impl<'data> StringMergeUnit<'data> for SectionStringMergeUnit<'data> {
    fn data(&self) -> &'data [u8] {
        self.section_data
    }

    fn is_strings(&self) -> bool {
        self.is_strings
    }
}

/// An input offset. We pretend that we've placed all input sections for a given output section one
/// after the other. This offset is then the offset into that space.
#[derive(Debug, Copy, Clone, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
struct LinearInputOffset(u64);

impl std::ops::Add<u64> for LinearInputOffset {
    type Output = LinearInputOffset;

    fn add(self, rhs: u64) -> Self::Output {
        Self(self.0 + rhs)
    }
}

impl std::ops::Sub<LinearInputOffset> for LinearInputOffset {
    type Output = u64;

    fn sub(self, rhs: LinearInputOffset) -> Self::Output {
        self.0 - rhs.0
    }
}

#[derive(Clone, Copy)]
struct StringMergeInputSection<'data> {
    section_data: &'data [u8],

    /// The sum of the sizes of the input sections prior to this one with the same `part_id`.
    start_input_offset: LinearInputOffset,

    is_string: bool,
}

/// A string from a string-merge section. Includes the null terminator.
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub(crate) struct MergeString<'data> {
    bytes: &'data [u8],
}

/// The addresses of the start of the merged strings for each output section.
#[derive(Debug)]
pub(crate) struct MergedStringStartAddresses {
    addresses: OutputSectionMap<[u64; MERGE_STRING_BUCKETS]>,
}

/// A section containing null terminated strings post-merging.
#[derive(derive_more::Debug, Default)]
pub(crate) struct MergedStringsSection<'data> {
    /// The buckets based on the hash value of the input string.
    pub(crate) buckets: Vec<MergeStringsSectionBucket<'data>>,

    /// The byte offset of each bucket in the final section.
    bucket_offsets: [u64; MERGE_STRING_BUCKETS],

    #[debug(skip)]
    offsets: StringOffsets<BucketOffset>,
}

#[derive(Default)]
struct StringOffsets<T> {
    primary: OffsetMap<T, MAP_BLOCK_SIZE>,
    overflow: HashMap<LinearInputOffset, T>,
}

impl<T: Copy> StringOffsets<T> {
    #[inline(always)]
    fn lookup(&self, slot: StringMergeSlot, offset: u64) -> Result<(T, u64)> {
        let target = slot.start_input_offset + offset;
        // A reference can point into the middle of a string.
        for delta in 0..=offset {
            let key = LinearInputOffset(target.0 - delta);
            if let Some(value) = self
                .primary
                .get(key.0)
                .or_else(|| self.overflow.get(&key).copied())
            {
                return Ok((value, delta));
            }
        }
        bail!("Failed to find merge-string at offset {}", target.0)
    }
}

pub(crate) fn write_merged_strings_to_buffer(
    merged: &MergedStringsSection<'_>,
    buffer: &mut &mut [u8],
) {
    merged
        .buckets
        .iter()
        .map(|bucket| (bucket, buffer.split_off_mut(..bucket.len()).unwrap()))
        .par_bridge()
        .for_each(|(bucket, mut buffer)| {
            for string in &bucket.strings {
                let destination = buffer.split_off_mut(..string.len()).unwrap();
                destination.copy_from_slice(string);
            }
        });
}

#[derive(Clone, Copy, Debug, Default)]
enum BucketLayout {
    #[default]
    ByteOffsets,
    // Suffix merging determines byte offsets only after sorting the distinct strings.
    StringIndices,
}

#[derive(derive_more::Debug, Default)]
pub(crate) struct MergeStringsSectionBucket<'data> {
    layout: BucketLayout,
    index: usize,

    /// Input sections need to be added to a bucket in deterministic order, otherwise we'll get
    /// non-deterministic results. This is the index of the next input group that should be added.
    next_input_group_index: usize,

    /// The strings in this section, in order. Includes null terminators.
    /// TODO: Debug
    #[debug(skip)]
    pub(crate) strings: Vec<&'data [u8]>,

    /// Byte offset or string index of the next distinct string in the bucket.
    next_offset: u32,

    /// The total size of all added strings, used for statistics.
    input_string_byte_size: usize,

    /// The total number of all added strings, used for statistics.
    input_string_count: usize,

    /// The offsets of each string in the output section, keyed by the string contents.
    string_offsets: PassThroughHashMap<MergeString<'data>, u32>,
}

/// Merges identical strings from all loaded objects where those strings are from input sections
/// that are marked with both the SHF_MERGE and SHF_STRINGS flags.
pub(crate) fn merge_strings<'data, P: Platform>(
    inputs: &StringMergeInputs<'data>,
    output_sections: &OutputSections<P>,
    args: &P::Args,
) -> Result<OutputSectionMap<MergedStringsSection<'data>>> {
    verbose_timing_phase!("Merge strings");

    let mut output_string_sections = output_sections.new_section_map::<MergedStringsSection>();

    let num_threads = rayon::current_num_threads();
    let split_parallelism = args.common().numeric_experiment(
        Experiment::MergeStringSplitParallelism,
        (num_threads as u64).min(MAX_SPLIT_PARALLELISM),
    ) as usize;

    let reuse_pool = ReusePool::new(MERGE_STRING_BUCKETS * split_parallelism);
    let group_size = args.common().numeric_experiment(
        Experiment::MergeStringMinGroupBytes,
        TARGET_GROUP_SIZE_BYTES,
    );

    inputs
        .input_sections_by_output
        .try_for_each(|section_id, group| {
            // We later create ArrayQueues with capacity for all input sections and ArrayQueue
            // panics if asked for zero capacity. Also, spawning tasks and all the other
            // work we do here would be a waste if we have no input sections.
            if group.inputs.is_empty() {
                return Ok(());
            }

            verbose_timing_phase!(
                "Merge section",
                section_name = output_sections.display_name(section_id)
            );

            let output_section = output_string_sections.get_mut(section_id);
            output_section.merge_exact(
                group,
                &reuse_pool,
                group_size,
                BucketLayout::ByteOffsets,
            )?;

            assert_eq!(
                reuse_pool.available.load(Ordering::Relaxed),
                reuse_pool.capacity,
            );

            Ok(())
        })?;

    output_string_sections.for_each(|section_id, sec| {
        if sec.len() > 0 {
            tracing::debug!(target: "metrics",
                section = %output_sections.display_name(section_id),
                string_count = sec.string_count(),
                byte_size = sec.len(),
                input_string_count = sec.input_string_count(),
                input_string_byte_size = sec.input_string_byte_size(),
                output_map_overflow = sec.offsets.overflow.len(),
                "merge_strings");
        }
    });

    // Dropping our ReusePool can take a little while, do it in the background while we continue
    // with other work.
    rayon::spawn(|| drop(reuse_pool));

    Ok(output_string_sections)
}

impl<'data> StringMergeInputs<'data> {
    pub(crate) fn new<P: Platform>(
        resolved: &mut [ResolvedGroup<'data, P>],
        section_part_ids: &[crate::part_id::PartId],
        output_sections: &OutputSections<P>,
    ) -> Result<Self> {
        verbose_timing_phase!("Find merge sections");
        let mut input_sections_by_output = output_sections.new_section_map::<StringMergeGroup>();
        for group in resolved {
            for file in &mut group.files {
                let ResolvedFile::Object(obj) = file else {
                    continue;
                };
                for unit in &obj.string_merge_units {
                    let index = unit.index.as_usize();
                    let SectionSlot::MergeStrings(slot) = &mut obj.sections[index] else {
                        bail!("Internal error: expected SectionSlot::MergeStrings");
                    };
                    let part_id = section_part_ids[obj.section_id_range.start().as_usize() + index];
                    let section_id = part_id.output_section_id::<P>();
                    *slot = input_sections_by_output.get_mut(section_id).add(unit);
                }
            }
        }
        Ok(Self {
            input_sections_by_output,
        })
    }
}

struct StringToMerge<'data, 'offsets> {
    string: PreHashed<MergeString<'data>>,
    offset_out: OffsetOut<'offsets, BucketOffset>,
}

enum OffsetOut<'offsets, T> {
    InShard(&'offsets mut T),
    Overflow(LinearInputOffset),
}

/// A group of input sections that we'll process together. Grouping input sections allows us to
/// reduce some overheads by doing some bookkeeping per-group rather than per input section.
struct SectionGroup<'data, 'offsets, 'sections> {
    index: usize,
    sections: &'sections [StringMergeInputSection<'data>],
    offsets_shard: sharded_offset_map::Shard<'offsets, BucketOffset, MAP_BLOCK_SIZE>,

    /// Restrict to just strings that start within the specified range.
    range: Range<LinearInputOffset>,
}

fn split_input<'data, 'offsets, T: Default>(
    input_section: &StringMergeInputSection<'data>,
    offsets_shard: &mut sharded_offset_map::Shard<'offsets, T, MAP_BLOCK_SIZE>,
    range: &Range<LinearInputOffset>,
    mut emit: impl FnMut(&'data [u8], OffsetOut<'offsets, T>),
) -> Result {
    let mut input_offset = input_section.start_input_offset;
    let mut remaining = input_section.section_data;
    if range.start > input_offset {
        // Non-string merge sections should never be split.
        debug_assert!(input_section.is_string);

        let offset_in_section = (range.start - input_offset) as usize;
        let advance = if remaining[offset_in_section - 1] == 0 {
            // Our range started just after a null character, so we're already at the start of a
            // string.
            offset_in_section
        } else {
            // Our range start is part way through a string, find end of the string and start from
            // there.
            memchr::memchr(0, &remaining[offset_in_section..])
                .map_or(remaining.len(), |null_offset| {
                    offset_in_section + null_offset + 1
                })
        };
        input_offset = input_offset + advance as u64;
        remaining = &remaining[advance..];
    }

    while !remaining.is_empty() && input_offset < range.end {
        let len = if input_section.is_string {
            memchr::memchr(0, remaining)
                .map(|i| i + 1)
                .context("String in merge-string section is not null-terminated")?
        } else {
            remaining.len()
        };
        let (bytes, rest) = remaining.split_at(len);
        // Reserve in input order. The merge strategy fills these slots in output order.
        let slot = match offsets_shard.insert(input_offset.0, T::default()) {
            Ok(slot) => OffsetOut::InShard(slot),
            Err(_) => OffsetOut::Overflow(input_offset),
        };
        emit(bytes, slot);
        input_offset = input_offset + len as u64;
        remaining = rest;
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct MergedStrings<'data> {
    pub(crate) strings: Vec<&'data [u8]>,
    pub(crate) size: u32,
    /// One translation per input unit, in input order.
    pub(crate) offsets: Vec<UnitOffsets>,
}

#[derive(derive_more::Debug, Clone)]
pub(crate) struct UnitOffsets {
    slot: StringMergeSlot,
    len: u32,
    #[debug(skip)]
    offsets: Arc<SuffixOffsets>,
}

enum SuffixOffsets {
    Direct(StringOffsets<u32>),
    Indexed {
        inputs: StringOffsets<BucketOffset>,
        buckets: Vec<Vec<u32>>,
    },
}

impl UnitOffsets {
    pub(crate) fn translate(&self, offset: u32) -> Result<u32> {
        ensure!(
            offset < self.len,
            "String offset {offset} outside input of size {}",
            self.len
        );
        let offset = u64::from(offset);
        let (start, delta) = match self.offsets.as_ref() {
            SuffixOffsets::Direct(inputs) => inputs.lookup(self.slot, offset)?,
            SuffixOffsets::Indexed { inputs, buckets } => {
                let (index, delta) = inputs.lookup(self.slot, offset)?;
                (
                    buckets[index.bucket()][index.offset_in_bucket() as usize],
                    delta,
                )
            }
        };
        Ok(start + delta as u32)
    }
}

pub(crate) fn merge_suffixes<'data, 'a, U: StringMergeUnit<'data> + 'a>(
    units: impl Iterator<Item = &'a U>,
) -> Result<MergedStrings<'data>> {
    let mut group = StringMergeGroup::default();
    let mut slots = Vec::new();
    for unit in units {
        ensure!(unit.is_strings(), "Suffix merging requires string inputs");
        let len = u32::try_from(unit.data().len()).context("String input too large")?;
        slots.push((group.add(unit), len));
    }

    let (strings, size, offsets) = if group.next_offset.0 <= TARGET_GROUP_SIZE_BYTES {
        // One input group doesn't warrant setting up parallel hash buckets.
        let mut offsets = StringOffsets::default();
        let mut pending = Vec::new();
        let range = LinearInputOffset(0)..group.next_offset;
        if !range.is_empty() {
            let mut writer = offsets.primary.start_sharded_write(range.end.0);
            let mut shard = writer.take_shard(range.end.0);
            for input in &group.inputs {
                split_input(input, &mut shard, &range, |bytes, slot| {
                    pending.push((bytes, slot));
                })?;
            }
            writer.return_shard(shard);
        }
        let (strings, size) = place_suffixes(pending, |slot, start| match slot {
            OffsetOut::InShard(out) => *out = start,
            OffsetOut::Overflow(key) => {
                offsets.overflow.insert(key, start);
            }
        })?;
        (strings, size, SuffixOffsets::Direct(offsets))
    } else {
        let mut exact = MergedStringsSection::default();
        let parallelism = rayon::current_num_threads().min(MAX_SPLIT_PARALLELISM as usize);
        let pool = ReusePool::new(MERGE_STRING_BUCKETS * parallelism);
        exact.merge_exact(
            &group,
            &pool,
            TARGET_GROUP_SIZE_BYTES,
            BucketLayout::StringIndices,
        )?;

        let mut pending = Vec::with_capacity(exact.string_count());
        let mut buckets = exact
            .buckets
            .iter()
            .map(|bucket| vec![0; bucket.strings.len()])
            .collect_vec();
        for (bucket, offsets) in exact.buckets.into_iter().zip(&mut buckets) {
            pending.extend(bucket.strings.into_iter().zip(offsets));
        }

        let (strings, size) = place_suffixes(pending, |slot, start| *slot = start)?;
        (
            strings,
            size,
            SuffixOffsets::Indexed {
                inputs: exact.offsets,
                buckets,
            },
        )
    };

    let offsets = Arc::new(offsets);
    let offsets = slots
        .into_iter()
        .map(|(slot, len)| UnitOffsets {
            slot,
            len,
            offsets: Arc::clone(&offsets),
        })
        .collect();
    Ok(MergedStrings {
        strings,
        size,
        offsets,
    })
}

fn place_suffixes<T: Send>(
    mut pending: Vec<(&[u8], T)>,
    mut set_offset: impl FnMut(T, u32),
) -> Result<(Vec<&[u8]>, u32)> {
    // In descending reverse-byte order, a string and all its suffixes share an output end.
    pending.par_sort_unstable_by(|a, b| compare_suffixes(b.0, a.0));
    let mut strings = Vec::with_capacity(pending.len());
    let mut size = 0u32;
    let mut previous: &[u8] = &[];
    for (bytes, slot) in pending {
        let len = bytes.len() as u32;
        if !previous.ends_with(bytes) {
            size = size
                .checked_add(len)
                .context("Merged strings exceed 4 GiB")?;
            strings.push(bytes);
            previous = bytes;
        }
        set_offset(slot, size - len);
    }
    Ok((strings, size))
}

fn compare_suffixes(mut a: &[u8], mut b: &[u8]) -> std::cmp::Ordering {
    // Little-endian words compare the last byte first, just like reversed slices.
    while let (Some((rest_a, tail_a)), Some((rest_b, tail_b))) =
        (a.split_last_chunk::<8>(), b.split_last_chunk::<8>())
    {
        let order = u64::from_le_bytes(*tail_a).cmp(&u64::from_le_bytes(*tail_b));
        if !order.is_eq() {
            return order;
        }
        a = rest_a;
        b = rest_b;
    }
    a.iter().rev().cmp(b.iter().rev())
}

impl<'data> MergedStringsSection<'data> {
    fn merge_exact(
        &mut self,
        group: &StringMergeGroup<'data>,
        reuse_pool: &ReusePool,
        group_size: u64,
        layout: BucketLayout,
    ) -> Result {
        let mut resources = create_split_resources(
            &mut self.offsets.primary,
            group,
            reuse_pool,
            group_size,
            layout,
        );

        rayon::in_place_scope(|s| {
            // Spawn some number of tasks to process input section groups. As these tasks complete,
            // they'll spawn bucket processing tasks to take those inputs. As the bucket processing
            // tasks complete, they will, as capacity permits, spawn additional input processing
            // tasks. This continues until the last inputs and the last buckets have been processed.
            try_spawn_input_processing(&resources, s);
        });

        // Check if we got any errors. We only look at the first error.
        if let Some(error) = resources.errors.pop() {
            return Err(error);
        }

        {
            verbose_timing_phase!("Handle overflows");

            // Handle any offsets that didn't fit in their respective blocks in the offset map.
            let mut overflow = core::mem::take(&mut resources.overflowed_offsets);
            self.offsets
                .overflow
                .reserve(overflow.iter_mut().map(|cell| cell.get_mut().len()).sum());
            overflow
                .into_iter()
                .flat_map(|cell| cell.into_inner())
                .for_each(|o| {
                    self.offsets.overflow.insert(o.input, o.output);
                });
        }

        verbose_timing_phase!("Finalise merged section");

        // Move our buckets out of `resources` and convert it to a regular Vec.
        let mut buckets = resources
            .finished_buckets
            .into_iter()
            .map(|b| *b)
            .collect_vec();
        buckets.sort_by_key(|b| b.index);
        self.buckets = buckets;

        // Compute the starting offset of each bucket.
        for i in 1..MERGE_STRING_BUCKETS {
            self.bucket_offsets[i] =
                self.bucket_offsets[i - 1] + u64::from(self.buckets[i - 1].next_offset);
        }

        resources.finished_shards.into_iter().for_each(|shard| {
            resources
                .offset_writer
                .return_shard(shard.into_inner().unwrap());
        });

        Ok(())
    }

    /// Returns the size in bytes of this section.
    pub(crate) fn len(&self) -> u64 {
        self.buckets.last().map_or_default(|last_bucket| {
            u64::from(last_bucket.next_offset) + self.bucket_offsets[last_bucket.index]
        })
    }

    pub(crate) fn input_string_byte_size(&self) -> usize {
        self.buckets.iter().map(|b| b.input_string_byte_size).sum()
    }

    pub(crate) fn input_string_count(&self) -> usize {
        self.buckets.iter().map(|b| b.input_string_count).sum()
    }

    pub(crate) fn string_count(&self) -> usize {
        self.buckets.iter().map(|b| b.strings.len()).sum()
    }
}

struct SplitResources<'data, 'offsets, 'scope> {
    /// The number of input groups that we're processing. This is used so that we can know when
    /// we've processed all input groups for a particular hash bucket.
    num_input_groups: usize,

    /// Groups that we haven't yet processed in phase 1.
    unprocessed: ArrayQueue<SectionGroup<'data, 'offsets, 'scope>>,

    // The shards that we've finished processing in their correct order. Note, this `AtomicCell`
    // isn't lock-free, since the shard is larger than a usize. This doesn't seem to make any
    // measurable difference to performance for our use-case.
    finished_shards:
        Vec<AtomicCell<Option<sharded_offset_map::Shard<'offsets, BucketOffset, MAP_BLOCK_SIZE>>>>,

    /// Indexed by group and bucket. See `string_bucket_offset` for computation.
    strings_by_bucket_and_group: Vec<Mutex<StringsSlot<'data, 'offsets>>>,

    /// Hash buckets that we've finished with. These have had all input groups applied.
    finished_buckets: ArrayQueue<Box<MergeStringsSectionBucket<'data>>>,

    offset_writer: sharded_offset_map::ShardedWriter<'offsets, BucketOffset, MAP_BLOCK_SIZE>,

    /// Any offsets that couldn't fit in the offset map due to too many strings within a block.
    overflowed_offsets: ThreadLocal<RefCell<Vec<OverflowedOffset>>>,

    errors: ArrayQueue<crate::error::Error>,

    reuse_pool: &'scope ReusePool,
}

fn string_bucket_offset(input: usize, bucket: usize) -> usize {
    input * MERGE_STRING_BUCKETS + bucket
}

impl<'scope, 'data: 'scope, 'offsets> SplitResources<'data, 'offsets, 'scope> {
    fn swap_strings_slot(
        &self,
        input: usize,
        bucket: usize,
        slot: StringsSlot<'data, 'offsets>,
    ) -> StringsSlot<'data, 'offsets> {
        let mut lock = self.strings_by_bucket_and_group[string_bucket_offset(input, bucket)]
            .lock()
            .unwrap();
        replace(&mut lock, slot)
    }
}

// Spawn as many input-processing tasks as allowed.
fn try_spawn_input_processing<'scope>(
    resources: &'scope SplitResources<'_, '_, '_>,
    scope: &Scope<'scope>,
) {
    loop {
        let Ok(mut reservation) = resources.reuse_pool.try_reserve(MERGE_STRING_BUCKETS) else {
            return;
        };

        scope.spawn(|scope| {
            if let Some(input_section) = resources.unprocessed.pop()
                && let Err(error) =
                    process_input_section_group(resources, input_section, scope, &mut reservation)
            {
                let _ = resources.errors.push(error);
            }

            resources.reuse_pool.unreserve(reservation);
        });
    }
}

enum StringsSlot<'data, 'offsets> {
    Empty,
    WaitingForStrings(Box<MergeStringsSectionBucket<'data>>),
    Strings(Vec<StringToMerge<'data, 'offsets>>),
}

fn create_split_resources<'data, 'offsets, 'scope>(
    string_offsets: &'offsets mut OffsetMap<BucketOffset, MAP_BLOCK_SIZE>,
    group: &'scope StringMergeGroup<'data>,
    reuse_pool: &'scope ReusePool,
    group_size: u64,
    layout: BucketLayout,
) -> SplitResources<'data, 'offsets, 'scope> {
    verbose_timing_phase!("Create input section groups");

    let mut offset_writer = string_offsets.start_sharded_write(group.next_offset.0);

    let target_group_size = group_size.next_multiple_of(MAP_BLOCK_SIZE) as usize;
    let groups = split_sections(&group.inputs, &mut offset_writer, target_group_size);

    let unprocessed: ArrayQueue<SectionGroup> = ArrayQueue::new(groups.len());
    for group in groups {
        let _ = unprocessed.push(group);
    }

    let num_groups = unprocessed.len();
    let mut strings_by_bucket_and_group = Vec::new();
    strings_by_bucket_and_group.resize_with(num_groups * MERGE_STRING_BUCKETS, || {
        Mutex::new(StringsSlot::Empty)
    });

    let mut finished_shards = Vec::new();
    finished_shards.resize_with(num_groups, || AtomicCell::new(None));

    let resources = SplitResources {
        num_input_groups: unprocessed.len(),
        unprocessed,
        strings_by_bucket_and_group,
        finished_buckets: ArrayQueue::new(MERGE_STRING_BUCKETS),
        finished_shards,
        overflowed_offsets: ThreadLocal::new(),
        offset_writer,
        errors: ArrayQueue::new(1),
        reuse_pool,
    };

    (0..MERGE_STRING_BUCKETS).for_each(|i| {
        resources.swap_strings_slot(
            0,
            i,
            StringsSlot::WaitingForStrings(Box::new(MergeStringsSectionBucket::new(i, layout))),
        );
    });

    resources
}

/// Split `sections` into slices of at most `size`. A single input section might be split into
/// multiple groups, or a group might contain multiple input sections. The last slice may be
/// smaller. If the sections are string sections, then the split will occur after exactly size bytes
/// unless we run out of sections first. If a section is a non-string merge section, then the whole
/// section will be taken regardless of size.
fn split_sections<'data, 'offsets, 'sections>(
    sections: &'sections [StringMergeInputSection<'data>],
    offset_writer: &mut ShardedWriter<'offsets, BucketOffset, MAP_BLOCK_SIZE>,
    size: usize,
) -> Vec<SectionGroup<'data, 'offsets, 'sections>> {
    assert!(size.is_multiple_of(MAP_BLOCK_SIZE as usize));

    let mut result = Vec::new();

    let mut section_index = 0;
    let mut offset_in_section = 0;

    while section_index < sections.len() {
        // Remaining needs to be signed, since if we encounter non-string merge sections, we'll need
        // to take the entire section, which may cause us to go negative.
        let mut remaining = size as isize;
        let start_section_index = section_index;
        let first_section_start_offset = offset_in_section;
        let mut end_section = false;

        // Iterate through sections until we fill `size` bytes
        while remaining > 0 {
            let sec = &sections[section_index];
            let available = (sec.padded_len() - offset_in_section) as isize;

            if available > remaining && sec.is_string {
                // Still some of this section left for the next group, so don't advance.
                offset_in_section += remaining as usize;
                remaining = 0;
            } else {
                remaining -= available;
                if remaining <= 0 || section_index + 1 == sections.len() {
                    offset_in_section += available as usize;
                    end_section = true;
                    break;
                }
                section_index += 1;
                offset_in_section = 0;
            }
        }

        let index = result.len();
        let group_size = size as isize - remaining;

        let linear_start =
            sections[start_section_index].start_input_offset + first_section_start_offset as u64;
        let linear_end = sections[section_index].start_input_offset + offset_in_section as u64;

        let offsets_shard = offset_writer.take_shard(group_size as u64);

        debug_assert_eq!(linear_start.0, offsets_shard.base());
        debug_assert_eq!(linear_end.0, offsets_shard.base() + offsets_shard.len());

        result.push(SectionGroup {
            sections: &sections[start_section_index..=section_index],
            range: linear_start..linear_end,
            index,
            offsets_shard,
        });

        if end_section {
            section_index += 1;
            offset_in_section = 0;
        }
    }

    result
}

struct ReusePool {
    string_vecs: ArrayQueue<Vec<StringToMerge<'static, 'static>>>,

    capacity: usize,

    /// Number of Vecs that haven't yet been reserved.
    available: AtomicUsize,
}

/// Holds instances of data structures that we reuse where possible. This allows us to reduce the
/// number of separate heap allocations we make.
impl ReusePool {
    fn new(capacity: usize) -> Self {
        Self {
            string_vecs: ArrayQueue::new(capacity),
            capacity,
            available: AtomicUsize::new(capacity),
        }
    }

    fn take_string_merge_vec<'data, 'offsets>(
        &self,
        reservation: &mut PoolReservation,
    ) -> Vec<StringToMerge<'data, 'offsets>> {
        reservation.remaining = reservation.remaining.checked_sub(1).unwrap();
        self.string_vecs
            .pop()
            .map_or_else(|| Vec::with_capacity(1024), reuse_vec)
    }

    fn return_strings_to_merge(&self, strings_to_merge: Vec<StringToMerge<'_, '_>>) {
        let r = self.string_vecs.push(reuse_vec(strings_to_merge));
        assert!(r.is_ok());

        self.available.fetch_add(1, Ordering::Relaxed);
    }

    /// Attempt to reserve the specified number of Vecs. Fails if there isn't at least that many
    /// already available.
    fn try_reserve(&self, num_vecs: usize) -> Result<PoolReservation, ()> {
        let available = self.available.load(Ordering::Relaxed);
        if available < num_vecs {
            return Err(());
        }

        if self
            .available
            .compare_exchange(
                available,
                available - num_vecs,
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_err()
        {
            return Err(());
        }

        Ok(PoolReservation {
            remaining: num_vecs,
        })
    }

    #[allow(clippy::needless_pass_by_value)]
    fn unreserve(&self, reservation: PoolReservation) {
        if reservation.remaining == 0 {
            return;
        }
        self.available
            .fetch_add(reservation.remaining, Ordering::Relaxed);
    }
}

struct PoolReservation {
    remaining: usize,
}

/// Perform initial processing of the input sections in a group.
fn process_input_section_group<'data, 'offsets, 'scope>(
    resources: &'scope SplitResources<'data, 'offsets, '_>,
    mut group_in: SectionGroup<'data, 'offsets, 'scope>,
    scope: &Scope<'scope>,
    reservation: &mut PoolReservation,
) -> Result {
    verbose_timing_phase!("Split and hash");

    let mut buckets: [Vec<StringToMerge<'data, 'offsets>>; MERGE_STRING_BUCKETS] = [();
        MERGE_STRING_BUCKETS]
        .map(|()| resources.reuse_pool.take_string_merge_vec(reservation));

    for section in group_in.sections {
        split_input(
            section,
            &mut group_in.offsets_shard,
            &group_in.range,
            |bytes, offset_out| {
                let hash = crate::hash::hash_bytes(bytes);
                buckets[(hash as usize) % MERGE_STRING_BUCKETS].push(StringToMerge {
                    string: PreHashed::new(MergeString { bytes }, hash),
                    offset_out,
                });
            },
        )?;
    }

    group_in.offsets_shard.finish();
    resources.finished_shards[group_in.index].store(Some(group_in.offsets_shard));

    for (i, bucket_out) in buckets.iter_mut().enumerate() {
        let prev_slot =
            resources.swap_strings_slot(group_in.index, i, StringsSlot::Strings(take(bucket_out)));
        if let StringsSlot::WaitingForStrings(bucket) = prev_slot {
            scope.spawn(|scope| {
                if let Err(error) = work_with_bucket(resources, bucket, scope) {
                    let _ = resources.errors.push(error);
                }
            });
        }
    }

    Ok(())
}

/// Do all work possible with the supplied bucket then return it to an appropriate location.
fn work_with_bucket<'data, 'scope>(
    resources: &'scope SplitResources<'data, '_, '_>,
    mut bucket: Box<MergeStringsSectionBucket<'data>>,
    scope: &Scope<'scope>,
) -> Result {
    verbose_timing_phase!("Bucket strings");

    let mut overflowed_offsets = resources.overflowed_offsets.get_or_default().borrow_mut();

    while bucket.next_input_group_index < resources.num_input_groups {
        let mut strings_to_merge = {
            let group_index = bucket.next_input_group_index;

            let mut lock = resources.strings_by_bucket_and_group
                [string_bucket_offset(group_index, bucket.index)]
            .lock()
            .unwrap();

            let slot = replace(&mut *lock, StringsSlot::Empty);
            let StringsSlot::Strings(strings) = slot else {
                *lock = StringsSlot::WaitingForStrings(bucket);
                return Ok(());
            };

            strings
        };

        bucket.process_split_output(&mut strings_to_merge, &mut overflowed_offsets)?;

        resources
            .reuse_pool
            .return_strings_to_merge(strings_to_merge);

        try_spawn_input_processing(resources, scope);

        // Advance to the next input for this bucket.
        bucket.next_input_group_index += 1;
    }

    // This bucket has now processed all input sections, so it's done.
    let _ = resources.finished_buckets.push(bucket);
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct BucketOffset(u32);

struct OverflowedOffset {
    input: LinearInputOffset,
    output: BucketOffset,
}

impl BucketOffset {
    fn new(offset: u32, bucket: usize) -> Result<Self> {
        if offset >= 1 << (32 - MERGE_STRING_BUCKET_BITS) {
            bail!("Merge-string bucket too large");
        }
        Ok(BucketOffset(
            ((bucket as u32) << (32 - MERGE_STRING_BUCKET_BITS)) | offset,
        ))
    }

    fn bucket(self) -> usize {
        (self.0 >> (32 - MERGE_STRING_BUCKET_BITS)) as usize
    }

    fn offset_in_bucket(self) -> u64 {
        u64::from(self.0 & ((1 << (32 - MERGE_STRING_BUCKET_BITS)) - 1))
    }
}

impl<'data> MergeStringsSectionBucket<'data> {
    fn process_split_output(
        &mut self,
        strings_to_merge: &mut [StringToMerge<'data, '_>],
        overflowed_offsets: &mut Vec<OverflowedOffset>,
    ) -> Result {
        let bucket_index = self.index;
        for string in strings_to_merge {
            let offset_in_bucket = self.add_string(string.string, bucket_index)?;
            match &mut string.offset_out {
                OffsetOut::InShard(o) => {
                    **o = offset_in_bucket;
                }
                OffsetOut::Overflow(linear_input_offset) => {
                    overflowed_offsets.push(OverflowedOffset {
                        input: *linear_input_offset,
                        output: offset_in_bucket,
                    });
                }
            }
        }
        Ok(())
    }

    /// Adds `string`, deduplicating with an existing string if an identical string is already
    /// present.
    fn add_string(
        &mut self,
        string: PreHashed<MergeString<'data>>,
        bucket_index: usize,
    ) -> Result<BucketOffset> {
        self.input_string_byte_size += string.bytes.len();
        self.input_string_count += 1;
        let offset = *self.string_offsets.entry(string).or_insert_with(|| {
            let offset = self.next_offset;
            self.next_offset += match self.layout {
                BucketLayout::ByteOffsets => string.bytes.len() as u32,
                BucketLayout::StringIndices => 1,
            };
            self.strings.push(string.bytes);
            offset
        });
        BucketOffset::new(offset, bucket_index)
    }

    fn new(i: usize, layout: BucketLayout) -> Self {
        Self {
            index: i,
            layout,
            ..Default::default()
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.next_offset as usize
    }
}

/// Looks for a merged string at `symbol_index` + `addend` in the input and if found, returns its
/// address in the output.
#[inline(always)]
pub(crate) fn get_merged_string_output_address<'data, P: Platform>(
    symbol_index: object::SymbolIndex,
    addend: i64,
    object: &P::File<'data>,
    sections: &[SectionSlot],
    section_part_ids: &[PartId],
    section_id_range: SectionIdRange,
    merged_strings: &OutputSectionMap<MergedStringsSection>,
    merged_string_start_addresses: &MergedStringStartAddresses,
    zero_unnamed: bool,
) -> Result<Option<u64>> {
    let symbol = object.symbol(symbol_index)?;
    let Some(section_index) = object.symbol_section(symbol, symbol_index)? else {
        return Ok(None);
    };

    let SectionSlot::MergeStrings(merge_slot) = &sections[section_index.0] else {
        return Ok(None);
    };

    if !symbol.has_name() && zero_unnamed {
        // We're computing a resolution for an unnamed symbol, just use the value of 0 for now.
        // We'll compute the address later when we're processing relocations that reference the
        // section.
        return Ok(Some(0));
    }

    let (section_id, string_offset, addend) = find_merged_string::<P>(
        symbol,
        section_index,
        *merge_slot,
        addend,
        object,
        section_part_ids,
        section_id_range,
        merged_strings,
    )?;
    let bucket_base =
        merged_string_start_addresses.addresses.get(section_id)[string_offset.bucket()];
    let address = bucket_base + string_offset.offset_in_bucket();
    Ok(Some(address.wrapping_add(addend as u64)))
}

/// Returns where the string that a reference to a string-merge section refers to ended up,
/// together with the addend that's still to be applied to it.
#[inline(always)]
pub(crate) fn find_merged_string<'data, P: Platform>(
    symbol: &P::SymtabEntry,
    section_index: object::SectionIndex,
    merge_slot: StringMergeSlot,
    addend: i64,
    object: &P::File<'data>,
    section_part_ids: &[PartId],
    section_id_range: SectionIdRange,
    merged_strings: &OutputSectionMap<MergedStringsSection>,
) -> Result<(OutputSectionId, BucketOffset, i64)> {
    let mut input_offset = object.symbol_offset_in_section(symbol, section_index)?;

    // When we reference data in a string-merge section via a named symbol, we determine which
    // string we're referencing without taking the addend into account, then apply the addend
    // afterward. However when the reference is to a section (a symbol without a name), we take the
    // addend into account up-front before we determine which string we're pointing at. This is a
    // bit weird, but seems to match what other linkers do.
    let mut remaining_addend = addend;
    if !symbol.has_name() {
        input_offset = input_offset
            .checked_add_signed(addend)
            .with_context(|| format_merge_string_oob(object, section_index, addend as u64))?;
        remaining_addend = 0;
    }

    let input_section_id = section_id_range.input_to_id(section_index);
    let section_id = section_part_ids[input_section_id.as_usize()].output_section_id::<P>();
    let (start, delta) = merged_strings
        .get(section_id)
        .offsets
        .lookup(merge_slot, input_offset)?;
    let string_offset = BucketOffset(start.0 + delta as u32);
    Ok((section_id, string_offset, remaining_addend))
}

#[cold]
#[inline(never)]
fn format_merge_string_oob<'data, O: ObjectFile<'data>>(
    object: &O,
    section_index: object::SectionIndex,
    offset: u64,
) -> String {
    let section_size = object
        .section(section_index)
        .and_then(|s| object.section_size(s))
        .unwrap_or(0);
    format!(
        "Merge-string offset {offset:#x} is outside its input section of size {section_size:#x}"
    )
}

impl MergedStringStartAddresses {
    pub(crate) fn compute<P: Platform>(
        output_sections: &OutputSections<'_, P>,
        starting_mem_offsets_by_group: &[OutputSectionPartMap<u64>],
        merge_string_sections: &OutputSectionMap<MergedStringsSection>,
    ) -> Self {
        verbose_timing_phase!("Compute merged string section start addresses");

        let mut addresses = output_sections.new_section_map_with(|| [0; MERGE_STRING_BUCKETS]);
        let internal_start_offsets = starting_mem_offsets_by_group.first().unwrap();
        merge_string_sections.for_each(|section_id, sec| {
            if !section_id.is_regular::<P>() {
                return;
            }
            // We already have the offsets of each bucket relative to the start of the section. So
            // now we just need to add the section's start address to all of these.
            let base = internal_start_offsets.get(section_id.regular_part_id::<P>(alignment::MIN));
            let bucket_offsets_out = addresses.get_mut(section_id);
            *bucket_offsets_out = sec.bucket_offsets;
            for offset in bucket_offsets_out {
                *offset += base;
            }
        });
        Self { addresses }
    }
}

impl StringMergeInputSection<'_> {
    /// Returns the length of this section's data rounded up to the next multiple of the block size.
    fn padded_len(&self) -> usize {
        self.section_data
            .len()
            .next_multiple_of(MAP_BLOCK_SIZE as usize)
    }
}

impl std::fmt::Display for MergeString<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", String::from_utf8_lossy(self.bytes))
    }
}

/// Returns an empty `Vec<U>` that reuses the storage of the supplied `Vec<T>`. `T` and `U` must
/// have the same size and alignment.
fn reuse_vec<T, U>(mut v: Vec<T>) -> Vec<U> {
    debug_assert_eq!(size_of::<T>(), size_of::<U>());
    debug_assert_eq!(align_of::<T>(), align_of::<U>());
    let old_storage = v.as_ptr();
    v.clear();
    // Convert the type of the vec. This relies on a specialised implementation of `collect`. Were
    // it not for that, we'd get a new heap allocation, which would defeat the purpose.
    let u: Vec<U> = v.into_iter().map(|_| unreachable!()).collect();
    // Make sure that we actually reused the old storage.
    debug_assert_eq!(old_storage as usize, u.as_ptr() as usize);
    u
}
