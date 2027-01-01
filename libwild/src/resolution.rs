//! This module resolves symbol references between objects. In the process, it decides which archive
//! entries are needed. We also resolve which output section, if any, each input section should be
//! assigned to.

use crate::LayoutRules;
use crate::alignment::Alignment;
use crate::args::OrphanHandling;
use crate::bail;
use crate::debug_assert_bail;
use crate::error;
use crate::error::Context as _;
use crate::error::Error;
use crate::error::Result;
use crate::grouping::Group;
use crate::grouping::SequencedInput;
use crate::grouping::SequencedInputObject;
use crate::hash::PassThroughHashMap;
use crate::hash::PreHashed;
use crate::input_data::FileId;
use crate::input_data::InputRef;
use crate::input_data::PRELUDE_FILE_ID;
use crate::input_section_id::InputSectionIndex;
use crate::input_section_id::SectionIdRange;
use crate::layout_rules::SectionRuleOutcome;
use crate::linker_script::Expression;
use crate::macho_stub_library::DefinedStubLibrary;
use crate::output_section_id::CustomSectionDetails;
use crate::output_section_id::InitFiniSectionDetail;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::OutputSections;
use crate::output_section_id::SectionIdentity;
use crate::output_section_id::SectionName;
use crate::output_section_map::OutputSectionMap;
use crate::parsing::InternalSymDefInfo;
use crate::parsing::SymbolPlacement;
use crate::part_id;
use crate::part_id::PartId;
use crate::platform::Args as _;
use crate::platform::DynamicTagValues as _;
use crate::platform::FrameIndex;
use crate::platform::ObjectFile;
use crate::platform::Platform;
use crate::platform::SectionHeader as _;
use crate::platform::Symbol as _;
use crate::string_merging::StringMergeSectionExtra;
use crate::string_merging::StringMergeSectionSlot;
use crate::symbol::PreHashedSymbolName;
use crate::symbol::UnversionedSymbolName;
use crate::symbol::VersionedSymbolName;
use crate::symbol_db;
use crate::symbol_db::SymbolDb;
use crate::symbol_db::SymbolId;
use crate::symbol_db::SymbolIdRange;
use crate::symbol_db::SymbolStrength;
use crate::symbol_db::Visibility;
use crate::timing_phase;
use crate::value_flags::AtomicPerSymbolFlags;
use crate::value_flags::PerSymbolFlags;
use crate::value_flags::ValueFlags;
use crate::verbose_timing_phase;
use atomic_take::AtomicTake;
use crossbeam_queue::ArrayQueue;
use crossbeam_queue::SegQueue;
use object::SectionIndex;
use rayon::Scope;
use rayon::iter::IndexedParallelIterator;
use rayon::iter::IntoParallelIterator;
use rayon::iter::IntoParallelRefIterator;
use rayon::iter::IntoParallelRefMutIterator;
use rayon::iter::ParallelIterator;
use std::hash::BuildHasher as _;
use std::mem::take;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

pub(crate) struct Resolver<'data, P: Platform> {
    comdat: crate::comdat::Selection<'data>,
    undefined_symbols: Vec<UndefinedSymbol<'data>>,
    pub(crate) resolved_groups: Vec<ResolvedGroup<'data, P>>,
}

impl<'data, P: Platform> Resolver<'data, P> {
    pub(crate) fn begin_lto_output(&mut self, first_group: usize) {
        self.comdat.begin_lto_output(first_group);
    }

    /// Resolves undefined symbols. In the process of resolving symbols, we decide which archive
    /// entries to load. Some symbols may not have definitions, in which case we'll note those for
    /// later processing. Can be called multiple times with additional groups having been added to
    /// the SymbolDb in between.
    ///
    /// Extra roots are selected definitions whose defining objects must be loaded. They are also
    /// marked as having non-IR references so LTO preserves them.
    pub(crate) fn resolve_symbols_and_select_archive_entries(
        &mut self,
        symbol_db: &mut SymbolDb<'data, P>,
        per_symbol_flags: &mut PerSymbolFlags,
        extra_roots: &[SymbolId],
    ) -> Result {
        resolve_symbols_and_select_archive_entries(self, symbol_db, per_symbol_flags, extra_roots)
    }

    /// For all regular objects that we've decided to load, decide what to do with each section.
    /// Canonicalises undefined symbols. Some undefined symbols might be able to become defined if
    /// we can identify them as start/stop symbols for which we found a custom section with the
    /// appropriate name.
    pub(crate) fn resolve_sections_and_canonicalise_undefined(
        mut self,
        symbol_db: &mut SymbolDb<'data, P>,
        per_symbol_flags: &mut PerSymbolFlags,
        output_sections: &mut OutputSections<'data, P>,
        layout_rules: &LayoutRules<'data>,
    ) -> Result<Vec<ResolvedGroup<'data, P>>> {
        timing_phase!("Section resolution");
        symbol_db.release_alternatives();

        resolve_sections(&mut self.resolved_groups, symbol_db, layout_rules)?;

        assign_section_ids(
            &mut self.resolved_groups,
            &mut symbol_db.section_part_ids,
            output_sections,
            symbol_db.args,
            symbol_db.herd,
        );

        let start_stop_sections =
            P::NEEDS_START_STOP_SECTION_GC.then(|| output_sections.new_section_map());
        let mut syn = symbol_db.new_synthetic_symbols_group(start_stop_sections);

        // Apply -Ttext/-Tdata/-Tbss (and --section-start) overrides to built-in sections.
        output_sections.apply_section_start_overrides(symbol_db.args);

        canonicalise_undefined_symbols(
            self.undefined_symbols,
            output_sections,
            &self.resolved_groups,
            symbol_db,
            per_symbol_flags,
            &mut syn,
        );

        if symbol_db.args.should_output_partial_object() {
            for group in &self.resolved_groups {
                for file in &group.files {
                    let ResolvedFile::Object(object) = file else {
                        continue;
                    };
                    for section_group in &object.section_groups.groups {
                        if !object
                            .section_groups
                            .is_discarded(section_group.index.into())
                        {
                            per_symbol_flags.set_flag(
                                symbol_db.definition(
                                    object
                                        .common
                                        .symbol_id_range
                                        .input_to_id(section_group.signature_symbol),
                                ),
                                ValueFlags::GROUP_SIGNATURE,
                            );
                        }
                    }
                }
            }
        }

        populate_start_stop_sections(
            &self.resolved_groups,
            &symbol_db.section_part_ids,
            output_sections,
            symbol_db.args,
            &mut syn,
        );

        self.resolved_groups.push(ResolvedGroup {
            files: vec![ResolvedFile::SyntheticSymbols(syn)],
        });

        Ok(self.resolved_groups)
    }
}

fn resolve_symbols_and_select_archive_entries<'data, P: Platform>(
    resolver: &mut Resolver<'data, P>,
    symbol_db: &mut SymbolDb<'data, P>,
    per_symbol_flags: &mut PerSymbolFlags,
    extra_roots: &[SymbolId],
) -> Result {
    timing_phase!("Resolve symbols");

    // Note, this is the total number of objects including those that we might have processed in
    // previous calls. This is just an upper bound on how many objects might need to be loaded. We
    // can't just count the objects in the new groups because we might end up loading some of the
    // objects from earlier groups.
    let num_regular_objects = symbol_db.num_regular_objects();
    let num_lto_objects = symbol_db.num_lto_objects();
    if num_regular_objects == 0 && num_lto_objects == 0 {
        bail!("no input files");
    }

    let mut symbol_definitions = symbol_db.take_definitions();
    let mut symbol_definitions_slice: &mut [SymbolId] = symbol_definitions.as_mut();

    let mut definitions_per_group_and_file = Vec::new();
    definitions_per_group_and_file.resize_with(symbol_db.groups.len(), Vec::new);

    let outputs = {
        verbose_timing_phase!("Allocate outputs store");
        Outputs::new(num_regular_objects, num_lto_objects)
    };

    let mut initial_work = Vec::new();

    {
        verbose_timing_phase!("Resolution setup");

        let pre_existing_groups = resolver.resolved_groups.len();
        let new_groups = &symbol_db.groups[pre_existing_groups..];

        for (group, definitions_out_per_file) in resolver
            .resolved_groups
            .iter()
            .zip(&mut definitions_per_group_and_file)
        {
            *definitions_out_per_file = group
                .files
                .iter()
                .map(|file| {
                    let definitions = symbol_definitions_slice
                        .split_off_mut(..file.symbol_id_range().len())
                        .unwrap();

                    if matches!(file, ResolvedFile::NotLoaded(_)) {
                        AtomicTake::new(definitions)
                    } else {
                        AtomicTake::empty()
                    }
                })
                .collect();
        }

        resolver.resolved_groups.extend(
            new_groups
                .iter()
                .zip(&mut definitions_per_group_and_file[pre_existing_groups..])
                .map(|(group, definitions_out_per_file)| {
                    resolve_group(
                        group,
                        &mut initial_work,
                        definitions_out_per_file,
                        &mut symbol_definitions_slice,
                        symbol_db,
                        &outputs,
                    )
                }),
        );
    };

    let atomic_per_symbol_flags = per_symbol_flags.borrow_atomic();

    let resources = ResolutionResources {
        definitions_per_file: &definitions_per_group_and_file,
        symbol_db,
        outputs: &outputs,
        per_symbol_flags: &atomic_per_symbol_flags,
    };

    rayon::in_place_scope(|scope| {
        for &symbol in extra_roots {
            resources
                .per_symbol_flags
                .get_atomic(symbol)
                .or_assign(ValueFlags::HAS_NON_IR_REF);

            resources.try_request_file_id(symbol_db.file_id_for_symbol(symbol), scope);
        }

        initial_work.into_par_iter().for_each(|work_item| {
            process_object(work_item, &resources, scope);
        });
    });

    gather_loaded_objects(resolver, &outputs);
    resolver.comdat.select(
        &mut resolver.resolved_groups,
        drain_queue(&outputs.section_groups),
        symbol_db,
    )?;

    load_deferred_weak_definitions(&resources, resolver)?;

    {
        verbose_timing_phase!("Drop definitions_per_group_and_file");
        drop(definitions_per_group_and_file);
    }

    symbol_db.restore_definitions(symbol_definitions);

    if let Some(e) = outputs.errors.pop() {
        return Err(e);
    }

    resolver.undefined_symbols.extend(outputs.undefined_symbols);

    Ok(())
}

fn resolve_group<'data, 'definitions, P: Platform>(
    group: &Group<'data, P>,
    initial_work_out: &mut Vec<LoadObjectSymbolsRequest<'definitions>>,
    definitions_out_per_file: &mut Vec<AtomicTake<&'definitions mut [SymbolId]>>,
    symbol_definitions_slice: &mut &'definitions mut [SymbolId],
    symbol_db: &SymbolDb<'data, P>,
    outputs: &Outputs<'data, P>,
) -> ResolvedGroup<'data, P> {
    let start_defs_len = symbol_definitions_slice.len();

    let resolved_group = match group {
        Group::Prelude(prelude) => {
            let definitions_out = symbol_definitions_slice
                .split_off_mut(..prelude.symbol_definitions.len())
                .unwrap();

            work_items_do(
                PRELUDE_FILE_ID,
                definitions_out,
                symbol_db,
                outputs,
                |work_item| {
                    initial_work_out.push(work_item);
                },
            );

            definitions_out_per_file.push(AtomicTake::empty());

            ResolvedGroup {
                files: vec![ResolvedFile::Prelude(ResolvedPrelude {
                    symbol_definitions: prelude.symbol_definitions.clone(),
                })],
            }
        }
        Group::Objects(parsed_input_objects) => {
            definitions_out_per_file.reserve(parsed_input_objects.len());

            let files = parsed_input_objects
                .iter()
                .map(|s| {
                    let definitions_out = symbol_definitions_slice
                        .split_off_mut(..s.symbol_id_range.len())
                        .unwrap();

                    if s.is_optional() {
                        definitions_out_per_file.push(AtomicTake::new(definitions_out));
                    } else {
                        work_items_do(
                            s.file_id,
                            definitions_out,
                            symbol_db,
                            outputs,
                            |work_item| {
                                initial_work_out.push(work_item);
                            },
                        );
                        definitions_out_per_file.push(AtomicTake::empty());
                    }

                    ResolvedFile::NotLoaded(NotLoaded {
                        symbol_id_range: s.symbol_id_range,
                        section_id_range: s.section_id_range,
                    })
                })
                .collect();

            ResolvedGroup { files }
        }
        Group::StubLibraries(stubs) => {
            let files = stubs
                .iter()
                .map(|stub| {
                    symbol_definitions_slice
                        .split_off_mut(..stub.symbol_id_range.len())
                        .unwrap();
                    definitions_out_per_file.push(AtomicTake::empty());
                    ResolvedFile::StubLibrary(ResolvedStubLibrary {
                        input: stub.input,
                        file_id: stub.file_id,
                        symbol_id_range: stub.symbol_id_range,
                        // TODO: Consider alternative to cloning this.
                        defined_symbols: stub.defined_symbols.clone(),
                    })
                })
                .collect();

            ResolvedGroup { files }
        }
        Group::LinkerScripts(scripts) => {
            let files = scripts
                .iter()
                .map(|s| {
                    let definitions_out = symbol_definitions_slice
                        .split_off_mut(..s.symbol_id_range.len())
                        .unwrap();

                    definitions_out_per_file.push(AtomicTake::empty());

                    initial_work_out.push(LoadObjectSymbolsRequest {
                        file_id: s.file_id,
                        symbol_start_offset: 0,
                        definitions_out,
                    });

                    ResolvedFile::LinkerScript(ResolvedLinkerScript {
                        input: s.parsed.input,
                        file_id: s.file_id,
                        symbol_id_range: s.symbol_id_range,
                        // TODO: Consider alternative to cloning this.
                        symbol_definitions: s.parsed.symbol_defs.clone(),
                    })
                })
                .collect();

            ResolvedGroup { files }
        }
        Group::SyntheticSymbols(syn) => {
            symbol_definitions_slice
                .split_off_mut(..syn.symbol_id_range.len())
                .unwrap();

            definitions_out_per_file.push(AtomicTake::empty());

            ResolvedGroup {
                files: vec![ResolvedFile::SyntheticSymbols(ResolvedSyntheticSymbols {
                    file_id: syn.file_id,
                    start_symbol_id: syn.symbol_id_range.start(),
                    symbol_definitions: Vec::new(),
                    start_stop_sections: None,
                })],
            }
        }
        Group::LtoInputs(lto_objects) => ResolvedGroup {
            files: lto_objects
                .iter()
                .map(|o| {
                    let definitions_out = symbol_definitions_slice
                        .split_off_mut(..o.symbol_id_range.len())
                        .unwrap();

                    if o.is_optional() {
                        definitions_out_per_file.push(AtomicTake::new(definitions_out));
                    } else {
                        work_items_do(
                            o.file_id,
                            definitions_out,
                            symbol_db,
                            outputs,
                            |work_item| {
                                initial_work_out.push(work_item);
                            },
                        );
                        definitions_out_per_file.push(AtomicTake::empty());
                    }

                    ResolvedFile::NotLoaded(NotLoaded {
                        symbol_id_range: o.symbol_id_range,
                        section_id_range: o.section_id_range,
                    })
                })
                .collect(),
        },
    };

    // Every call to this function must consume a number of definitions equal to the group's symbol
    // count, otherwise subsequent calls will end up writing to the wrong part of the slice.
    let taken = start_defs_len - symbol_definitions_slice.len();
    assert_eq!(
        taken,
        group.num_symbols(),
        "resolve_group({group}) took incorrect number of symbol defs"
    );

    resolved_group
}

fn resolve_sections<'data, P: Platform>(
    groups: &mut [ResolvedGroup<'data, P>],
    symbol_db: &mut SymbolDb<'data, P>,
    layout_rules: &LayoutRules<'data>,
) -> Result {
    timing_phase!("Resolve sections");

    let loaded_metrics: LoadedMetrics = Default::default();
    let herd = symbol_db.herd;

    let group_section_counts: Vec<usize> = groups
        .iter()
        .map(|group| {
            group
                .files
                .iter()
                .map(|f| match f {
                    ResolvedFile::Object(obj) => obj.section_id_range.len(),
                    ResolvedFile::NotLoaded(n) => n.section_id_range.len(),
                    _ => 0,
                })
                .sum()
        })
        .collect();

    let mut section_part_ids = Vec::with_capacity(symbol_db.next_input_section_id.as_usize());

    let mut section_part_ids_writer = sharded_vec_writer::VecWriter::new(&mut section_part_ids);
    let mut per_group_section_writers =
        section_part_ids_writer.take_shards(group_section_counts.into_iter());

    let error_builder = Mutex::new(error::MultiErrorBuilder::new());
    groups
        .par_iter_mut()
        .zip(per_group_section_writers.par_iter_mut())
        .try_for_each_init(
            || herd.get(),
            |allocator,
             (group, shard): (
                &mut ResolvedGroup<'data, P>,
                &mut sharded_vec_writer::Shard<PartId>,
            )|
             -> Result {
                verbose_timing_phase!("Resolve group sections");

                for file in &mut group.files {
                    match file {
                        ResolvedFile::Object(obj) => {
                            let (sections, part_ids) = resolve_sections_for_object(
                                &mut *obj,
                                symbol_db.args,
                                symbol_db.incremental,
                                allocator,
                                &loaded_metrics,
                                layout_rules,
                                &error_builder,
                            )?;
                            obj.sections = sections;
                            for part_id in part_ids {
                                shard.push(part_id);
                            }
                            obj.relocations = obj.common.object.parse_relocations()?;
                        }
                        ResolvedFile::NotLoaded(n) => {
                            for _ in 0..n.section_id_range.len() {
                                shard.push(crate::part_id::UNMAPPED);
                            }
                        }
                        _ => {}
                    }
                }
                Ok(())
            },
        )?;
    let errors: error::MultiErrorBuilder = take(&mut error_builder.lock().unwrap());
    errors.emit_errors_if_any()?;

    for shard in per_group_section_writers {
        section_part_ids_writer.return_shard(shard);
    }

    symbol_db.section_part_ids = section_part_ids;

    loaded_metrics.log();

    Ok(())
}

const MAX_SYMBOLS_PER_WORK_ITEM: usize = 5000;

/// A request to load a chunk of symbols from an object.
struct LoadObjectSymbolsRequest<'definitions> {
    /// The ID of the object to load.
    file_id: FileId,

    symbol_start_offset: usize,

    /// The symbol resolutions for the object to be loaded that should be written to when we load
    /// the object.
    definitions_out: &'definitions mut [SymbolId],
}

#[derive(Default)]
pub(crate) struct LoadedMetrics {
    pub(crate) loaded_bytes: AtomicUsize,
    pub(crate) loaded_compressed_bytes: AtomicUsize,
    pub(crate) decompressed_bytes: AtomicUsize,
}

impl LoadedMetrics {
    fn log(&self) {
        let loaded_bytes = self.loaded_bytes.load(Ordering::Relaxed);
        let loaded_compressed_bytes = self.loaded_compressed_bytes.load(Ordering::Relaxed);
        let decompressed_bytes = self.decompressed_bytes.load(Ordering::Relaxed);
        tracing::debug!(target: "metrics", loaded_bytes, loaded_compressed_bytes, decompressed_bytes, "input_sections");
    }
}

pub(crate) struct ResolutionResources<'data, 'scope, P: Platform> {
    definitions_per_file: &'scope Vec<Vec<AtomicTake<&'scope mut [SymbolId]>>>,
    symbol_db: &'scope SymbolDb<'data, P>,
    outputs: &'scope Outputs<'data, P>,
    per_symbol_flags: &'scope AtomicPerSymbolFlags<'scope>,
}

impl<'scope, 'data, P: Platform> ResolutionResources<'data, 'scope, P> {
    /// Request loading of `file_id` if it hasn't already been requested.
    #[inline(always)]
    fn try_request_file_id(&'scope self, file_id: FileId, scope: &Scope<'scope>) {
        let definitions_group = &self.definitions_per_file[file_id.group()];

        let Some(atomic_take) = &definitions_group.get(file_id.file()) else {
            // A group from a previous resolution batch. Assume that the relevant file was already
            // loaded.
            return;
        };

        // Do a read before we call `take`. Reads are cheaper, so this is an optimisation that
        // reduces the need for exclusive access to the cache line.
        if atomic_take.is_taken() {
            // The definitions have previously been taken indicating that this file has already been
            // processed, nothing more to do.
            return;
        }

        let Some(definitions_out) = atomic_take.take() else {
            // Another thread just beat us to it.
            return;
        };

        work_items_do(
            file_id,
            definitions_out,
            self.symbol_db,
            self.outputs,
            |work_item| {
                scope.spawn(|scope| {
                    process_object(work_item, self, scope);
                });
            },
        );
    }

    fn is_requested(&self, file_id: FileId) -> bool {
        self.definitions_per_file[file_id.group()]
            .get(file_id.file())
            .is_none_or(AtomicTake::is_taken)
    }

    fn defers_load(
        &self,
        file_id: FileId,
        hash: u64,
        versioned: bool,
        symbol_id: SymbolId,
    ) -> bool {
        let SequencedInput::Object(object) = self.symbol_db.file(file_id) else {
            return false;
        };

        object.is_optional()
            && !object.is_dynamic()
            && !self.is_requested(file_id)
            && object.input_symbol_strength(symbol_id) == SymbolStrength::Weak
            && !self
                .symbol_db
                .alternative_definitions(hash, versioned, symbol_id)
                .is_empty()
    }

    fn request_symbol_file(
        &'scope self,
        name: &PreHashedSymbolName,
        symbol_id: SymbolId,
        scope: &Scope<'scope>,
    ) {
        let file_id = self.symbol_db.file_id_for_symbol(symbol_id);
        let (hash, versioned) = match name {
            PreHashedSymbolName::Unversioned(n) => (n.hash(), false),
            PreHashedSymbolName::Versioned(n) => (n.hash(), true),
        };
        if self.defers_load(file_id, hash, versioned, symbol_id) {
            self.outputs.deferred_loads.push(DeferredLoad {
                hash,
                versioned,
                definition: symbol_id,
            });
        } else {
            self.try_request_file_id(file_id, scope);
        }
    }

    fn handle_result(&self, result: Result) {
        if let Err(error) = result {
            let _ = self.outputs.errors.push(error);
        }
    }
}

fn work_items_do<'definitions, 'data, P: Platform>(
    file_id: FileId,
    mut definitions_out: &'definitions mut [SymbolId],
    symbol_db: &SymbolDb<'data, P>,
    outputs: &Outputs<'data, P>,
    mut request_callback: impl FnMut(LoadObjectSymbolsRequest<'definitions>),
) {
    match &symbol_db.groups[file_id.group()] {
        Group::Objects(parsed_input_objects) => {
            let obj = &parsed_input_objects[file_id.file()];
            let common = ResolvedCommon::new(obj);
            let resolved_object =
                if let Some(dynamic_tag_values) = obj.parsed.object.dynamic_tag_values() {
                    ResolvedFile::Dynamic(ResolvedDynamic::new(common, dynamic_tag_values))
                } else {
                    ResolvedFile::Object(ResolvedObject::new(common, obj.section_id_range))
                };
            // Push won't fail because we allocated enough space for all the objects.
            outputs.loaded.push(resolved_object).unwrap();
        }
        Group::StubLibraries(_) => {}
        #[cfg(feature = "lto")]
        Group::LtoInputs(lto_objects) => {
            let obj = &lto_objects[file_id.file()];
            // Push won't fail because we allocated enough space for all the LTO objects.
            outputs
                .loaded_lto_objects
                .push(ResolvedLtoInput {
                    comdat_discarded: Vec::new(),
                    file_id: obj.file_id,
                    symbol_id_range: obj.symbol_id_range,
                    section_id_range: obj.section_id_range,
                })
                .unwrap();

            request_callback(LoadObjectSymbolsRequest {
                file_id,
                symbol_start_offset: 0,
                definitions_out,
            });
            return;
        }
        _ => {}
    }

    let chunk_size = match &symbol_db.groups[file_id.group()] {
        Group::Objects(_) => MAX_SYMBOLS_PER_WORK_ITEM,
        _ => definitions_out.len(),
    };

    let mut symbol_start_offset = 0;
    loop {
        let len = chunk_size.min(definitions_out.len());
        let chunk_definitions_out = definitions_out.split_off_mut(..len).unwrap();

        let work_item = LoadObjectSymbolsRequest {
            file_id,
            definitions_out: chunk_definitions_out,
            symbol_start_offset,
        };
        request_callback(work_item);

        symbol_start_offset += len;
        if definitions_out.is_empty() {
            break;
        }
    }
}

#[derive(Debug)]
pub(crate) struct ResolvedGroup<'data, P: Platform> {
    pub(crate) files: Vec<ResolvedFile<'data, P>>,
}

#[derive(Debug)]
pub(crate) enum ResolvedFile<'data, P: Platform> {
    NotLoaded(NotLoaded),
    Prelude(ResolvedPrelude<'data, P>),
    Object(ResolvedObject<'data, P>),
    Dynamic(ResolvedDynamic<'data, P>),
    StubLibrary(ResolvedStubLibrary<'data>),
    LinkerScript(ResolvedLinkerScript<'data, P>),
    SyntheticSymbols(ResolvedSyntheticSymbols<'data, P>),
    #[cfg_attr(not(feature = "lto"), allow(dead_code))]
    LtoInput(ResolvedLtoInput),
}

#[derive(Debug)]
pub(crate) struct NotLoaded {
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) section_id_range: SectionIdRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IcfLeader {
    pub(crate) file_id: FileId,
    pub(crate) section_index: InputSectionIndex,
}

/// A section, but where we may or may not yet have decided to load it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SectionSlot {
    /// We've decided that this section won't be loaded.
    Discard,

    /// The section hasn't been loaded yet, but may be loaded if it's referenced.
    Unloaded(UnloadedSection),

    /// The section had the retain bit set, so must be loaded.
    MustLoad(UnloadedSection),

    /// We've already loaded the section.
    Loaded(crate::layout::Section),

    /// Folded into an identical leader section by ICF.
    IcfFolded(IcfLeader),

    /// As for `Loaded`, but responsibility for allocating and writing the section is held by the
    /// epilogue due to being part of a sorted section.
    Sorted(crate::layout::SortedSection),

    /// The section contains frame data, e.g. .eh_frame or equivalent.
    FrameData(object::SectionIndex),

    /// The section contains initializer function pointers that are processed by the platform.
    InitFunc(object::SectionIndex),

    /// The section contains compact unwind information on Mach-O platform.
    CompactUnwind(object::SectionIndex),

    /// The section is a string-merge section.
    MergeStrings(StringMergeSectionSlot),

    // Debug info in a group containing allocatable sections follows the group's liveness.
    UnloadedDebugInfo {
        must_load: bool,
        needs_sorting: bool,
    },

    // Loaded section with debug info content.
    LoadedDebugInfo(crate::layout::Section),

    /// A section with a unique name that is passed through from input to output without merging
    /// with other input sections. Created after group layout finalisation.
    PartialLinkSingleton(crate::layout::PartialLinkSingleton),

    // GNU property section (.note.gnu.property)
    NoteGnuProperty(object::SectionIndex),

    // RISC-V attributes section (.riscv.attributes)
    RiscvVAttributes(object::SectionIndex),

    // AArch64 build attributes section (.ARM.attributes)
    AArch64Attributes(object::SectionIndex),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct UnloadedSection {
    /// The index of the last FDE for this section. Previous FDEs will be linked from this.
    pub(crate) last_frame_index: Option<FrameIndex>,

    /// Whether the section has a name that makes it eligible for generation of __start_ / __stop_
    /// symbols. In particular, the name of the section doesn't start with a ".".
    pub(crate) start_stop_eligible: bool,

    pub(crate) sort_kind: crate::layout_rules::SortKind,
}

impl UnloadedSection {
    fn new() -> Self {
        Self {
            last_frame_index: None,
            start_stop_eligible: false,
            sort_kind: crate::layout_rules::SortKind::None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedPrelude<'data, P: Platform> {
    pub(crate) symbol_definitions: Vec<InternalSymDefInfo<'data, P>>,
}

/// Resolved state common to dynamic and regular objects.
#[derive(Debug)]
pub(crate) struct ResolvedCommon<'data, P: Platform> {
    pub(crate) input: InputRef<'data>,
    pub(crate) object: &'data P::File<'data>,
    pub(crate) file_id: FileId,
    pub(crate) symbol_id_range: SymbolIdRange,
}
#[derive(Debug, Clone)]
pub(crate) struct ScriptSortedSectionDetail {
    pub(crate) index: InputSectionIndex,
    pub(crate) sort_kind: crate::layout_rules::SortKind,
}

#[derive(Debug)]
pub(crate) struct ResolvedObject<'data, P: Platform> {
    pub(crate) common: ResolvedCommon<'data, P>,
    pub(crate) section_id_range: SectionIdRange,

    pub(crate) section_groups: crate::comdat::ObjectSectionGroups<'data>,
    pub(crate) sections: Vec<SectionSlot>,
    pub(crate) relocations: P::RelocationSections,

    pub(crate) string_merge_extras: Vec<StringMergeSectionExtra<'data>>,

    /// Details about each custom section that is defined in this object.
    custom_sections: Vec<CustomSectionDetails<'data, P>>,

    init_fini_sections: Vec<InitFiniSectionDetail>,

    pub(crate) script_sorted_sections: Vec<ScriptSortedSectionDetail>,

    /// Total size including reserved padding of all executable input sections. Used to determine
    /// early-on if we can be sure that thunks won't be needed.
    pub(crate) executable_bytes: u64,

    pub(crate) format_specific: P::ResolvedObjectExt<'data>,
}

#[derive(Debug)]
pub(crate) struct ResolvedDynamic<'data, P: Platform> {
    pub(crate) common: ResolvedCommon<'data, P>,
    dynamic_tag_values: P::DynamicTagValues<'data>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedStubLibrary<'data> {
    pub(crate) input: InputRef<'data>,
    pub(crate) file_id: FileId,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) defined_symbols: DefinedStubLibrary<'data>,
}

#[derive(Debug)]
pub(crate) struct ResolvedLinkerScript<'data, P: Platform> {
    pub(crate) input: InputRef<'data>,
    pub(crate) file_id: FileId,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) symbol_definitions: Vec<InternalSymDefInfo<'data, P>>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedSyntheticSymbols<'data, P: Platform> {
    pub(crate) file_id: FileId,
    pub(crate) start_symbol_id: SymbolId,
    pub(crate) symbol_definitions: Vec<InternalSymDefInfo<'data, P>>,
    pub(crate) start_stop_sections: Option<OutputSectionMap<Vec<StartStopCandidate<P>>>>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StartStopCandidate<P: Platform> {
    pub(crate) file_id: FileId,
    pub(crate) gc_unit: P::GcUnit,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedLtoInput {
    #[cfg_attr(not(feature = "lto"), allow(dead_code))]
    pub(crate) comdat_discarded: Vec<bool>,
    pub(crate) file_id: FileId,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) section_id_range: SectionIdRange,
}

fn assign_section_ids<'data, P: Platform>(
    resolved: &mut [ResolvedGroup<'data, P>],
    section_part_ids: &mut [PartId],
    output_sections: &mut OutputSections<'data, P>,
    args: &P::Args,
    herd: &'data bumpalo_herd::Herd,
) {
    timing_phase!("Assign section IDs");

    // An optimised path for partial linking to avoid allocating too many OutputSectionIds. We skip
    // this if there are any linker scripts, since there are too many ways they could mess up our
    // assumptions.
    if args.should_output_partial_object()
        && !resolved.iter().any(|group| {
            group
                .files
                .iter()
                .any(|file| matches!(file, ResolvedFile::LinkerScript(_)))
        })
    {
        return assign_section_ids_partial(resolved, section_part_ids, output_sections, args);
    }

    let allocator = herd.get();

    for group in resolved.iter_mut() {
        for file in &mut group.files {
            if let ResolvedFile::Object(s) = file {
                let obj_part_ids = &mut section_part_ids[s.section_id_range.as_usize()];

                for custom in &s.custom_sections {
                    let Ok(input_header) = s.common.object.section(custom.index.into()) else {
                        continue;
                    };
                    if args.emit_relocs() && (input_header.is_rela() || input_header.is_rel()) {
                        let Some(target_sec_idx) = input_header.relocation_target() else {
                            obj_part_ids[custom.index.as_usize()] = part_id::UNMAPPED;
                            continue;
                        };
                        let Some(target_output_sec_id) = (match s.sections.get(target_sec_idx.0) {
                            Some(SectionSlot::FrameData(..)) => P::EH_FRAME_SECTION_ID,
                            _ => obj_part_ids
                                .get(target_sec_idx.0)
                                .copied()
                                .filter(|&part_id| part_id != part_id::UNMAPPED)
                                .map(|part_id| part_id.output_section_id::<P>()),
                        }) else {
                            obj_part_ids[custom.index.as_usize()] = part_id::UNMAPPED;
                            continue;
                        };
                        let primary_target_sec_id =
                            output_sections.primary_output_section(target_output_sec_id);
                        let Some(primary_target_name) = output_sections.name(primary_target_sec_id)
                        else {
                            obj_part_ids[custom.index.as_usize()] = part_id::UNMAPPED;
                            continue;
                        };

                        let prefix: &[u8] = if input_header.is_rel() {
                            b".rel"
                        } else {
                            b".rela"
                        };
                        let mut full_name =
                            Vec::with_capacity(prefix.len() + primary_target_name.bytes().len());
                        full_name.extend_from_slice(prefix);
                        full_name.extend_from_slice(primary_target_name.bytes());
                        let name_bytes: &'data [u8] = allocator.alloc_slice_copy(&full_name);

                        let Some(identity) = P::section_identity_from_name(SectionName(name_bytes))
                        else {
                            obj_part_ids[custom.index.as_usize()] = part_id::UNMAPPED;
                            continue;
                        };

                        let section_id = output_sections.get_or_create_named_section(
                            identity,
                            custom.alignment,
                            None,
                            None,
                            None,
                            Vec::new(),
                            None,
                            false,
                        );

                        let rela_part_id = section_id.part_id::<P>(custom.alignment);

                        obj_part_ids[custom.index.as_usize()] = rela_part_id;
                    } else {
                        obj_part_ids[custom.index.as_usize()] =
                            output_sections.get_or_create_custom_section_part(args, custom);
                    }
                }

                apply_init_fini_secondaries(
                    &s.init_fini_sections,
                    s.sections.as_slice(),
                    obj_part_ids,
                    output_sections,
                );

                P::apply_special_section_secondaries(
                    &s.format_specific,
                    s.sections.as_slice(),
                    obj_part_ids,
                    output_sections,
                );
            }
        }
    }
}

fn check_orphan_placement<P: Platform>(
    args: &P::Args,
    input_file: &impl std::fmt::Display,
    section: &[u8],
) -> Result<bool> {
    match args.orphan_handling() {
        OrphanHandling::Place => {}
        OrphanHandling::Discard => return Ok(true),
        OrphanHandling::Warn => {
            args.warning(format!(
                "orphan section '{}' from '{input_file}' being placed in section '{0}'",
                String::from_utf8_lossy(section),
            ));
        }
        OrphanHandling::Error => {
            bail!(
                "unplaced orphan section '{}' from '{input_file}'",
                String::from_utf8_lossy(section)
            );
        }
    }
    Ok(false)
}

fn populate_start_stop_sections<'data, P: Platform>(
    resolved: &[ResolvedGroup<'data, P>],
    section_part_ids: &[PartId],
    output_sections: &OutputSections<'data, P>,
    args: &P::Args,
    syn: &mut ResolvedSyntheticSymbols<'data, P>,
) {
    if !P::NEEDS_START_STOP_SECTION_GC || !args.should_gc_sections() {
        return;
    }

    let mut referenced_sections = output_sections.new_section_map::<bool>();
    let mut has_referenced_sections = false;

    for definition in &syn.symbol_definitions {
        if let Some(section_id) = definition.section_id() {
            *referenced_sections.get_mut(section_id) = true;
            has_referenced_sections = true;
        }
    }

    if !has_referenced_sections {
        return;
    }

    let start_stop_sections = syn.start_stop_sections.as_mut().unwrap();
    for group in resolved {
        for file in &group.files {
            let ResolvedFile::Object(s) = file else {
                continue;
            };

            let obj_part_ids = &section_part_ids[s.section_id_range.as_usize()];

            for custom_section in &s.custom_sections {
                let section_index = object::SectionIndex::from(custom_section.index);

                let SectionSlot::Unloaded(unloaded) = s.sections[section_index.0] else {
                    continue;
                };

                if !unloaded.start_stop_eligible {
                    continue;
                }

                let section_id = obj_part_ids[section_index.0].output_section_id::<P>();
                if !*referenced_sections.get(section_id) {
                    continue;
                }

                let gc_unit = P::gc_unit_for_section(section_index);

                start_stop_sections
                    .get_mut(section_id)
                    .push(StartStopCandidate {
                        file_id: s.common.file_id,
                        gc_unit,
                    });
            }
        }
    }
}

fn assign_section_ids_partial<'data, P: Platform>(
    resolved: &mut [ResolvedGroup<'data, P>],
    section_part_ids: &mut [PartId],
    output_sections: &mut OutputSections<'data, P>,
    args: &<P as Platform>::Args,
) {
    // Where two or more input sections have the same name, we assign OutputSectionIds as per normal
    // so that those input sections can be correctly merged. For input sections with unique names,
    // no merging is needed, so we handle those separately so as to avoid the overheads associated
    // with an extra OutputSectionId.

    let singletons_id: OutputSectionId = P::PARTIAL_SINGLETONS_ID
        .expect("Tried to do partial linking on platform that doesn't support it");

    let num_buckets = args.common().available_threads.get();
    let per_group_buckets = resolved
        .par_iter()
        .map(|group| {
            let mut buckets = vec![Vec::new(); num_buckets];
            let hasher = foldhash::fast::FixedState::default();
            for file in &group.files {
                let ResolvedFile::Object(object) = file else {
                    continue;
                };
                for custom in &object.custom_sections {
                    if !is_partial_link_singleton_candidate(object, custom.index.into()) {
                        continue;
                    }
                    let hash = hasher.hash_one(custom.identity);
                    buckets[hash as usize % num_buckets].push((
                        PreHashed::new(custom.identity, hash),
                        object.section_id_range.input_to_id(custom.index.into()),
                        singletons_id.regular_part_id::<P>(custom.alignment),
                    ));
                }
            }
            buckets
        })
        .collect::<Vec<_>>();

    let singletons = (0..num_buckets)
        .into_par_iter()
        .map(|bucket| {
            let mut first_sections: PassThroughHashMap<SectionIdentity<P>, _> = Default::default();
            first_sections.reserve(
                per_group_buckets
                    .iter()
                    .map(|group| group[bucket].len())
                    .sum(),
            );
            for group in &per_group_buckets {
                for &(identity, section_id, part_id) in &group[bucket] {
                    first_sections
                        .entry(identity)
                        .and_modify(|first| *first = None)
                        .or_insert(Some((section_id, part_id)));
                }
            }
            first_sections.into_values().flatten().collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();

    for bucket in singletons {
        for (section_id, part_id) in bucket {
            section_part_ids[section_id.as_usize()] = part_id;
        }
    }

    // Allocate non-singleton sections.
    for group in resolved {
        for file in &group.files {
            if let ResolvedFile::Object(object) = file {
                let obj_part_ids = &mut section_part_ids[object.section_id_range.as_usize()];
                for custom in &object.custom_sections {
                    let part_id = &mut obj_part_ids[custom.index.as_usize()];
                    if *part_id != singletons_id.regular_part_id::<P>(custom.alignment) {
                        *part_id = output_sections.get_or_create_custom_section_part(args, custom);
                    }
                }
            }
        }
    }
}

fn is_partial_link_singleton_candidate<P: Platform>(
    object: &ResolvedObject<P>,
    section_index: SectionIndex,
) -> bool {
    // String merge sections and no-bits sections require special handling, so aren't eligible.
    !matches!(
        object.sections[section_index.0],
        SectionSlot::MergeStrings(_)
    ) && !object
        .common
        .object
        .section(section_index)
        .unwrap()
        .is_no_bits()
}

struct Outputs<'data, P: Platform> {
    /// Where we put objects once we've loaded them.
    loaded: ArrayQueue<ResolvedFile<'data, P>>,

    #[cfg(feature = "lto")]
    loaded_lto_objects: ArrayQueue<ResolvedLtoInput>,

    /// Any errors that we encountered.
    errors: ArrayQueue<Error>,

    section_groups: SegQueue<(FileId, Vec<crate::comdat::SectionGroup<'data>>)>,
    undefined_symbols: SegQueue<UndefinedSymbol<'data>>,
    deferred_loads: SegQueue<DeferredLoad>,
}

impl<'data, P: Platform> Outputs<'data, P> {
    #[allow(unused_variables)]
    fn new(num_regular_objects: usize, num_lto_objects: usize) -> Self {
        Self {
            loaded: ArrayQueue::new(num_regular_objects.max(1)),
            #[cfg(feature = "lto")]
            loaded_lto_objects: ArrayQueue::new(num_lto_objects.max(1)),
            errors: ArrayQueue::new(1),
            section_groups: SegQueue::new(),
            undefined_symbols: SegQueue::new(),
            deferred_loads: SegQueue::new(),
        }
    }
}

fn process_object<'scope, 'data: 'scope, 'definitions, P: Platform>(
    work_item: LoadObjectSymbolsRequest<'definitions>,
    resources: &'scope ResolutionResources<'data, 'scope, P>,
    scope: &Scope<'scope>,
) {
    let file_id = work_item.file_id;
    let definitions_out = work_item.definitions_out;

    match &resources.symbol_db.groups[file_id.group()] {
        Group::Prelude(prelude) => {
            verbose_timing_phase!("Resolve prelude symbols");

            load_prelude(prelude, definitions_out, resources, scope);
        }
        Group::Objects(parsed_input_objects) => {
            verbose_timing_phase!("Resolve object symbols");

            let obj = &parsed_input_objects[file_id.file()];
            if work_item.symbol_start_offset == 0 {
                resources.handle_result(
                    obj.parsed
                        .object
                        .section_groups()
                        .map(|section_groups| {
                            if !section_groups.is_empty() {
                                resources
                                    .outputs
                                    .section_groups
                                    .push((file_id, section_groups));
                            }
                        })
                        .with_context(|| format!("Failed to read section groups in {obj}")),
                );
            }

            resources.handle_result(
                resolve_symbols(
                    obj,
                    resources,
                    work_item.symbol_start_offset,
                    definitions_out,
                    scope,
                )
                .with_context(|| format!("Failed to resolve symbols in {obj}")),
            );
        }
        Group::StubLibraries(_) => {}
        Group::LinkerScripts(scripts) => {
            for script in scripts {
                for sym in &script.parsed.symbol_defs {
                    if let SymbolPlacement::Redirect(redirect) = &sym.placement {
                        load_symbols_in_redirect(resources, scope, redirect);
                    }
                }
            }
        }
        Group::SyntheticSymbols(_) => {}
        Group::LtoInputs(objects) => {
            let obj = &objects[file_id.file()];
            resources.handle_result(
                P::resolve_lto_symbols(obj, resources, definitions_out, scope)
                    .with_context(|| format!("Failed to resolve symbols in {obj}")),
            );
        }
    }
}

struct DeferredLoad {
    hash: u64,
    versioned: bool,
    definition: SymbolId,
}

fn drain_queue<T>(queue: &SegQueue<T>) -> Vec<T> {
    std::iter::from_fn(|| queue.pop()).collect()
}

fn gather_loaded_objects<'data, P: Platform>(
    resolver: &mut Resolver<'data, P>,
    outputs: &Outputs<'data, P>,
) {
    verbose_timing_phase!("Gather loaded objects");

    while let Some(obj) = outputs.loaded.pop() {
        let file_id = match &obj {
            ResolvedFile::Object(o) => o.common.file_id,
            ResolvedFile::Dynamic(o) => o.common.file_id,
            _ => unreachable!(),
        };
        resolver.resolved_groups[file_id.group()].files[file_id.file()] = obj;
    }

    #[cfg(feature = "lto")]
    while let Some(obj) = outputs.loaded_lto_objects.pop() {
        let file_id = obj.file_id;
        resolver.resolved_groups[file_id.group()].files[file_id.file()] =
            ResolvedFile::LtoInput(obj);
    }
}

fn beats_weak_archive_def<'data, P: Platform>(
    symbol_db: &SymbolDb<'data, P>,
    resolved: &[ResolvedGroup<'data, P>],
    symbol_id: SymbolId,
) -> bool {
    let file_id = symbol_db.file_id_for_symbol(symbol_id);
    if symbol_db.file(file_id).is_dynamic() {
        return false;
    }
    match &resolved[file_id.group()].files[file_id.file()] {
        ResolvedFile::Prelude(_)
        | ResolvedFile::LinkerScript(_)
        | ResolvedFile::SyntheticSymbols(_) => true,
        _ => !matches!(
            symbol_db.resolved_symbol_strength(symbol_id, resolved),
            SymbolStrength::Undefined | SymbolStrength::Weak
        ),
    }
}

/// GNU ld and lld only extract an archive member if the symbol is still undefined. Running in
/// rounds lets each pass see what the previous one loaded, independent of thread scheduling.
fn load_deferred_weak_definitions<'data, 'scope, P: Platform>(
    resources: &'scope ResolutionResources<'data, 'scope, P>,
    resolver: &mut Resolver<'data, P>,
) -> Result {
    loop {
        let mut requests = Vec::new();

        while let Some(deferred) = resources.outputs.deferred_loads.pop() {
            let symbol_db = resources.symbol_db;
            let file_id = symbol_db.file_id_for_symbol(deferred.definition);
            if resources.is_requested(file_id) {
                continue;
            }

            let overridden = symbol_db
                .alternative_definitions(deferred.hash, deferred.versioned, deferred.definition)
                .iter()
                .any(|&id| beats_weak_archive_def(symbol_db, &resolver.resolved_groups, id));

            if !overridden {
                requests.push(file_id);
            }
        }

        if requests.is_empty() {
            return Ok(());
        }

        rayon::in_place_scope(|scope| {
            for file_id in requests {
                resources.try_request_file_id(file_id, scope);
            }
        });

        gather_loaded_objects(resolver, resources.outputs);
        let section_groups = drain_queue(&resources.outputs.section_groups);
        if !section_groups.is_empty() {
            resolver.comdat.select(
                &mut resolver.resolved_groups,
                section_groups,
                resources.symbol_db,
            )?;
        }
    }
}

struct UndefinedSymbol<'data> {
    /// If we have a file ID here and that file is loaded, then the symbol is actually defined and
    /// this record can be ignored.
    ignore_if_loaded: Option<FileId>,
    name: PreHashedSymbolName<'data>,
    symbol_id: SymbolId,
}

fn load_prelude<'scope, 'data, P: Platform>(
    prelude: &crate::parsing::Prelude<P>,
    definitions_out: &mut [SymbolId],
    resources: &'scope ResolutionResources<'data, 'scope, P>,
    scope: &Scope<'scope>,
) {
    // The start symbol could be defined within an archive entry. If it is, then we need to load
    // it. We don't currently store the resulting SymbolId, but instead look it up again during
    // layout. Skip when there is no entry (e.g. Wasm `--no-entry`).
    if let Some(entry_name) = resources.symbol_db.entry_symbol_name() {
        let symbol_id = load_symbol_named(resources, &mut SymbolId::undefined(), entry_name, scope);

        if let Some(symbol_id) = symbol_id {
            resources
                .per_symbol_flags
                .get_atomic(symbol_id)
                .fetch_or(ValueFlags::HAS_NON_IR_REF);
        }
    }

    // Exact entries in a Mach-O exported-symbols list act as undefined roots. This causes an
    // archive member defining the symbol to be loaded. Unlike --undefined, these names don't need
    // synthetic prelude symbols because we diagnose missing definitions after resolution.
    for name in resources.symbol_db.required_export_symbols() {
        load_symbol_named(resources, &mut SymbolId::undefined(), name, scope);
    }

    // Wasm `--export`, `--export-if-defined`, and `-u` / `--undefined` names are archive
    // roots. `-u` does not export the symbol or keep it as a GC root.
    for name in resources.symbol_db.args.export_archive_root_names() {
        load_symbol_named(
            resources,
            &mut SymbolId::undefined(),
            name.as_bytes(),
            scope,
        );
    }

    // Try to resolve any symbols that the user requested be undefined (e.g. via --undefined). If an
    // object defines such a symbol, request that the object be loaded. Also, point our undefined
    // symbol record to the definition.
    for (def_info, definition_out) in prelude.symbol_definitions.iter().zip(definitions_out) {
        match &def_info.placement {
            SymbolPlacement::ForceUndefined => {
                if let Some(symbol_id) =
                    load_symbol_named(resources, definition_out, def_info.name, scope)
                {
                    // -u/--undefined creates a strong reference, import resolved due to it
                    // must be global regardless of how the shared object defines it.
                    resources
                        .per_symbol_flags
                        .get_atomic(symbol_id)
                        .or_assign(ValueFlags::GLOBAL_UNDEFINED_REF);
                }
            }
            SymbolPlacement::Redirect(redirect) => {
                load_symbols_in_redirect(resources, scope, redirect);
            }
            _ => {}
        }
    }
}

fn load_symbols_in_redirect<'data, 'scope, P: Platform>(
    resources: &'scope ResolutionResources<'data, 'scope, P>,
    scope: &Scope<'scope>,
    redirect: &crate::parsing::Redirect<'_>,
) {
    redirect.expression.visit_expressions(&mut |e| {
        let Expression::Symbol(target_name) = e else {
            return true;
        };
        let prehashed = UnversionedSymbolName::prehashed(target_name);
        if let Some(target_symbol_id) = resources.symbol_db.get_unversioned(&prehashed) {
            resources.request_symbol_file(
                &PreHashedSymbolName::Unversioned(prehashed),
                target_symbol_id,
                scope,
            );

            // Mark the target as having a non-IR reference. Without this, when the target is
            // defined in an LTO/IR input, the linker plugin would report the symbol as
            // `PrevailingDefIronly` and the LTO compiler would be free to DCE or internalize the
            // symbol, leaving the --defsym/script redirect with no resolution.
            resources
                .per_symbol_flags
                .get_atomic(target_symbol_id)
                .or_assign(ValueFlags::HAS_NON_IR_REF);
        }
        true
    });
}

fn load_symbol_named<'scope, 'data, P: Platform>(
    resources: &'scope ResolutionResources<'data, 'scope, P>,
    definition_out: &mut SymbolId,
    name: &[u8],
    scope: &Scope<'scope>,
) -> Option<SymbolId> {
    let prehashed = UnversionedSymbolName::prehashed(name);
    let symbol_id = resources.symbol_db.get_unversioned(&prehashed);

    if let Some(symbol_id) = symbol_id {
        *definition_out = symbol_id;

        resources.request_symbol_file(
            &PreHashedSymbolName::Unversioned(prehashed),
            symbol_id,
            scope,
        );
    }

    symbol_id
}

/// Where there are multiple references to undefined symbols with the same name, pick one reference
/// as the canonical one to which we'll refer. Where undefined symbols can be resolved to
/// __start/__stop symbols that refer to the start or stop of a custom section, collect that
/// information up and put it into `custom_start_stop_defs`.
fn canonicalise_undefined_symbols<'data, P: Platform>(
    mut undefined_symbols: Vec<UndefinedSymbol<'data>>,
    output_sections: &OutputSections<P>,
    groups: &[ResolvedGroup<'data, P>],
    symbol_db: &mut SymbolDb<'data, P>,
    per_symbol_flags: &mut PerSymbolFlags,
    custom_start_stop_defs: &mut ResolvedSyntheticSymbols<'data, P>,
) {
    timing_phase!("Canonicalise undefined symbols");

    let mut name_to_id: PassThroughHashMap<UnversionedSymbolName<'data>, SymbolId> =
        Default::default();

    let mut versioned_name_to_id: PassThroughHashMap<VersionedSymbolName<'data>, SymbolId> =
        Default::default();

    // Sort by symbol ID to ensure deterministic behaviour. We sort in reverse order so that LTO
    // outputs get higher priority than LTO inputs. This means that the canonical symbol ID for any
    // given name will be the one for the last file that refers to that symbol.
    undefined_symbols.sort_by_key(|u| usize::MAX - u.symbol_id.as_usize());

    for undefined in undefined_symbols {
        let is_defined = undefined.ignore_if_loaded.is_some_and(|file_id| {
            !matches!(
                groups[file_id.group()].files[file_id.file()],
                ResolvedFile::NotLoaded(_)
            )
        });

        if is_defined {
            // The archive entry that defined the symbol in question ended up being loaded, so the
            // weak symbol is defined after all.
            continue;
        }

        let referencing_file = symbol_db.file(symbol_db.file_id_for_symbol(undefined.symbol_id));
        let is_weak =
            referencing_file.input_symbol_strength(undefined.symbol_id) == SymbolStrength::Weak;
        let is_from_dynamic = referencing_file.is_dynamic();
        if is_weak {
            per_symbol_flags.set_flag(undefined.symbol_id, ValueFlags::UNDEFINED_WEAK);
        }

        let canonical_id = match undefined.name {
            PreHashedSymbolName::Unversioned(pre_hashed) => {
                match name_to_id.entry(pre_hashed) {
                    hashbrown::hash_map::Entry::Vacant(entry) => {
                        let symbol_id = allocate_start_stop_symbol_id(
                            pre_hashed,
                            symbol_db,
                            per_symbol_flags,
                            custom_start_stop_defs,
                            output_sections,
                        );

                        // We either make our undefined symbol dynamic, allowing the possibility
                        // that it might end up being defined at runtime, or we make it
                        // non-interposable, which means it'll remain null and even if it ends up
                        // defined at runtime, we won't use that definition. If the symbol doesn't
                        // have default visibility, then we make it non-interposable. If we're
                        // building a shared object, we always make the symbol dynamic. If we're
                        // building a statically linked executable, then we always make it
                        // non-interposable. If we're building a regular, dynamically linked
                        // executable, then we make it dynamic if the symbol is weak and otherwise
                        // make it non-interposable. That last case, a non-weak, default-visibility,
                        // undefined symbol in an executable is generally a link error, however if
                        // the flag --warn-unresolved-symbols is passed, then it won't be. Linker
                        // behaviour differs in this case. GNU ld makes the symbol non-interposable,
                        // while lld makes it dynamic. We match GNU ld in this case.
                        if symbol_id.is_none() {
                            let output_kind = symbol_db.output_kind;
                            let visibility = symbol_db.input_symbol_visibility(undefined.symbol_id);

                            if visibility == Visibility::Default
                                && (output_kind.is_shared_object()
                                    || (output_kind.is_dynamic_executable() && is_weak))
                            {
                                per_symbol_flags.set_flag(undefined.symbol_id, ValueFlags::DYNAMIC);
                            } else {
                                per_symbol_flags
                                    .set_flag(undefined.symbol_id, ValueFlags::NON_INTERPOSABLE);
                            }

                            if visibility != Visibility::Default
                                && let Some(def_id) = symbol_db.get_unversioned(&pre_hashed)
                            {
                                symbol_db::apply_visibility_to_definition(
                                    per_symbol_flags,
                                    symbol_db.definition(def_id),
                                    visibility,
                                    symbol_db.output_kind.is_partial_link(),
                                );
                            }
                        }

                        // If the symbol isn't a start/stop symbol, then assign responsibility for
                        // the symbol to the first object that referenced
                        // it. This lets us have PLT/GOT entries
                        // for the symbol if they're needed.
                        let symbol_id = symbol_id.unwrap_or(undefined.symbol_id);
                        entry.insert(symbol_id);
                        symbol_db.replace_definition(undefined.symbol_id, symbol_id);
                        symbol_id
                    }
                    hashbrown::hash_map::Entry::Occupied(entry) => {
                        let definition_id = symbol_db.definition(*entry.get());
                        symbol_db.replace_definition(undefined.symbol_id, definition_id);
                        let visibility = symbol_db.input_symbol_visibility(undefined.symbol_id);
                        if visibility != Visibility::Default
                            && let Some(def_id) = symbol_db.get_unversioned(entry.key())
                        {
                            symbol_db::apply_visibility_to_definition(
                                per_symbol_flags,
                                symbol_db.definition(def_id),
                                visibility,
                                symbol_db.output_kind.is_partial_link(),
                            );
                        }
                        definition_id
                    }
                }
            }
            PreHashedSymbolName::Versioned(pre_hashed) => {
                match versioned_name_to_id.entry(pre_hashed) {
                    hashbrown::hash_map::Entry::Vacant(entry) => {
                        entry.insert(undefined.symbol_id);
                        undefined.symbol_id
                    }
                    hashbrown::hash_map::Entry::Occupied(entry) => {
                        symbol_db.replace_definition(undefined.symbol_id, *entry.get());
                        *entry.get()
                    }
                }
            }
        };

        if !is_from_dynamic {
            per_symbol_flags.set_flag(
                canonical_id,
                if is_weak {
                    ValueFlags::WEAK_UNDEFINED_REF
                } else {
                    ValueFlags::GLOBAL_UNDEFINED_REF
                },
            );
        }
    }
}

fn allocate_start_stop_symbol_id<'data, P: Platform>(
    name: PreHashed<UnversionedSymbolName<'data>>,
    symbol_db: &mut SymbolDb<'data, P>,
    per_symbol_flags: &mut PerSymbolFlags,
    custom_start_stop_defs: &mut ResolvedSyntheticSymbols<'data, P>,
    output_sections: &OutputSections<P>,
) -> Option<SymbolId> {
    let symbol_name_bytes = name.bytes();

    let (section_name, is_start) = if let Some(s) = symbol_name_bytes.strip_prefix(b"__start_") {
        (s, true)
    } else {
        let s = symbol_name_bytes.strip_prefix(b"__stop_")?;
        (s, false)
    };

    let identity = P::section_identity_from_name(SectionName(section_name))?;
    let section_id = output_sections.custom_identity_to_id(identity)?;

    let def_info = if is_start {
        InternalSymDefInfo::new(SymbolPlacement::SectionStart(section_id), name.bytes())
    } else {
        InternalSymDefInfo::new(SymbolPlacement::SectionEnd(section_id), name.bytes())
    };

    let symbol_id = symbol_db.add_synthetic_symbol(per_symbol_flags, name, custom_start_stop_defs);

    custom_start_stop_defs.symbol_definitions.push(def_info);

    Some(symbol_id)
}

impl<'data, P: Platform> ResolvedCommon<'data, P> {
    fn new(obj: &'data SequencedInputObject<'data, P>) -> Self {
        Self {
            input: obj.parsed.input,
            object: &obj.parsed.object,
            file_id: obj.file_id,
            symbol_id_range: obj.symbol_id_range,
        }
    }

    pub(crate) fn input_symbol_strength(&self, symbol_id: SymbolId) -> SymbolStrength {
        let local_index = symbol_id.to_input(self.symbol_id_range);
        let Ok(obj_symbol) = self.object.symbol(local_index) else {
            // Errors from this function should have been reported elsewhere.
            return SymbolStrength::Undefined;
        };
        SymbolStrength::of(obj_symbol)
    }
}

fn apply_init_fini_secondaries<'data, P: Platform>(
    details: &[InitFiniSectionDetail],
    sections: &[SectionSlot],
    section_part_ids: &mut [PartId],
    output_sections: &mut OutputSections<'data, P>,
) {
    for d in details {
        let Some(slot) = sections.get(d.index.as_usize()) else {
            continue;
        };

        match slot {
            SectionSlot::Unloaded(_) | SectionSlot::MustLoad(_) => {}
            _ => continue,
        }

        let sid =
            output_sections.get_or_create_init_fini_secondary(d.primary, d.priority, d.alignment);
        section_part_ids[d.index.as_usize()] = sid.regular_part_id::<P>(d.alignment);
    }
}

impl<'data, P: Platform> ResolvedObject<'data, P> {
    fn new(common: ResolvedCommon<'data, P>, section_id_range: SectionIdRange) -> Self {
        let format_specific = P::new_resolved_object_ext(common.symbol_id_range, common.file_id);
        Self {
            common,
            section_id_range,
            // We'll fill this the rest during section resolution.
            section_groups: Default::default(),
            sections: Default::default(),
            relocations: Default::default(),
            string_merge_extras: Default::default(),
            custom_sections: Default::default(),
            init_fini_sections: Default::default(),
            script_sorted_sections: Default::default(),
            executable_bytes: 0,
            format_specific,
        }
    }
}

impl<'data, P: Platform> ResolvedDynamic<'data, P> {
    fn new(
        common: ResolvedCommon<'data, P>,
        dynamic_tag_values: P::DynamicTagValues<'data>,
    ) -> Self {
        Self {
            common,
            dynamic_tag_values,
        }
    }

    pub(crate) fn lib_name(&self) -> &'data [u8] {
        self.dynamic_tag_values.lib_name(&self.common.input)
    }
}

fn resolve_sections_for_object<'data, P: Platform>(
    obj: &mut ResolvedObject<'data, P>,
    args: &P::Args,
    incremental: bool,
    allocator: &bumpalo_herd::Member<'data>,
    loaded_metrics: &LoadedMetrics,
    layout_rules: &LayoutRules,
    error_builder: &Mutex<error::MultiErrorBuilder>,
) -> Result<(Vec<SectionSlot>, Vec<PartId>)> {
    // Note, we build up the collection with push rather than collect because at the time of
    // writing, object's `SectionTable::enumerate` isn't an exact-size iterator, so using collect
    // would result in resizing.
    let mut sections = Vec::with_capacity(obj.common.object.num_sections());
    let mut section_part_ids = Vec::with_capacity(obj.common.object.num_sections());
    let mut executable_bytes: u64 = 0;
    for (input_section_index, input_section) in obj.common.object.enumerate_sections() {
        if input_section.is_group()
            && obj
                .section_groups
                .group_for_section_before_gc(input_section_index)
                .is_none()
        {
            bail!(
                "{}: grouped section {} has no section group",
                obj.common.input,
                input_section_index.0
            );
        }

        if (input_section.is_group() || input_section.is_group_header())
            && obj.section_groups.is_discarded(input_section_index)
        {
            sections.push(SectionSlot::Discard);
            section_part_ids.push(part_id::UNMAPPED);
            continue;
        }

        let section_size = obj.common.object.section_size(input_section).unwrap_or(0);
        if input_section.is_executable() {
            executable_bytes +=
                section_size + P::analyze_unloaded_text_section(obj, input_section_index, args)?;
        }
        let (slot, part_id) = resolve_section(
            input_section_index,
            input_section,
            obj,
            args,
            incremental,
            allocator,
            loaded_metrics,
            layout_rules,
            error_builder,
        )?;
        sections.push(slot);
        section_part_ids.push(part_id);
    }

    obj.section_groups
        .prepare_gc(&sections, args.should_gc_sections());

    obj.executable_bytes = executable_bytes;

    Ok((sections, section_part_ids))
}

#[inline(always)]
fn resolve_section<'data, P: Platform>(
    input_section_index: SectionIndex,
    input_section: &'data P::SectionHeader,
    obj: &mut ResolvedObject<'data, P>,
    args: &P::Args,
    incremental: bool,
    allocator: &bumpalo_herd::Member<'data>,
    loaded_metrics: &LoadedMetrics,
    layout_rules: &LayoutRules,
    error_builder: &Mutex<error::MultiErrorBuilder>,
) -> Result<(SectionSlot, PartId)> {
    if !args.should_output_partial_object() && input_section.is_group_header() {
        return Ok((SectionSlot::Discard, part_id::UNMAPPED));
    }
    let section_name = obj
        .common
        .object
        .section_name(input_section_index)
        .unwrap_or_default();

    let raw_alignment = obj.common.object.section_alignment(input_section)?;
    let alignment = Alignment::new(raw_alignment.max(1))?;
    let should_merge_sections =
        !incremental && part_id::should_merge_sections(input_section, raw_alignment, args);

    let mut unloaded_section;
    let mut is_debug_info = false;
    let mut must_load = input_section.should_retain() || input_section.is_note();
    let part_id: PartId;

    let file = Some(&obj.common.input);

    let rule_outcome = if args.should_output_partial_object() {
        P::lookup_for_partial_link(section_name, input_section, args)
    } else if args.emit_relocs() && input_section.is_crel() {
        bail!("CREL with --emit-relocs isn't yet supported: {obj}");
    } else if args.emit_relocs() && (input_section.is_rela() || input_section.is_rel()) {
        SectionRuleOutcome::Custom
    } else {
        layout_rules
            .section_rules
            .lookup::<P>(section_name, file, input_section)
    };

    if args.orphan_handling() != OrphanHandling::Place
        && layout_rules.is_orphan::<P>(section_name, file, input_section)
        && check_orphan_placement::<P>(args, &obj.common.input, section_name)
            .map_err(|e| error_builder.lock().unwrap().add_error(e))
            .is_ok_and(|is_discarded| is_discarded)
    {
        return Ok((SectionSlot::Discard, crate::part_id::UNMAPPED));
    }

    match rule_outcome {
        outcome @ (SectionRuleOutcome::Section(output_info)
        | SectionRuleOutcome::SectionNonAlloc(output_info)
        | SectionRuleOutcome::SectionDebug(output_info)) => {
            if matches!(outcome, SectionRuleOutcome::SectionDebug(_)) && args.should_strip_debug() {
                return Ok((SectionSlot::Discard, crate::part_id::UNMAPPED));
            }

            part_id = output_info.section_id.part_id::<P>(alignment);

            must_load |= output_info.must_keep;

            is_debug_info = match outcome {
                SectionRuleOutcome::SectionDebug(_) => true,
                SectionRuleOutcome::SectionNonAlloc(_) => !must_load && args.should_gc_sections(),
                _ => false,
            };

            unloaded_section = UnloadedSection::new();
            unloaded_section.sort_kind = if Some(output_info.section_id) == P::PARTIAL_SINGLETONS_ID
            {
                crate::layout_rules::SortKind::None
            } else if output_info.sort_kind.is_sorted() {
                output_info.sort_kind
            } else if args.sort_sections_by_name() {
                crate::layout_rules::SortKind::Name
            } else {
                crate::layout_rules::SortKind::None
            };

            if P::is_special_section(section_name) {
                P::record_special_section(
                    &mut obj.format_specific,
                    input_section_index.into(),
                    section_name,
                    output_info.section_id,
                    alignment,
                );
            }
        }
        SectionRuleOutcome::SortedSection(output_info) => {
            part_id = output_info.section_id.part_id::<P>(alignment);
            if let Some(priority) = P::init_section_priority(section_name) {
                obj.init_fini_sections.push(InitFiniSectionDetail {
                    index: input_section_index.into(),
                    primary: output_info.section_id,
                    priority,
                    alignment,
                });
            }

            must_load |= output_info.must_keep;

            unloaded_section = UnloadedSection::new();
        }
        SectionRuleOutcome::Discard => {
            return Ok((SectionSlot::Discard, crate::part_id::UNMAPPED));
        }
        SectionRuleOutcome::NoteGnuStack => {
            P::validate_stack_section(input_section, obj, args)?;
            return Ok((SectionSlot::Discard, crate::part_id::UNMAPPED));
        }
        SectionRuleOutcome::EhFrame => {
            return Ok((
                SectionSlot::FrameData(input_section_index),
                crate::part_id::UNMAPPED,
            ));
        }
        SectionRuleOutcome::InitFunc => {
            return Ok((
                SectionSlot::InitFunc(input_section_index),
                crate::part_id::UNMAPPED,
            ));
        }
        SectionRuleOutcome::CompactUnwind => {
            return Ok((
                SectionSlot::CompactUnwind(input_section_index),
                crate::part_id::UNMAPPED,
            ));
        }
        SectionRuleOutcome::NoteGnuProperty => {
            return Ok((
                SectionSlot::NoteGnuProperty(input_section_index),
                crate::part_id::UNMAPPED,
            ));
        }
        SectionRuleOutcome::Debug => {
            if args.should_strip_debug() && input_section.is_discardable() {
                return Ok((SectionSlot::Discard, crate::part_id::UNMAPPED));
            }

            is_debug_info = input_section.is_discardable();

            part_id = PartId::CUSTOM_PLACEHOLDER;
            unloaded_section = UnloadedSection::new();
        }
        SectionRuleOutcome::DebugIndex => {
            P::handle_debug_index_section(
                obj,
                input_section_index,
                input_section,
                allocator,
                loaded_metrics,
            )?;
            return Ok((SectionSlot::Discard, crate::part_id::UNMAPPED));
        }
        outcome @ (SectionRuleOutcome::Custom
        | SectionRuleOutcome::CustomKeep
        | SectionRuleOutcome::CustomNonAlloc) => {
            must_load |= matches!(outcome, SectionRuleOutcome::CustomKeep);
            // Relocations in sections that are already kept should still keep their targets alive.
            is_debug_info = matches!(outcome, SectionRuleOutcome::CustomNonAlloc)
                && !must_load
                && args.should_gc_sections();
            part_id = PartId::CUSTOM_PLACEHOLDER;
            unloaded_section = UnloadedSection::new();
            unloaded_section.start_stop_eligible = !section_name.starts_with(b".");
        }
        SectionRuleOutcome::RiscVAttribute => {
            return Ok((
                SectionSlot::RiscvVAttributes(input_section_index),
                crate::part_id::UNMAPPED,
            ));
        }
        SectionRuleOutcome::AArch64Attribute => {
            return Ok((
                SectionSlot::AArch64Attributes(input_section_index),
                crate::part_id::UNMAPPED,
            ));
        }
    }

    if part_id == PartId::CUSTOM_PLACEHOLDER {
        let custom_section = CustomSectionDetails {
            identity: P::section_identity(
                obj.common.object,
                SectionName(section_name),
                input_section,
            ),
            alignment,
            index: input_section_index.into(),
        };

        obj.custom_sections.push(custom_section);
    }

    let slot = if should_merge_sections {
        let section_data =
            obj.common
                .object
                .section_data(input_section, allocator, loaded_metrics)?;

        if section_data.is_empty() {
            return Ok((SectionSlot::Discard, crate::part_id::UNMAPPED));
        }

        obj.string_merge_extras.push(StringMergeSectionExtra {
            index: input_section_index.into(),
            section_data,
            is_strings: input_section.is_strings(),
        });

        SectionSlot::MergeStrings(StringMergeSectionSlot::new())
    } else if is_debug_info {
        must_load |= obj
            .section_groups
            .group_for_section_before_gc(input_section_index)
            .is_none_or(|group| {
                !group.members().any(|member| {
                    obj.common
                        .object
                        .section(member)
                        .expect("Invalid section group member")
                        .is_alloc()
                })
            });
        SectionSlot::UnloadedDebugInfo {
            must_load,
            needs_sorting: unloaded_section.sort_kind.is_sorted(),
        }
    } else if must_load {
        SectionSlot::MustLoad(unloaded_section)
    } else {
        SectionSlot::Unloaded(unloaded_section)
    };

    Ok((slot, part_id))
}

fn resolve_symbols<'data, 'scope, P: Platform>(
    obj: &SequencedInputObject<'data, P>,
    resources: &'scope ResolutionResources<'data, 'scope, P>,
    start_symbol_offset: usize,
    definitions_out: &mut [SymbolId],
    scope: &Scope<'scope>,
) -> Result {
    let verneed_table = obj.parsed.object.verneed_table()?;

    obj.parsed
        .object
        .symbols_iter()
        .skip(start_symbol_offset)
        .enumerate()
        .zip(definitions_out)
        .try_for_each(
            |((local_symbol_index, local_symbol), definition)| -> Result {
                // Don't try to resolve symbols that are already defined, e.g. locals and globals
                // that we define. Also skip the null symbol entry at index 0 for formats that
                // have one. Hidden symbols exported from shared objects don't make sense, so we
                // skip resolving them as well.
                if !definition.is_undefined()
                    || (P::HAS_NULL_SYMBOL_ENTRY && start_symbol_offset + local_symbol_index == 0)
                    || (obj.is_dynamic() && local_symbol.is_hidden())
                {
                    return Ok(());
                }

                let name_bytes = obj.parsed.object.symbol_name(local_symbol)?;

                let name_info = P::raw_symbol_name(
                    name_bytes,
                    &verneed_table,
                    object::SymbolIndex(local_symbol_index),
                );

                let symbol_attributes = SymbolAttributes {
                    name_info,
                    is_local: local_symbol.is_local(),
                    default_visibility: local_symbol.is_interposable(),
                    is_weak: local_symbol.is_weak(),
                };

                resolve_symbol(
                    obj.symbol_id_range
                        .offset_to_id(start_symbol_offset + local_symbol_index),
                    &symbol_attributes,
                    definition,
                    resources,
                    obj.is_dynamic(),
                    obj.file_id,
                    scope,
                    false,
                )
            },
        )
}

#[derive(Debug)]
pub(crate) struct SymbolAttributes<'data, P: Platform> {
    pub(crate) is_local: bool,
    pub(crate) default_visibility: bool,
    pub(crate) is_weak: bool,
    pub(crate) name_info: P::RawSymbolName<'data>,
}

#[inline(always)]
pub(crate) fn resolve_symbol<'data, 'scope, P: Platform>(
    local_symbol_id: SymbolId,
    local_symbol_attributes: &SymbolAttributes<'data, P>,
    definition_out: &mut SymbolId,
    resources: &'scope ResolutionResources<'data, 'scope, P>,
    is_dynamic: bool,
    file_id: FileId,
    scope: &Scope<'scope>,
    from_ir: bool,
) -> Result {
    debug_assert_bail!(
        !local_symbol_attributes.is_local,
        "Only globals should be undefined, found symbol `{}` ({local_symbol_id})",
        local_symbol_attributes.name_info,
    );

    let prehashed_name = PreHashedSymbolName::from_raw(&local_symbol_attributes.name_info);

    // Only default-visibility symbols can reference symbols from shared objects.
    let allow_dynamic = local_symbol_attributes.default_visibility;

    match resources.symbol_db.get(&prehashed_name, allow_dynamic) {
        Some(symbol_id) => {
            *definition_out = symbol_id;
            // If the undefined reference has non-default visibility, the definition must be
            // downgraded so it cannot leak into dynsym. In a partial link, it stays global but is
            // written as hidden, since a later link still needs to resolve references to it.
            if !local_symbol_attributes.default_visibility {
                let visibility = resources.symbol_db.input_symbol_visibility(local_symbol_id);
                match visibility {
                    Visibility::Hidden => {
                        let flags = if resources.symbol_db.output_kind.is_partial_link() {
                            ValueFlags::HIDDEN
                        } else {
                            ValueFlags::NON_INTERPOSABLE | ValueFlags::DOWNGRADE_TO_LOCAL
                        };
                        resources
                            .per_symbol_flags
                            .get_atomic(symbol_id)
                            .or_assign(flags);
                    }
                    Visibility::Protected => {
                        if !resources
                            .per_symbol_flags
                            .get_atomic(symbol_id)
                            .get()
                            .contains(ValueFlags::DYNAMIC)
                        {
                            resources
                                .per_symbol_flags
                                .get_atomic(symbol_id)
                                .or_assign(ValueFlags::NON_INTERPOSABLE);
                        }
                    }
                    Visibility::Default => {}
                }
            }

            let symbol_file_id = resources.symbol_db.file_id_for_symbol(symbol_id);

            // Record flags derived from this reference..
            let mut flags_to_add = ValueFlags::empty();
            if !from_ir {
                flags_to_add.insert(ValueFlags::HAS_NON_IR_REF);
            }

            // The binding of an import written to .dynsym must come from the referencing
            // objects, not from the definition in the shared object. A global undefined symbol
            // fails at load time if it's missing, while a weak one resolves to
            // zero, so we must record how strongly each reference wants this symbol.
            // `write_dynamic_file` then uses the strongest binding observed (global if any
            // reference is global, weak only if all references are weak), matching ld.lld and
            // GNU ld.
            if !is_dynamic {
                flags_to_add.insert(if local_symbol_attributes.is_weak {
                    ValueFlags::WEAK_UNDEFINED_REF
                } else {
                    ValueFlags::GLOBAL_UNDEFINED_REF
                });
            }

            resources
                .per_symbol_flags
                .get_atomic(symbol_id)
                .or_assign(flags_to_add);

            if symbol_file_id != file_id && !local_symbol_attributes.is_weak {
                // Undefined symbols in shared objects should actually activate as-needed shared
                // objects, however the rules for whether this should result in a DT_NEEDED entry
                // are kind of subtle, so for now, we don't activate shared objects from shared
                // objects. See
                // https://github.com/wild-linker/wild/issues/930#issuecomment-3007027924 for
                // more details. TODO: Fix this.
                if !is_dynamic || !resources.symbol_db.file(symbol_file_id).is_dynamic() {
                    resources.request_symbol_file(&prehashed_name, symbol_id, scope);
                }
            } else if symbol_file_id != PRELUDE_FILE_ID {
                // The symbol is weak and we can't be sure that the file that defined it will end up
                // being loaded, so the symbol might actually be undefined. Register it as an
                // undefined symbol then later when we handle undefined symbols, we'll check if the
                // file got loaded. TODO: If the file is a non-archived object, or possibly even if
                // it's an archived object that we've already decided to load, then we could skip
                // this.
                resources.outputs.undefined_symbols.push(UndefinedSymbol {
                    ignore_if_loaded: Some(symbol_file_id),
                    name: prehashed_name,
                    symbol_id: local_symbol_id,
                });
            }
        }
        None => {
            resources.outputs.undefined_symbols.push(UndefinedSymbol {
                ignore_if_loaded: None,
                name: prehashed_name,
                symbol_id: local_symbol_id,
            });
        }
    }
    Ok(())
}

impl<'data, P: Platform> std::fmt::Display for ResolvedObject<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.common.input, f)
    }
}

impl<'data, P: Platform> std::fmt::Display for ResolvedDynamic<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.common.input, f)
    }
}

impl ResolvedStubLibrary<'_> {
    pub(crate) fn input_symbol_strength(&self, symbol_id: SymbolId) -> SymbolStrength {
        let local_index = self.symbol_id_range.id_to_offset(symbol_id);
        if local_index < self.defined_symbols.symbols.len() {
            SymbolStrength::Strong
        } else {
            SymbolStrength::Weak
        }
    }
}

impl std::fmt::Display for ResolvedStubLibrary<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.input, f)
    }
}

impl<'data, P: Platform> std::fmt::Display for ResolvedLinkerScript<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.input, f)
    }
}

impl<'data, P: Platform> std::fmt::Display for ResolvedFile<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolvedFile::NotLoaded(_) => std::fmt::Display::fmt("<not loaded>", f),
            ResolvedFile::Prelude(_) => std::fmt::Display::fmt("<prelude>", f),
            ResolvedFile::Object(o) => std::fmt::Display::fmt(o, f),
            ResolvedFile::Dynamic(o) => std::fmt::Display::fmt(o, f),
            ResolvedFile::StubLibrary(o) => std::fmt::Display::fmt(o, f),
            ResolvedFile::LinkerScript(o) => std::fmt::Display::fmt(o, f),
            ResolvedFile::SyntheticSymbols(_) => std::fmt::Display::fmt("<synthetic>", f),
            ResolvedFile::LtoInput(_) => std::fmt::Display::fmt("<lto object>", f),
        }
    }
}

impl SectionSlot {
    pub(crate) fn singleton(&self) -> Option<&crate::layout::PartialLinkSingleton> {
        match self {
            Self::PartialLinkSingleton(singleton) => Some(singleton),
            _ => None,
        }
    }

    pub(crate) fn loaded_section(&self) -> Option<&crate::layout::Section> {
        match self {
            Self::Loaded(section) => Some(section),
            Self::PartialLinkSingleton(singleton) => Some(&singleton.section),
            _ => None,
        }
    }

    pub(crate) fn is_loaded(&self) -> bool {
        !matches!(
            self,
            SectionSlot::Discard
                | SectionSlot::Unloaded(..)
                | SectionSlot::UnloadedDebugInfo { .. }
                | SectionSlot::InitFunc(..)
                | SectionSlot::CompactUnwind(..)
                | SectionSlot::NoteGnuProperty(..)
                | SectionSlot::RiscvVAttributes(..)
                | SectionSlot::AArch64Attributes(..)
        )
    }

    pub(crate) fn unloaded_mut(&mut self) -> Option<&mut UnloadedSection> {
        match self {
            SectionSlot::Unloaded(unloaded) | SectionSlot::MustLoad(unloaded) => Some(unloaded),
            _ => None,
        }
    }
}

impl<'data, P: Platform> ResolvedFile<'data, P> {
    fn symbol_id_range(&self) -> SymbolIdRange {
        match self {
            ResolvedFile::NotLoaded(s) => s.symbol_id_range,
            ResolvedFile::Prelude(s) => s.symbol_id_range(),
            ResolvedFile::Object(s) => s.common.symbol_id_range,
            ResolvedFile::Dynamic(s) => s.common.symbol_id_range,
            ResolvedFile::StubLibrary(s) => s.symbol_id_range,
            ResolvedFile::LinkerScript(s) => s.symbol_id_range,
            ResolvedFile::SyntheticSymbols(s) => s.symbol_id_range(),
            ResolvedFile::LtoInput(s) => s.symbol_id_range,
        }
    }
}

impl<'data, P: Platform> ResolvedPrelude<'data, P> {
    fn symbol_id_range(&self) -> SymbolIdRange {
        SymbolIdRange::input(SymbolId::undefined(), self.symbol_definitions.len())
    }
}

impl<'data, P: Platform> ResolvedSyntheticSymbols<'data, P> {
    fn symbol_id_range(&self) -> SymbolIdRange {
        SymbolIdRange::input(self.start_symbol_id, self.symbol_definitions.len())
    }
}

impl<'data, P: Platform> Default for Resolver<'data, P> {
    fn default() -> Self {
        Self {
            comdat: Default::default(),
            undefined_symbols: Default::default(),
            resolved_groups: Default::default(),
        }
    }
}

// We create quite a lot of `SectionSlot`s. We don't generally copy them, however we do need to
// eventually drop the Vecs that contain them. Dropping those Vecs is a lot cheaper if the slots
// don't need to have run Drop. We check for this, by making sure the type implements `Copy`
#[test]
fn section_slot_is_compact_and_copy() {
    fn assert_copy<T: Copy>(_v: T) {}

    assert_copy(SectionSlot::Discard);
    assert!(size_of::<SectionSlot>() <= 24);
}
