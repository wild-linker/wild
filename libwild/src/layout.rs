//! Traverses the graph of symbol references to figure out what sections from the input files are
//! referenced. Determines which sections need to be linked, sums their sizes decides what goes
//! where in the output file then allocates addresses for each symbol.

use crate::OutputKind;
use crate::alignment;
use crate::alignment::Alignment;
use crate::bail;
use crate::compression::CompressedSection;
use crate::debug_assert_bail;
use crate::diagnostics::SymbolInfoPrinter;
use crate::ensure;
use crate::erratum843419::ErratumSectionInfo;
use crate::error;
use crate::error::Context;
use crate::error::Error;
use crate::error::MultiErrorBuilder;
use crate::error::Result;
use crate::export_list::ExportList;
use crate::expression_eval::ExpressionContext;
use crate::expression_eval::ResolvedLocationCounter;
use crate::expression_eval::SymbolValue;
use crate::expression_eval::evaluate_const;
use crate::expression_eval::evaluate_early_expression;
use crate::grouping::Group;
use crate::grouping::SequencedLinkerScript;
use crate::input_data::FileId;
use crate::input_data::InputRef;
use crate::input_data::PRELUDE_FILE_ID;
use crate::input_section_id::InputSectionIndex;
use crate::input_section_id::SectionIdRange;
use crate::layout_rules::SectionKind;
use crate::linker_script::Expression;
use crate::output_section_id;
use crate::output_section_id::OrderEvent;
use crate::output_section_id::OutputOrder;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::OutputSections;
use crate::output_section_map::OutputSectionMap;
use crate::output_section_part_map::OutputSectionPartMap;
use crate::parsing::InternalSymDefInfo;
use crate::parsing::Redirect;
use crate::parsing::RedirectKind;
use crate::parsing::SymbolLoc;
use crate::parsing::SymbolPlacement;
use crate::part_id::PartId;
use crate::platform::Arch;
use crate::platform::Args as _;
use crate::platform::NonAddressableIndexes as _;
use crate::platform::ObjectFile;
use crate::platform::Platform;
use crate::platform::ProgramSegmentDef as _;
use crate::platform::RawSymbolName as _;
use crate::platform::RelaxSymbolInfo;
use crate::platform::SectionAttributes as _;
use crate::platform::SectionFlags as _;
use crate::platform::SectionHeader as _;
use crate::platform::Symbol as _;
use crate::program_segments::ProgramSegmentId;
use crate::program_segments::ProgramSegments;
use crate::resolution;
use crate::resolution::IcfLeader;
use crate::resolution::NotLoaded;
use crate::resolution::ResolvedGroup;
use crate::resolution::ScriptSortedSectionDetail;
use crate::resolution::SectionSlot;
use crate::resolution::UnloadedSection;
use crate::sharding::ShardKey;
use crate::string_merging::MergedStringStartAddresses;
use crate::string_merging::MergedStringsSection;
use crate::string_merging::get_merged_string_output_address;
use crate::symbol::PreHashedSymbolName;
use crate::symbol::UnversionedSymbolName;
use crate::symbol_db::SymbolDb;
use crate::symbol_db::SymbolDebug;
use crate::symbol_db::SymbolId;
use crate::symbol_db::SymbolIdRange;
use crate::symbol_db::Visibility;
use crate::thunks;
use crate::thunks::ThunkBlockId;
use crate::thunks::ThunkLayoutBuilder;
use crate::timing_phase;
use crate::value_flags::AtomicPerSymbolFlags;
use crate::value_flags::FlagsForSymbol as _;
use crate::value_flags::PerSymbolFlags;
use crate::value_flags::ValueFlags;
use crate::verbose_timing_phase;
use hashbrown::HashMap;
use hashbrown::HashSet;
use itertools::Itertools;
use linker_utils::elf::RelocationKind;
use linker_utils::relaxation::RelaxDeltaMap;
use linker_utils::relaxation::SectionRelaxDeltas;
use linker_utils::relaxation::opt_input_to_output;
use object::SectionIndex;
use rayon::Scope;
use rayon::iter::IndexedParallelIterator;
use rayon::iter::IntoParallelIterator;
use rayon::iter::IntoParallelRefIterator;
use rayon::iter::IntoParallelRefMutIterator;
use rayon::iter::ParallelIterator;
use smallvec::SmallVec;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::fmt::Display;
use std::mem::replace;
use std::mem::size_of;
use std::mem::swap;
use std::mem::take;
use std::num::NonZeroU32;
use std::sync::Mutex;
use std::sync::atomic;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;

/// Adds unowned capacity at the end of existing output section parts before assigning addresses.
pub(crate) type ReserveCapacity<'a, P> =
    dyn FnMut(&OutputSections<P>, &mut OutputSectionPartMap<u64>) -> Result + Send + 'a;

pub fn compute<'data, P: Platform, A: Arch<Platform = P>>(
    symbol_db: SymbolDb<'data, A::Platform>,
    mut per_symbol_flags: PerSymbolFlags,
    mut groups: Vec<ResolvedGroup<'data, A::Platform>>,
    output_sections: OutputSections<'data, P>,
    reserve_capacity: Option<&mut ReserveCapacity<P>>,
) -> Result<Layout<'data, A::Platform>> {
    timing_phase!("Layout");

    symbol_db.apply_linker_script_overrides(&mut per_symbol_flags);

    let layout_resources_ext = <A::Platform as Platform>::layout_resources_ext(&symbol_db.groups);

    let atomic_per_symbol_flags = per_symbol_flags.borrow_atomic();

    let mut symbol_info_printer = SymbolInfoPrinter::new(symbol_db.args, &groups);
    symbol_info_printer.update(&symbol_db, &atomic_per_symbol_flags);

    let string_merge_inputs = crate::string_merging::StringMergeInputs::new(
        &mut groups,
        &symbol_db.section_part_ids,
        &output_sections,
    )?;

    let (merged_strings, gc_outputs) = {
        timing_phase!("Merge strings and traverse reference graph");
        rayon::join(
            || {
                crate::string_merging::merge_strings(
                    &string_merge_inputs,
                    &output_sections,
                    symbol_db.args,
                )
            },
            || {
                traverse_reference_graph::<A>(
                    groups,
                    &symbol_db,
                    &atomic_per_symbol_flags,
                    &output_sections,
                    layout_resources_ext,
                )
            },
        )
    };

    let merged_strings = merged_strings?;
    let gc_outputs = gc_outputs?;

    let mut group_states = gc_outputs.group_states;
    let thunk_layout_builder = gc_outputs.thunk_layout_builder;

    let has_icf_folded = P::icf_sections::<A>(
        &mut group_states,
        &symbol_db,
        &per_symbol_flags,
        &output_sections,
        &merged_strings,
        thunk_layout_builder.as_ref(),
    )?;

    let epilogue_file_id = FileId::new(group_states.len() as u32, 0);

    let atomic_per_symbol_flags = per_symbol_flags.borrow_atomic();
    P::finalise_copy_relocations(&mut group_states, &symbol_db, &atomic_per_symbol_flags)?;

    let mut dynamic_symbol_definitions =
        merge_dynamic_symbol_definitions(&group_states, &symbol_db, &atomic_per_symbol_flags)?;

    create_canonical_plt_entries(
        &group_states,
        &symbol_db,
        &atomic_per_symbol_flags,
        &mut dynamic_symbol_definitions,
    )?;

    let script_sorted_sections = harvest_and_sort_script_sections(
        &mut group_states,
        &output_sections,
        &symbol_db.section_part_ids,
    );

    group_states.push(GroupState {
        files: vec![FileLayoutState::Epilogue(EpilogueLayoutState::new(
            symbol_db.args,
            symbol_db.output_kind,
            &mut dynamic_symbol_definitions,
            &group_states,
        ))],
        queue: LocalWorkQueue::new(epilogue_file_id.group()),
        common: CommonGroupState::new(&output_sections),
        num_symbols: 0,
    });

    let finalise_sizes_ext = P::create_finalise_sizes_ext::<A>(
        symbol_db.args,
        &mut group_states,
        &symbol_db,
        &output_sections,
    )?;

    // Compute address-independent layout metadata alongside size finalisation, address
    // assignment and metadata resolution.
    let (address_layout, layout_metadata) = rayon::join(
        || {
            compute_address_layout::<P, A>(
                &symbol_db,
                &mut per_symbol_flags,
                group_states,
                output_sections,
                &merged_strings,
                &dynamic_symbol_definitions,
                &finalise_sizes_ext,
                script_sorted_sections,
                gc_outputs.must_keep_sections,
                thunk_layout_builder,
                symbol_info_printer,
                has_icf_folded,
                reserve_capacity,
            )
        },
        || P::compute_layout_metadata(&dynamic_symbol_definitions, &finalise_sizes_ext),
    );

    let AddressLayout {
        format_specific: address_layout_ext,
        symbol_resolutions,
        segment_layouts,
        section_part_layouts,
        section_layouts,
        merged_section_layouts,
        group_layouts,
        output_sections,
        program_segments,
        output_order,
        non_addressable_counts,
        merged_string_start_addresses,
        thunk_block_addresses,
        thunk_landing_pad_addresses,
        thunk_landing_pads,
        assignment_sources,
        gdb_index_data,
        script_sorted_sections,
        partial_link,
    } = address_layout?;

    let relocation_statistics = OutputSectionMap::with_size(section_layouts.len());
    let num_sections = output_sections.num_sections();

    let format_specific = P::create_layout_ext(finalise_sizes_ext, address_layout_ext);

    let mut layout = Layout {
        symbol_db,
        symbol_resolutions,
        segment_layouts,
        section_part_layouts,
        section_layouts,
        merged_section_layouts,
        group_layouts,
        output_sections,
        program_segments,
        output_order,
        non_addressable_counts,
        merged_strings,
        merged_string_start_addresses,
        has_static_tls: gc_outputs.has_static_tls,
        has_variant_pcs: gc_outputs.has_variant_pcs,
        has_textrel: gc_outputs.has_textrel,
        relocation_statistics,
        per_symbol_flags,
        dynamic_symbol_definitions,
        format_specific,
        thunk_block_addresses,
        thunk_landing_pad_addresses,
        thunk_landing_pads,
        assignment_sources,
        compressed_debug_sections: OutputSectionMap::with_size(num_sections),
        gdb_index_data,
        script_sorted_sections,
        partial_link,
        erratum_patches: AtomicU64::new(0),
        erratum_padding: AtomicU64::new(0),
    };

    P::apply_post_resolution_adjustments(&mut layout, layout_metadata)?;
    P::maybe_compress_debug_sections::<A>(&mut layout)?;
    P::maybe_only_keep_debug::<A>(&mut layout)?;
    P::validate_layout(&layout)?;

    Ok(layout)
}

/// Address-dependent layout computed alongside address-independent platform metadata.
struct AddressLayout<'data, P: Platform> {
    format_specific: P::AddressLayoutExt,
    symbol_resolutions: SymbolResolutions<P>,
    segment_layouts: SegmentLayouts,
    section_part_layouts: OutputSectionPartMap<OutputRecordLayout>,
    section_layouts: OutputSectionMap<OutputRecordLayout>,
    merged_section_layouts: OutputSectionMap<OutputRecordLayout>,
    group_layouts: Vec<GroupLayout<'data, P>>,
    output_sections: OutputSections<'data, P>,
    program_segments: ProgramSegments<P::ProgramSegmentDef>,
    output_order: OutputOrder<'data>,
    non_addressable_counts: P::NonAddressableCounts,
    merged_string_start_addresses: MergedStringStartAddresses,
    thunk_block_addresses: Vec<BTreeMap<SymbolId, u64>>,
    thunk_landing_pad_addresses: HashMap<SymbolId, u64>,
    thunk_landing_pads: crate::thunks::LandingPadPlan,
    assignment_sources: HashMap<SymbolId, SymbolId>,
    gdb_index_data: Option<P::GdbIndexScanResult<'data>>,
    script_sorted_sections: Vec<InputSortedSection>,
    partial_link: PartialLinkSingletons,
}

fn compute_address_layout<'data, P: Platform, A: Arch<Platform = P>>(
    symbol_db: &SymbolDb<'data, P>,
    per_symbol_flags: &mut PerSymbolFlags,
    mut group_states: Vec<GroupState<'data, P>>,
    mut output_sections: OutputSections<'data, P>,
    merged_strings: &OutputSectionMap<MergedStringsSection<'data>>,
    dynamic_symbol_definitions: &[DynamicSymbolDefinition<'data, P>],
    finalise_sizes_ext: &P::FinaliseSizesExt<'data>,
    mut script_sorted_sections: Vec<InputSortedSection>,
    must_keep_sections: OutputSectionMap<bool>,
    thunk_layout_builder: Option<ThunkLayoutBuilder>,
    mut symbol_info_printer: SymbolInfoPrinter,
    has_icf_folded: bool,
    reserve_capacity: Option<&mut ReserveCapacity<P>>,
) -> Result<AddressLayout<'data, P>> {
    let atomic_per_symbol_flags = per_symbol_flags.borrow_atomic();

    let finalise_sizes_resources = FinaliseSizesResources {
        dynamic_symbol_definitions,
        symbol_db,
        merged_strings,
        format_specific: finalise_sizes_ext,
        script_sorted_sections: &script_sorted_sections,
        thunk_primary_part_id: thunk_layout_builder
            .as_ref()
            .map(ThunkLayoutBuilder::primary_function_part_id),
    };

    finalise_all_sizes::<P, A>(
        &mut group_states,
        &atomic_per_symbol_flags,
        &finalise_sizes_resources,
        &output_sections,
    )?;

    let partial_link_plan =
        PartialLinkPlan::build(&group_states, &symbol_db.section_part_ids, symbol_db.args)?;

    // Dropping `symbol_info_printer` will cause it to print. So we'll either print now, or, if we
    // got an error or panic, then we'll have printed at that point.
    symbol_info_printer.update(symbol_db, &atomic_per_symbol_flags);
    drop(symbol_info_printer);

    let non_addressable_counts = apply_non_addressable_indexes(&mut group_states, symbol_db)?;

    propagate_section_attributes(&group_states, &mut output_sections);

    if symbol_db.args.should_output_partial_object() {
        clear_singleton_attributes::<P>(&mut output_sections);
    }

    let linker_scripts: Vec<_> = symbol_db.linker_scripts().collect();

    P::adjust_empty_linker_script_section_flags(
        &linker_scripts,
        &mut output_sections,
        &must_keep_sections,
    );

    let mut location_counters = Vec::new();
    for script in &linker_scripts {
        location_counters.extend(script.parsed.location_counters.iter().cloned());
    }

    let TotalSectionSizes {
        mut section_part_sizes,
        gdb_index_data,
        partial_link,
        output_order,
        program_segments,
    } = compute_total_section_part_sizes(
        &mut group_states,
        &mut output_sections,
        &linker_scripts,
        &location_counters,
        per_symbol_flags,
        must_keep_sections,
        &finalise_sizes_resources,
        partial_link_plan.as_ref(),
    )?;

    if let Some(reserve_capacity) = reserve_capacity {
        reserve_capacity(&output_sections, &mut section_part_sizes)?;
    }

    tracing::trace!(
        "Output order:\n{}",
        output_order.display::<A::Platform>(&output_sections, &program_segments)
    );

    let thunk_blocks = thunk_layout_builder.map_or_default(|builder| {
        builder.build(
            &mut group_states,
            symbol_db,
            per_symbol_flags,
            &output_sections,
            &section_part_sizes,
        )
    });

    allocate_thunk_block_space::<A::Platform>(
        &mut group_states,
        &thunk_blocks,
        &mut section_part_sizes,
        symbol_db,
    );

    let thunk_landing_pads = A::allocate_thunk_landing_pads(
        &thunk_blocks,
        &mut group_states,
        &mut section_part_sizes,
        symbol_db,
        per_symbol_flags,
        &output_sections,
        finalise_sizes_ext,
    )?;

    let mut memory_regions = HashMap::new();
    for s in &linker_scripts {
        for region in &s.parsed.memory_regions {
            memory_regions
                .try_insert(
                    region.name,
                    MemoryRegion {
                        origin: evaluate_const(&region.origin)?,
                        length: evaluate_const(&region.length)?,
                    },
                )
                .map_err(|_| {
                    error!(
                        "region '{}' already defined",
                        String::from_utf8_lossy(region.name)
                    )
                })?;
        }
    }

    let sizeof_headers = if let Some(FileLayoutState::Prelude(internal)) =
        group_states.first().and_then(|g| g.files.first())
    {
        P::get_sizeof_headers(internal.header_info.as_ref().unwrap())
    } else {
        unreachable!();
    };

    P::finalise_output_section_alignments(&section_part_sizes, &mut output_sections);

    let mut computed = compute_layout_sections::<A::Platform>(
        &group_states,
        &section_part_sizes,
        &output_sections,
        &program_segments,
        &output_order,
        symbol_db,
        &memory_regions,
        sizeof_headers,
    )?;

    if symbol_db.args.should_relax()
        && !symbol_db.args.should_output_partial_object()
        && A::supports_size_reduction_relaxations()
    {
        perform_iterative_relaxation::<A>(
            &mut group_states,
            &mut section_part_sizes,
            &mut computed,
            &output_sections,
            &program_segments,
            &output_order,
            symbol_db,
            per_symbol_flags,
            &memory_regions,
            sizeof_headers,
        )?;
    }

    let ComputedSectionLayouts {
        part_layouts: section_part_layouts,
        section_layouts,
        resolved_location_counters,
        should_load_headers,
    } = computed;

    let merged_section_layouts = merge_secondary_parts(&output_sections, &section_layouts);

    let Some(FileLayoutState::Prelude(internal)) =
        group_states.first_mut().and_then(|g| g.files.first_mut())
    else {
        unreachable!();
    };
    let header_info = internal.header_info.as_mut().unwrap();
    header_info.should_load_headers = should_load_headers;
    let segment_layouts = compute_segment_layout::<A::Platform>(
        &section_layouts,
        &output_sections,
        &output_order,
        &program_segments,
        header_info,
        symbol_db.args,
        SegmentFileLayout::FromSections,
    )?;

    let mem_offsets: OutputSectionPartMap<u64> = starting_memory_offsets(&section_part_layouts);
    let starting_mem_offsets_by_group = compute_start_offsets_by_group(&group_states, mem_offsets);

    let merged_string_start_addresses = MergedStringStartAddresses::compute(
        &output_sections,
        &starting_mem_offsets_by_group,
        merged_strings,
    );

    assign_addresses_to_sorted_sections(
        &mut group_states,
        &starting_mem_offsets_by_group,
        &mut script_sorted_sections,
        finalise_sizes_ext,
    );

    let mut symbol_resolutions = SymbolResolutions {
        resolutions: Vec::with_capacity(symbol_db.num_symbols()),
        overridden_symbol_locations: HashMap::new(),
    };

    let mut res_writer = sharded_vec_writer::VecWriter::new(&mut symbol_resolutions.resolutions);

    let mut per_group_res_writers = group_states
        .iter()
        .map(|group| res_writer.take_shard(group.num_symbols))
        .collect_vec();

    let thunk_block_addresses_out = std::iter::repeat_with(Default::default)
        .take(thunk_blocks.len())
        .collect();

    let thunk_landing_pad_addresses_out = Mutex::new(HashMap::<SymbolId, u64>::new());

    let resources = FinaliseLayoutResources {
        symbol_db,
        output_sections: &output_sections,
        output_order: &output_order,
        section_layouts: &section_layouts,
        merged_string_start_addresses: &merged_string_start_addresses,
        merged_strings,
        per_symbol_flags,
        dynamic_symbol_definitions,
        segment_layouts: &segment_layouts,
        program_segments: &program_segments,
        format_specific: finalise_sizes_ext,
        thunk_blocks: &thunk_blocks,
        thunk_block_addresses: &thunk_block_addresses_out,
        thunk_landing_pads: &thunk_landing_pads,
        thunk_landing_pad_addresses: &thunk_landing_pad_addresses_out,
        script_sorted_sections: &script_sorted_sections,
    };

    let mut group_layouts = compute_symbols_and_layouts(
        group_states,
        starting_mem_offsets_by_group,
        &mut per_group_res_writers,
        &resources,
        partial_link_plan.as_ref(),
    )?;
    drop(partial_link_plan);

    for shard in per_group_res_writers {
        res_writer
            .try_return_shard(shard)
            .context("Group resolutions not filled")?;
    }

    if has_icf_folded {
        resolve_icf_folded_layouts(
            symbol_db,
            &mut group_layouts,
            &mut symbol_resolutions.resolutions,
        )?;
    }

    update_dynamic_symbol_resolutions(
        &resources,
        &group_layouts,
        &mut symbol_resolutions.resolutions,
    );
    let assignment_sources = update_redirect_resolutions(
        symbol_db,
        &mut group_layouts,
        &mut symbol_resolutions,
        &output_sections,
        &section_layouts,
        &merged_section_layouts,
        sizeof_headers,
        &memory_regions,
        &resolved_location_counters,
    )?;
    crate::gc_stats::maybe_write_gc_stats(&group_layouts, symbol_db)?;

    let thunk_block_addresses = thunk_block_addresses_out
        .into_iter()
        .map(|m| m.into_inner().unwrap())
        .collect();

    let thunk_landing_pad_addresses = thunk_landing_pad_addresses_out.into_inner().unwrap();

    let format_specific =
        P::resolve_layout_ext(finalise_sizes_ext, &symbol_resolutions, &group_layouts)?;

    Ok(AddressLayout {
        format_specific,
        symbol_resolutions,
        segment_layouts,
        section_part_layouts,
        section_layouts,
        merged_section_layouts,
        group_layouts,
        output_sections,
        program_segments,
        output_order,
        non_addressable_counts,
        merged_string_start_addresses,
        thunk_block_addresses,
        thunk_landing_pad_addresses,
        thunk_landing_pads,
        assignment_sources,
        gdb_index_data,
        script_sorted_sections,
        partial_link,
    })
}

pub(crate) struct FinaliseSizesResources<'data, 'scope, P: Platform> {
    dynamic_symbol_definitions: &'scope [DynamicSymbolDefinition<'data, P>],
    pub(crate) symbol_db: &'scope SymbolDb<'data, P>,
    merged_strings: &'scope OutputSectionMap<MergedStringsSection<'data>>,
    pub(crate) format_specific: &'scope P::FinaliseSizesExt<'data>,
    script_sorted_sections: &'scope [InputSortedSection],

    /// The part that holds the functions that range-extension thunks are laid out relative to, if
    /// we might need thunks.
    thunk_primary_part_id: Option<PartId>,
}

/// Populate section and symbol resolutions for sections folded by ICF.
fn resolve_icf_folded_layouts<'data, P: Platform>(
    symbol_db: &SymbolDb<'data, P>,
    group_layouts: &mut [GroupLayout<'data, P>],
    resolutions: &mut [Option<Resolution<P>>],
) -> Result {
    verbose_timing_phase!("Resolve ICF folded layouts");

    let leader_layout = |leader: IcfLeader| {
        let FileLayout::Object(obj) =
            &group_layouts[leader.file_id.group()].files[leader.file_id.file()]
        else {
            unreachable!("ICF leader must be in an object");
        };
        let index = leader.section_index.as_usize();
        (
            obj.section_resolutions[index],
            obj.section_relax_deltas.get(index),
        )
    };

    let updates = group_layouts
        .par_iter()
        .flat_map_iter(|group| &group.files)
        .filter_map(|file| match file {
            FileLayout::Object(obj) => Some(obj),
            _ => None,
        })
        .map(|obj| {
            let sections: Vec<(usize, SectionResolution)> = obj
                .sections
                .iter()
                .enumerate()
                .filter_map(|(index, slot)| match slot {
                    SectionSlot::IcfFolded(leader) => Some((index, leader_layout(*leader).0)),
                    _ => None,
                })
                .collect();

            let mut symbols = Vec::new();
            if !sections.is_empty() {
                for (symbol_index, symbol) in obj.object.enumerate_symbols() {
                    let symbol_id = obj.symbol_id_range.input_to_id(symbol_index);
                    if symbol_db.is_canonical(symbol_id)
                        && let Some(section_index) =
                            obj.object.symbol_section(symbol, symbol_index)?
                        && let SectionSlot::IcfFolded(leader) = obj.sections[section_index.0]
                    {
                        let (resolution, deltas) = leader_layout(leader);
                        let address = resolution
                            .address()
                            .context("ICF leader section missing address")?;
                        let offset = obj.object.symbol_offset_in_section(symbol, section_index)?;
                        symbols.push((symbol_id, address + opt_input_to_output(deltas, offset)));
                    }
                }
            }

            Ok((obj.file_id, sections, symbols))
        })
        .collect::<Result<Vec<_>>>()?;

    for (file_id, sections, symbols) in updates {
        if let FileLayout::Object(obj) = &mut group_layouts[file_id.group()].files[file_id.file()] {
            for (index, resolution) in sections {
                obj.section_resolutions[index] = resolution;
            }
        }
        for (symbol_id, address) in symbols {
            if let Some(resolution) = &mut resolutions[symbol_id.as_usize()] {
                resolution.raw_value = address;
            }
        }
    }

    Ok(())
}

/// Returns the object and section that contain the code of a section, which is a different section
/// if ICF folded it.
pub(crate) fn section_after_folding<'a, 'data, P: Platform>(
    group_states: &'a [GroupState<'data, P>],
    obj: &'a ObjectLayoutState<'data, P>,
    section_index: object::SectionIndex,
) -> (&'a ObjectLayoutState<'data, P>, object::SectionIndex) {
    if let SectionSlot::IcfFolded(leader) = obj.sections[section_index.0]
        && let FileLayoutState::Object(leader_obj) =
            &group_states[leader.file_id.group()].files[leader.file_id.file()]
    {
        (leader_obj, leader.section_index.into())
    } else {
        (obj, section_index)
    }
}

/// Update resolutions for symbol redirects. Returns, for each symbol that was assigned the value of
/// a single other symbol, the symbol that the value came from.
fn update_redirect_resolutions<'data, P: Platform>(
    symbol_db: &SymbolDb<'data, P>,
    group_layouts: &mut [GroupLayout<'data, P>],
    resolutions: &mut SymbolResolutions<P>,
    output_sections: &OutputSections<'data, P>,
    section_layouts: &OutputSectionMap<OutputRecordLayout>,
    merged_section_layouts: &OutputSectionMap<OutputRecordLayout>,
    sizeof_headers: u64,
    memory_regions: &HashMap<&[u8], MemoryRegion>,
    resolved_location_counters: &[ResolvedLocationCounter],
) -> Result<HashMap<SymbolId, SymbolId>> {
    verbose_timing_phase!("Update symdef resolutions");

    let mut assignment_sources = HashMap::new();

    for group in group_layouts {
        for file in &mut group.files {
            match file {
                FileLayout::Prelude(prelude) => {
                    update_internal_symbols_resolutions(
                        None,
                        &mut prelude.internal_symbols,
                        symbol_db,
                        resolutions,
                        output_sections,
                        merged_section_layouts,
                        merged_section_layouts,
                        memory_regions,
                        sizeof_headers,
                        &[],
                        &mut assignment_sources,
                    )?;
                }
                FileLayout::LinkerScript(script) => {
                    update_internal_symbols_resolutions(
                        Some(&script.input),
                        &mut script.internal_symbols,
                        symbol_db,
                        resolutions,
                        output_sections,
                        merged_section_layouts,
                        section_layouts,
                        memory_regions,
                        sizeof_headers,
                        resolved_location_counters,
                        &mut assignment_sources,
                    )?;
                }
                _ => {}
            }
        }
    }

    Ok(assignment_sources)
}

fn update_internal_symbols_resolutions<'data, P: Platform>(
    input_ref: Option<&InputRef<'data>>,
    internal_symbols: &mut InternalSymbols<'data, P>,
    symbol_db: &SymbolDb<'data, P>,
    resolutions: &mut SymbolResolutions<P>,
    output_sections: &OutputSections<'data, P>,
    merged_section_layouts: &OutputSectionMap<OutputRecordLayout>,
    section_layouts: &OutputSectionMap<OutputRecordLayout>,
    memory_regions: &HashMap<&[u8], MemoryRegion>,
    sizeof_headers: u64,
    resolved_location_counters: &[ResolvedLocationCounter],
    assignment_sources: &mut HashMap<SymbolId, SymbolId>,
) -> Result {
    let range = SymbolIdRange::input(
        internal_symbols.start_symbol_id,
        internal_symbols.symbol_definitions.len(),
    );
    for i in 0..internal_symbols.symbol_definitions.len() {
        let def_info = &internal_symbols.symbol_definitions[i];
        let SymbolPlacement::Redirect(redirect) = &def_info.placement else {
            continue;
        };
        let canonical_symbol_id = (!def_info.name.is_empty())
            .then(|| {
                symbol_db
                    .get_unversioned(&UnversionedSymbolName::prehashed(def_info.name))
                    .map(|id| symbol_db.definition(id))
                    .ok_or_else(|| redirect.missing_target(def_info.name))
            })
            .transpose()?;

        if redirect.is_provide() {
            let canonical_symbol_id =
                canonical_symbol_id.ok_or_else(|| redirect.missing_target(def_info.name))?;
            // PROVIDE must not replace the value or section of an existing definition.
            if canonical_symbol_id != range.offset_to_id(i)
                || resolutions.get(canonical_symbol_id).is_none()
            {
                continue;
            }
        }

        let cur_section_layouts = if matches!(
            redirect.loc,
            SymbolLoc::SectionStartRelative(_)
                | SymbolLoc::SectionEndRelative(_)
                | SymbolLoc::LocationCounter(..)
                | SymbolLoc::LocationCounterRelative(..)
        ) {
            section_layouts
        } else {
            merged_section_layouts
        };

        // Which symbol the value comes from, provided that the expression only has one.
        let mut num_symbols = 0;
        let mut source = None;
        let prior_sources = &*assignment_sources;

        let evaluated = ExpressionContext {
            expr_loc: &redirect.loc,
            input_ref,
            section_layouts: cur_section_layouts,
            output_sections,
            memory_regions,
            symbol_db,
            sizeof_headers,
            resolved_location_counters,
            // During late evaluation of linker scripts, we don't have any part relative symbols.
            laid_out_mem_offsets: &OutputSectionPartMap::default(),
        }
        .evaluate(&redirect.expression, &mut |name| {
            let Some(target_symbol_id) =
                symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name))
            else {
                return Err(redirect.missing_target(name));
            };

            let canonical_target_id = symbol_db.definition(target_symbol_id);

            let resolution = resolutions
                .get(canonical_target_id)
                .ok_or_else(|| redirect.missing_resolution(name))?;

            // The target may have been assigned from another symbol itself. Using what was
            // recorded for it at this point keeps us consistent with the value that we just read.
            num_symbols += 1;
            source = Some(
                prior_sources
                    .get(&canonical_target_id)
                    .copied()
                    .unwrap_or(canonical_target_id),
            );

            // An earlier assignment can be absolute despite having been
            // evaluated at the end of an output section.
            if resolution.flags.is_linker_script_symbol() && resolution.is_absolute() {
                return Ok(SymbolValue::Absolute(resolution.raw_value));
            }

            let section_id = if let Some(loc) = resolutions
                .overridden_symbol_locations
                .get(&canonical_target_id)
            {
                loc.section_id()
            } else if range.contains(canonical_target_id)
                && let SymbolPlacement::Redirect(r) = &internal_symbols.symbol_definitions
                    [range.id_to_offset(canonical_target_id)]
                .placement
            {
                r.loc.section_id()
            } else {
                symbol_db.output_section_id(canonical_target_id)
            };

            if section_id.is_none() && resolution.flags.is_linker_script_symbol() {
                return Ok(SymbolValue::Address(resolution.raw_value));
            }

            Ok(SymbolValue::new(resolution.raw_value, section_id))
        })?;

        let def_info = &mut internal_symbols.symbol_definitions[i];
        let SymbolPlacement::Redirect(redirect) = &mut def_info.placement else {
            continue;
        };

        redirect.update_for_evaluated_value(&evaluated);

        if let Some(canonical_symbol_id) = canonical_symbol_id {
            let resolution = resolutions.resolutions[canonical_symbol_id.as_usize()]
                .as_mut()
                .ok_or_else(|| redirect.missing_resolution(def_info.name))?;
            resolution.raw_value = evaluated.value;
            // A later assignment can replace an earlier one in the same script.
            let reassigned = redirect.kind == RedirectKind::Script
                && canonical_symbol_id != range.offset_to_id(i);
            if reassigned || !range.contains(canonical_symbol_id) {
                // A script assignment between output sections has a location for
                // evaluating '.', even when the result itself is absolute.
                let loc = if evaluated.is_absolute() {
                    SymbolLoc::None
                } else {
                    redirect.loc.clone()
                };
                resolutions
                    .overridden_symbol_locations
                    .insert(canonical_symbol_id, loc);
                resolution
                    .flags
                    .set(ValueFlags::ABSOLUTE, evaluated.is_absolute());
            } else if evaluated.is_absolute() {
                resolution.flags |= ValueFlags::ABSOLUTE;
            }
            match source {
                Some(source) if num_symbols == 1 => {
                    assignment_sources.insert(canonical_symbol_id, source);
                }
                _ => {
                    assignment_sources.remove(&canonical_symbol_id);
                }
            }
        }
    }

    Ok(())
}

/// Update resolutions for all dynamic symbols that our output file defines.
fn update_dynamic_symbol_resolutions<'data, P: Platform>(
    resources: &FinaliseLayoutResources<'_, 'data, P>,
    layouts: &[GroupLayout<'data, P>],
    resolutions: &mut [Option<Resolution<P>>],
) {
    if P::DYNSYM_SECTION_ID.is_none() {
        return;
    }

    verbose_timing_phase!("Update dynamic symbol resolutions");

    let Some(FileLayout::Epilogue(epilogue)) = layouts.last().and_then(|g| g.files.last()) else {
        panic!("Epilogue should be the last file");
    };

    for (index, sym) in resources.dynamic_symbol_definitions.iter().enumerate() {
        let dynamic_symbol_index = NonZeroU32::try_from(epilogue.dynsym_start_index + index as u32)
            .expect("Dynamic symbol definitions should start > 0");
        if let Some(res) = &mut resolutions[sym.symbol_id.as_usize()] {
            res.dynamic_symbol_index = Some(dynamic_symbol_index);
        }
    }
}

fn finalise_all_sizes<'data, P: Platform, A: Arch<Platform = P>>(
    group_states: &mut [GroupState<'data, P>],
    per_symbol_flags: &AtomicPerSymbolFlags,
    resources: &FinaliseSizesResources<'data, '_, P>,
    output_sections: &OutputSections<P>,
) -> Result {
    verbose_timing_phase!("Finalise per-object sizes");

    group_states.par_iter_mut().try_for_each(|state| {
        verbose_timing_phase!("Finalise sizes for group");
        state.finalise_sizes::<A>(per_symbol_flags, resources, output_sections)
    })
}

fn merge_dynamic_symbol_definitions<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    symbol_db: &SymbolDb<'data, P>,
    per_symbol_flags: &AtomicPerSymbolFlags<'_>,
) -> Result<Vec<DynamicSymbolDefinition<'data, P>>> {
    timing_phase!("Merge dynamic symbol definitions");

    let mut dynamic_symbol_definitions = Vec::new();
    for group in group_states {
        dynamic_symbol_definitions.extend(group.common.dynamic_symbol_definitions.iter().copied());
    }

    append_prelude_defsym_dynamic_symbols(
        group_states,
        symbol_db,
        per_symbol_flags,
        &mut dynamic_symbol_definitions,
    )?;

    Ok(dynamic_symbol_definitions)
}

fn create_canonical_plt_entries<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    symbol_db: &SymbolDb<'data, P>,
    per_symbol_flags: &AtomicPerSymbolFlags<'_>,
    dynamic_symbol_definitions: &mut Vec<DynamicSymbolDefinition<'data, P>>,
) -> Result {
    timing_phase!("Create canonical PLT entries");

    for group in group_states {
        for file in &group.files {
            let FileLayoutState::Dynamic(dynamic) = file else {
                continue;
            };

            for symbol_id in dynamic.symbol_id_range {
                if symbol_db.is_canonical(symbol_id)
                    && per_symbol_flags
                        .get_atomic(symbol_id)
                        .get()
                        .needs_canonical_plt()
                {
                    dynamic_symbol_definitions
                        .push(P::create_dynamic_symbol_definition(symbol_db, symbol_id)?);
                }
            }
        }
    }

    Ok(())
}

fn append_prelude_defsym_dynamic_symbols<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    symbol_db: &SymbolDb<'data, P>,
    per_symbol_flags: &AtomicPerSymbolFlags<'_>,
    dynamic_symbol_definitions: &mut Vec<DynamicSymbolDefinition<'data, P>>,
) -> Result {
    if !symbol_db.output_kind.needs_dynsym() {
        return Ok(());
    }

    let Some(first_group) = group_states.first() else {
        return Ok(());
    };
    let Some(FileLayoutState::Prelude(prelude)) = first_group.files.first() else {
        return Ok(());
    };

    let Some(mode) = defsym_default_export_mode(symbol_db) else {
        return Ok(());
    };

    let symbol_id_range = prelude.symbol_id_range;
    for (index, def_info) in prelude
        .internal_symbols
        .symbol_definitions
        .iter()
        .enumerate()
    {
        if !matches!(def_info.placement, SymbolPlacement::Redirect(_)) || def_info.name.is_empty() {
            continue;
        }

        let symbol_id = symbol_id_range.offset_to_id(index);
        let flags = per_symbol_flags.flags_for_symbol(symbol_id);
        let visibility = if def_info.symbol.is_hidden() {
            Visibility::Hidden
        } else {
            Visibility::Default
        };
        if !can_export_global_def(symbol_db, visibility, symbol_id, flags, mode)
            || dynamic_symbol_definitions
                .iter()
                .any(|def| def.symbol_id == symbol_id)
        {
            continue;
        }

        dynamic_symbol_definitions.push(P::create_dynamic_symbol_definition(symbol_db, symbol_id)?);
    }

    Ok(())
}

fn defsym_default_export_mode<P: Platform>(symbol_db: &SymbolDb<P>) -> Option<ExportSymbolsMode> {
    if symbol_db.output_kind.is_shared_object()
        || symbol_db.args.should_export_all_dynamic_symbols()
    {
        Some(ExportSymbolsMode::All)
    } else if symbol_db.export_list.is_some() {
        Some(ExportSymbolsMode::MatchingExportList)
    } else {
        None
    }
}

pub(crate) fn objects_iter<'groups, 'data, P: Platform>(
    group_states: &'groups [GroupState<'data, P>],
) -> impl Iterator<Item = &'groups ObjectLayoutState<'data, P>> + Clone {
    group_states.iter().flat_map(|group| {
        group.files.iter().filter_map(|file| match file {
            FileLayoutState::Object(object) => Some(object),
            _ => None,
        })
    })
}

/// Information about what goes where. Also includes relocation data, since that's computed at the
/// same time.
#[derive(Debug)]
pub struct Layout<'data, P: Platform> {
    pub(crate) symbol_db: SymbolDb<'data, P>,
    pub(crate) symbol_resolutions: SymbolResolutions<P>,
    pub(crate) section_part_layouts: OutputSectionPartMap<OutputRecordLayout>,

    pub(crate) section_layouts: OutputSectionMap<OutputRecordLayout>,

    /// This is like `section_layouts`, but where secondary sections are merged into their primary
    /// section. Values for secondary sections are reset to 0 and should not be used.
    pub(crate) merged_section_layouts: OutputSectionMap<OutputRecordLayout>,

    pub(crate) group_layouts: Vec<GroupLayout<'data, P>>,
    pub(crate) segment_layouts: SegmentLayouts,
    pub(crate) output_sections: OutputSections<'data, P>,
    pub(crate) program_segments: ProgramSegments<P::ProgramSegmentDef>,
    pub(crate) output_order: OutputOrder<'data>,
    pub(crate) non_addressable_counts: P::NonAddressableCounts,
    pub(crate) merged_strings: OutputSectionMap<MergedStringsSection<'data>>,
    pub(crate) merged_string_start_addresses: MergedStringStartAddresses,
    pub(crate) relocation_statistics: OutputSectionMap<AtomicU64>,
    pub(crate) has_static_tls: bool,
    pub(crate) has_variant_pcs: bool,
    pub(crate) has_textrel: bool,
    pub(crate) per_symbol_flags: PerSymbolFlags,
    pub(crate) dynamic_symbol_definitions: Vec<DynamicSymbolDefinition<'data, P>>,
    pub(crate) format_specific: P::LayoutExt<'data>,
    /// Thunk address maps indexed by ThunkBlockId. Each entry maps SymbolId to the memory address
    /// of the thunk for that symbol within the block.
    pub(crate) thunk_block_addresses: Vec<BTreeMap<SymbolId, u64>>,
    /// Address of the landing pad for each thunk target that needs one.
    pub(crate) thunk_landing_pad_addresses: HashMap<SymbolId, u64>,
    /// Landing pads that thunks branch to instead of their targets, on architectures that need
    /// them.
    pub(crate) thunk_landing_pads: crate::thunks::LandingPadPlan,
    /// For each symbol that `--defsym` or a linker script assigned an expression with a single
    /// symbol in it, the symbol that its value came from. That's the symbol at the end of a chain
    /// of such assignments, as they were evaluated.
    pub(crate) assignment_sources: HashMap<SymbolId, SymbolId>,

    pub(crate) compressed_debug_sections: OutputSectionMap<Option<CompressedSection>>,
    pub(crate) gdb_index_data: Option<P::GdbIndexScanResult<'data>>,
    pub(crate) script_sorted_sections: Vec<InputSortedSection>,

    pub(crate) partial_link: PartialLinkSingletons,

    pub(crate) erratum_patches: AtomicU64,
    pub(crate) erratum_padding: AtomicU64,
}

#[derive(Debug, Default)]
pub(crate) struct PartialLinkSingletons {
    output_indexes: std::ops::Range<u32>,
    groups: Vec<SingletonGroupPlan>,
}

#[derive(Debug)]
struct PartialLinkPlan {
    groups: Vec<SingletonGroupPlan>,
    singleton_count: u32,
    section_name_bytes: u64,
}

#[derive(Debug, Clone)]
struct SingletonGroupPlan {
    ordinals: std::ops::Range<u32>,
    section_name_bytes: u64,
}

impl PartialLinkPlan {
    fn build<P: Platform>(
        group_states: &[GroupState<P>],
        section_part_ids: &[PartId],
        args: &P::Args,
    ) -> Result<Option<Self>> {
        if !args.should_output_partial_object() {
            return Ok(None);
        }

        let singleton_id = P::PARTIAL_SINGLETONS_ID
            .context("Partial linking is not supported for this output format")?;

        let group_counts = group_states
            .par_iter()
            .map(|group| {
                let mut singleton_count = 0u32;
                let mut section_name_bytes = 0u64;

                for file in &group.files {
                    let FileLayoutState::Object(object) = file else {
                        continue;
                    };

                    let object_part_ids = &section_part_ids[object.section_id_range.as_usize()];

                    for (raw_index, (slot, &part_id)) in
                        object.sections.iter().zip(object_part_ids).enumerate()
                    {
                        if part_id.output_section_id::<P>() != singleton_id {
                            continue;
                        }
                        // Partial-link custom sections use ordinary loading, including debug sections.
                        match slot {
                            SectionSlot::Loaded(_) => {}
                            SectionSlot::Discard | SectionSlot::Unloaded(_) => continue,
                            _ => bail!(
                                "Internal error: partial-link singleton {} in {} has unexpected state {slot:?}",
                                object.object.section_display_name(SectionIndex(raw_index)),
                                object.input,
                            ),
                        }

                        singleton_count = singleton_count
                            .checked_add(1)
                            .context("Too many partial-link singleton sections")?;
                        section_name_bytes +=
                            object.object.section_name(SectionIndex(raw_index))?.len() as u64 + 1;
                    }
                }

                Ok((singleton_count, section_name_bytes))
            })
            .collect::<Result<Vec<_>>>()?;

        let mut singleton_count = 0u32;
        let mut section_name_bytes = 0u64;
        let groups = group_counts
            .into_iter()
            .map(|(count, name_bytes)| {
                let start = singleton_count;
                singleton_count = singleton_count
                    .checked_add(count)
                    .context("Too many partial-link singleton sections")?;
                section_name_bytes += name_bytes;
                Ok(SingletonGroupPlan {
                    ordinals: start..singleton_count,
                    section_name_bytes: name_bytes,
                })
            })
            .collect::<Result<Vec<_>>>()?;

        Ok(Some(Self {
            groups,
            singleton_count,
            section_name_bytes,
        }))
    }
}

impl PartialLinkSingletons {
    pub(crate) fn group_sizes(&self) -> impl Iterator<Item = (usize, usize)> {
        self.groups
            .iter()
            .map(|group| (group.ordinals.len(), group.section_name_bytes as usize))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.output_indexes.is_empty()
    }

    pub(crate) fn output_index_range(&self) -> std::ops::Range<u32> {
        self.output_indexes.clone()
    }

    pub(crate) fn output_index(&self, singleton: &PartialLinkSingleton) -> u32 {
        self.output_indexes.start + singleton.ordinal
    }
}

impl SingletonGroupPlan {
    fn finalise<P: Platform>(&self, layout: &mut GroupLayout<P>, section_part_ids: &[PartId]) {
        if self.ordinals.is_empty() {
            return;
        }
        let singleton_id = P::PARTIAL_SINGLETONS_ID.unwrap();
        let mut ordinal = self.ordinals.start;
        for file in &mut layout.files {
            let FileLayout::Object(object) = file else {
                continue;
            };
            let part_ids = &section_part_ids[object.section_id_range.as_usize()];
            for (slot, &part_id) in object.sections.iter_mut().zip(part_ids) {
                if part_id.output_section_id::<P>() != singleton_id {
                    continue;
                }
                let section = match *slot {
                    SectionSlot::Loaded(section) => section,
                    SectionSlot::Discard | SectionSlot::Unloaded(_) => continue,
                    _ => unreachable!("Singleton section changed state after planning: {slot:?}"),
                };
                *slot =
                    SectionSlot::PartialLinkSingleton(PartialLinkSingleton { section, ordinal });
                ordinal += 1;
            }
        }
        assert_eq!(ordinal, self.ordinals.end);
    }
}

#[derive(Debug, Default)]
pub(crate) struct SegmentLayouts {
    /// The layout of each of our segments. Segments containing no active output sections will have
    /// been filtered, so don't try to index this by our internal segment IDs.
    pub(crate) segments: Vec<SegmentLayout>,
    pub(crate) tls_layout: Option<OutputRecordLayout>,
}

impl SegmentLayouts {
    fn tls_end_address(&self) -> u64 {
        self.tls_layout.as_ref().map_or(0, |seg| {
            seg.alignment.align_up(seg.mem_offset + seg.mem_size)
        })
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct SegmentLayout {
    pub(crate) id: ProgramSegmentId,
    pub(crate) sizes: OutputRecordLayout,
}

#[derive(Debug)]
pub(crate) struct SymbolResolutions<P: Platform> {
    resolutions: Vec<Option<Resolution<P>>>,

    /// A script assignment can replace a definition from another input without
    /// changing its canonical symbol ID. Keep its new location alongside its value.
    pub(crate) overridden_symbol_locations: HashMap<SymbolId, SymbolLoc>,
}

impl<P: Platform> SymbolResolutions<P> {
    pub(crate) fn replace(
        &mut self,
        symbol_id: SymbolId,
        resolution: Option<Resolution<P>>,
    ) -> Option<Resolution<P>> {
        std::mem::replace(&mut self.resolutions[symbol_id.as_usize()], resolution)
    }

    pub(crate) fn extend(&mut self, resolutions: impl IntoIterator<Item = Option<Resolution<P>>>) {
        self.resolutions.extend(resolutions);
    }

    pub(crate) fn get(&self, symbol_id: SymbolId) -> Option<&Resolution<P>> {
        self.resolutions[symbol_id.as_usize()].as_ref()
    }
}

#[allow(clippy::large_enum_variant)] // Object is large, but also the most common by far.
pub(crate) enum FileLayout<'data, P: Platform> {
    Prelude(PreludeLayout<'data, P>),
    Object(ObjectLayout<'data, P>),
    Dynamic(DynamicLayout<'data, P>),
    SyntheticSymbols(SyntheticSymbolsLayout<'data, P>),
    Epilogue(EpilogueLayout<P>),
    StubLibrary(StubLibraryLayout<P>),
    NotLoaded,
    LinkerScript(LinkerScriptLayoutState<'data, P>),
}

/// Address information for a symbol.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) struct Resolution<P: Platform> {
    /// An address or absolute value.
    pub(crate) raw_value: u64,

    pub(crate) dynamic_symbol_index: Option<NonZeroU32>,

    pub(crate) flags: ValueFlags,

    pub(crate) format_specific: P::ResolutionExt,
}

/// Address information for a section.
#[derive(derive_more::Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) struct SectionResolution {
    #[debug("0x{address:x}")]
    address: u64,
}

/// A symbol's value before allocating common storage or resolving merged sections.
pub(crate) enum ObjectSymbolValue {
    Value(u64),
    Common(crate::platform::CommonSymbol),
    UnloadedSection(object::SectionIndex),
}

pub(crate) fn object_symbol_value<'data, P: Platform>(
    object: &P::File<'data>,
    symbol: &P::SymtabEntry,
    symbol_index: object::SymbolIndex,
    section_resolutions: &[SectionResolution],
    relax_deltas: &RelaxDeltaMap,
) -> Result<ObjectSymbolValue> {
    if let Some(section_index) = object.symbol_section(symbol, symbol_index)? {
        let Some(address) = section_resolutions[section_index.0].address() else {
            return Ok(ObjectSymbolValue::UnloadedSection(section_index));
        };
        let offset = object.symbol_offset_in_section(symbol, section_index)?;
        let offset = opt_input_to_output(relax_deltas.get(section_index.0), offset);
        Ok(ObjectSymbolValue::Value(address + offset))
    } else if let Some(common) = symbol.as_common() {
        Ok(ObjectSymbolValue::Common(common))
    } else {
        Ok(ObjectSymbolValue::Value(symbol.value()))
    }
}

impl SectionResolution {
    pub(crate) fn at(address: u64) -> Self {
        Self { address }
    }

    /// Returns a resolution for a section that we didn't load, or for which we don't have an
    /// address (e.g. string-merge sections).
    pub(crate) fn none() -> SectionResolution {
        SectionResolution { address: u64::MAX }
    }

    pub(crate) fn address(self) -> Option<u64> {
        if self.address == u64::MAX {
            None
        } else {
            Some(self.address)
        }
    }

    /// Converts to a resolution compatible with what's used for symbols.
    pub(crate) fn full_resolution<P: Platform>(self) -> Option<Resolution<P>> {
        let address = self.address()?;
        Some(Resolution::new(address, ValueFlags::empty()))
    }
}

// The large variant is Object. It doesn't matter that it's a lot larger than the others because
// it's also the most common, so there's not actually much wasted space. Note that we can't use
// expect here because the warning doesn't occur on all builds (e.g. wasm).
#[allow(clippy::large_enum_variant)]
pub(crate) enum FileLayoutState<'data, P: Platform> {
    Prelude(PreludeLayoutState<'data, P>),
    Object(ObjectLayoutState<'data, P>),
    Dynamic(DynamicLayoutState<'data, P>),
    StubLibrary(StubLibraryLayoutState<'data, P>),
    NotLoaded(NotLoaded),
    SyntheticSymbols(SyntheticSymbolsLayoutState<'data, P>),
    Epilogue(EpilogueLayoutState<P>),
    LinkerScript(LinkerScriptLayoutState<'data, P>),
}

/// Data that doesn't come from any input files, but needs to be written by the linker.
pub(crate) struct PreludeLayoutState<'data, P: Platform> {
    file_id: FileId,
    symbol_id_range: SymbolIdRange,
    internal_symbols: InternalSymbols<'data, P>,
    entry_symbol_id: Option<SymbolId>,
    identity: String,
    header_info: Option<HeaderInfo>,
    dynamic_linker: Option<CString>,
    pub(crate) format_specific: P::PreludeLayoutStateExt,
}

pub(crate) struct SyntheticSymbolsLayoutState<'data, P: Platform> {
    file_id: FileId,
    symbol_id_range: SymbolIdRange,
    internal_symbols: InternalSymbols<'data, P>,
    start_stop_sections: Option<OutputSectionMap<Vec<resolution::StartStopCandidate<P>>>>,
}

pub(crate) struct EpilogueLayoutState<P: Platform> {
    format_specific: P::EpilogueLayoutExt,
}

#[derive(Debug)]
pub(crate) struct StubLibraryLayoutState<'data, P: Platform> {
    input: InputRef<'data>,
    file_id: FileId,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) format_specific: P::StubLibraryLayoutStateExt,
}

#[derive(Debug)]
pub(crate) struct StubLibraryLayout<P: Platform> {
    pub(crate) format_specific: P::StubLibraryLayoutExt,
}

#[derive(Debug)]
pub(crate) struct LinkerScriptLayoutState<'data, P: Platform> {
    file_id: FileId,
    input: InputRef<'data>,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) internal_symbols: InternalSymbols<'data, P>,
}

#[derive(Debug)]
pub(crate) struct SyntheticSymbolsLayout<'data, P: Platform> {
    pub(crate) internal_symbols: InternalSymbols<'data, P>,
}

#[derive(Debug)]
pub(crate) struct EpilogueLayout<P: Platform> {
    pub(crate) format_specific: P::EpilogueLayoutExt,
    pub(crate) dynsym_start_index: u32,
}

#[derive(Debug)]
pub(crate) struct ObjectLayout<'data, P: Platform> {
    pub(crate) input: InputRef<'data>,
    pub(crate) file_id: FileId,
    pub(crate) object: &'data P::File<'data>,
    pub(crate) section_groups: crate::comdat::ObjectSectionGroups<'data>,
    pub(crate) sections: Vec<SectionSlot>,
    pub(crate) relocations: P::RelocationSections,
    pub(crate) section_resolutions: Vec<SectionResolution>,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) section_id_range: SectionIdRange,

    /// SFrame section ranges for this object, relative to the start of the .sframe output section.
    pub(crate) sframe_ranges: Vec<std::ops::Range<usize>>,

    /// Sparse map from section index to relaxation delta details.
    pub(crate) section_relax_deltas: RelaxDeltaMap,

    /// Which ThunkBlock holds primary thunks for this object. Used during relocation writing to
    /// look up the thunk address for out-of-range branch targets.
    pub(crate) thunk_block_id: crate::thunks::ThunkBlockId,

    /// Whether this object is responsible for writing the thunks in its ThunkBlock.
    pub(crate) owns_thunk_block: bool,

    /// AArch64 erratum identified for input sections.
    pub(crate) erratum_sections: HashMap<usize, ErratumSectionInfo>,
}

#[derive(Debug)]
pub(crate) struct PreludeLayout<'data, P: Platform> {
    pub(crate) entry_symbol_id: Option<SymbolId>,
    pub(crate) identity: String,
    pub(crate) header_info: HeaderInfo,
    pub(crate) internal_symbols: InternalSymbols<'data, P>,
    pub(crate) dynamic_linker: Option<CString>,
    pub(crate) format_specific: P::PreludeLayoutExt,
}

#[derive(Debug)]
pub(crate) struct InternalSymbols<'data, P: Platform> {
    pub(crate) symbol_definitions: Vec<InternalSymDefInfo<'data, P>>,
    pub(crate) start_symbol_id: SymbolId,
}

#[derive(Debug)]
pub(crate) struct DynamicLayout<'data, P: Platform> {
    pub(crate) file_id: FileId,
    input: InputRef<'data>,

    /// The name we'll put into the binary to tell the dynamic loader what to load.
    pub(crate) lib_name: &'data [u8],

    pub(crate) symbol_id_range: SymbolIdRange,

    pub(crate) object: &'data P::File<'data>,

    pub(crate) format_specific: P::DynamicLayoutExt<'data>,
}

pub(crate) trait HandlerData {
    fn symbol_id_range(&self) -> SymbolIdRange;

    fn file_id(&self) -> FileId;
}

trait SymbolRequestHandler<'data, P: Platform>: std::fmt::Display + HandlerData {
    fn finalise_symbol_sizes<A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        symbol_flags: &AtomicPerSymbolFlags,
        resources: &FinaliseSizesResources<'data, '_, P>,
    ) -> Result {
        let symbol_db = resources.symbol_db;

        let _file_span = symbol_db.args.common().trace_span_for_file(self.file_id());
        let symbol_id_range = self.symbol_id_range();

        for (local_index, atomic_flags) in symbol_flags.range(symbol_id_range).iter().enumerate() {
            let symbol_id = symbol_id_range.offset_to_id(local_index);
            if !symbol_db.is_canonical(symbol_id) {
                continue;
            }
            let flags = atomic_flags.get();

            P::finalise_sizes_for_symbol(common, symbol_db, symbol_id, flags)?;

            P::allocate_resolution::<A>(
                flags,
                &mut common.mem_sizes,
                symbol_db.output_kind,
                symbol_db.args,
                flags.is_linker_script_symbol(),
            );
        }

        Ok(())
    }

    fn load_symbol<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        _scope: &Scope<'scope>,
    ) -> Result;
}

pub(crate) fn export_dynamic<'data, P: Platform>(
    common: &mut CommonGroupState<'data, P>,
    symbol_id: SymbolId,
    symbol_db: &SymbolDb<'data, P>,
) -> Result {
    common
        .dynamic_symbol_definitions
        .push(P::create_dynamic_symbol_definition(symbol_db, symbol_id)?);

    Ok(())
}

/// Computes how much to allocate for a particular resolution. This is intended for debug assertions
/// when we're writing, to make sure that we would have allocated memory before we write.
pub(crate) fn compute_allocations<P: Platform, A: Arch<Platform = P>>(
    resolution: &Resolution<P>,
    output_kind: OutputKind,
    args: &P::Args,
) -> OutputSectionPartMap<u64> {
    let mut sizes =
        OutputSectionPartMap::with_dense_size(crate::part_id::regular_part_base::<P>().as_usize());
    P::allocate_resolution::<A>(resolution.flags, &mut sizes, output_kind, args, false);
    sizes
}

impl<'data, P: Platform> HandlerData for ObjectLayoutState<'data, P> {
    fn file_id(&self) -> FileId {
        self.file_id
    }

    fn symbol_id_range(&self) -> SymbolIdRange {
        self.symbol_id_range
    }
}

impl<'data, P: Platform> SymbolRequestHandler<'data, P> for ObjectLayoutState<'data, P> {
    fn load_symbol<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        resources: &GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        _scope: &Scope<'scope>,
    ) -> Result {
        debug_assert_bail!(
            resources.symbol_db.is_canonical(symbol_id),
            "Tried to load symbol in a file that doesn't hold the definition: {}",
            resources.symbol_debug(symbol_id)
        );

        let object_symbol_index = self.symbol_id_range.id_to_input(symbol_id);
        let local_symbol = self.object.symbol(object_symbol_index)?;

        if let Some(gc_unit) =
            P::gc_unit_for_symbol(self.object, local_symbol, object_symbol_index)?
        {
            queue
                .local_work
                .push(WorkItem::LoadGcUnit(GcLoadRequest::new(
                    self.file_id,
                    gc_unit,
                )));
        } else if let Some(common_symbol) = local_symbol.as_common()
            // A relocatable object keeps its COMMON symbols as COMMON, so they don't get any space.
            && !resources.symbol_db.args.should_output_partial_object()
        {
            // A relocation that needs nothing from the symbol (e.g. one that's been relaxed to a
            // no-op) still requests it, so we can get here before the symbol has a resolution, or
            // more than once. Space is only assigned to COMMON symbols that have a resolution, so
            // that's when we allocate, and we do so only once.
            if resources
                .per_symbol_flags
                .flags_for_symbol(symbol_id)
                .has_resolution()
                && self.allocated_common_symbols.insert(symbol_id)
            {
                let common_symbol = resources
                    .symbol_db
                    .merged_common_symbol(symbol_id, common_symbol);
                // The size comes from the input file, can't be trusted.
                common
                    .allocated(common_symbol.part_id)
                    .checked_add(common_symbol.size)
                    .context("The combined size of COMMON symbols is too large")?;
                common.allocate(common_symbol.part_id, common_symbol.size);
            }
        }

        Ok(())
    }
}

impl<'data, P: Platform> HandlerData for DynamicLayoutState<'data, P> {
    fn symbol_id_range(&self) -> SymbolIdRange {
        self.symbol_id_range
    }

    fn file_id(&self) -> FileId {
        self.file_id
    }
}

impl<'data, P: Platform> SymbolRequestHandler<'data, P> for DynamicLayoutState<'data, P> {
    fn load_symbol<'scope, A: Arch<Platform = P>>(
        &mut self,
        _common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        resources: &GraphResources<'data, 'scope, P>,
        _queue: &mut LocalWorkQueue<P>,
        _scope: &Scope<'scope>,
    ) -> Result {
        let local_index = object::SymbolIndex(symbol_id.to_offset(self.symbol_id_range()));
        self.object.dynamic_symbol_used(local_index, self)?;

        // Check for arch-specific VARIANT_PCS flags.
        if A::is_symbol_variant_pcs(self.object, local_index) {
            resources
                .has_variant_pcs
                .store(true, atomic::Ordering::Relaxed);
        }

        Ok(())
    }
}

impl<P: Platform> HandlerData for PreludeLayoutState<'_, P> {
    fn file_id(&self) -> FileId {
        self.file_id
    }

    fn symbol_id_range(&self) -> SymbolIdRange {
        self.symbol_id_range
    }
}

impl<'data, P: Platform> SymbolRequestHandler<'data, P> for PreludeLayoutState<'data, P> {
    fn load_symbol<'scope, A: Arch<Platform = P>>(
        &mut self,
        _common: &mut CommonGroupState<'data, P>,
        _symbol_id: SymbolId,
        _resources: &GraphResources<'data, 'scope, P>,
        _queue: &mut LocalWorkQueue<P>,
        _scope: &Scope<'scope>,
    ) -> Result {
        Ok(())
    }
}

impl<'data, P: Platform> PreludeLayoutState<'data, P> {
    /// Export a prelude symbol because a linked shared object references it.
    fn export_dynamic(
        &self,
        common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        resources: &GraphResources<'data, '_, P>,
    ) -> Result {
        if !resources.symbol_db.output_kind.needs_dynsym() {
            return Ok(());
        }
        if !self.symbol_id_range.contains(symbol_id) {
            bail!(
                "Tried to export {} from the prelude, which does not define it",
                resources.symbol_debug(symbol_id)
            );
        }

        let def_info =
            &self.internal_symbols.symbol_definitions[self.symbol_id_range.id_to_offset(symbol_id)];
        if def_info.name.is_empty() {
            return Ok(());
        }

        let visibility = if def_info.symbol.is_hidden() {
            Visibility::Hidden
        } else {
            Visibility::Default
        };
        let flags = resources.per_symbol_flags.flags_for_symbol(symbol_id);
        if !can_export_global_def(
            resources.symbol_db,
            visibility,
            symbol_id,
            flags,
            ExportSymbolsMode::All,
        ) {
            return Ok(());
        }

        let old_flags = resources
            .per_symbol_flags
            .get_atomic(symbol_id)
            .fetch_or(ValueFlags::EXPORT_DYNAMIC);
        if !old_flags.needs_export_dynamic() {
            export_dynamic(common, symbol_id, resources.symbol_db)?;
        }
        Ok(())
    }
}

impl<P: Platform> HandlerData for LinkerScriptLayoutState<'_, P> {
    fn symbol_id_range(&self) -> SymbolIdRange {
        self.symbol_id_range
    }

    fn file_id(&self) -> FileId {
        self.file_id
    }
}

impl<'data, P: Platform> SymbolRequestHandler<'data, P> for LinkerScriptLayoutState<'data, P> {
    fn load_symbol<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        let offset = self.symbol_id_range.id_to_offset(symbol_id);
        let def_info = &self.internal_symbols.symbol_definitions[offset];
        InternalSymbols::activate_symbol_def::<A>(
            common, symbol_id, def_info, true, resources, queue, scope,
        )
    }
}

impl<P: Platform> HandlerData for StubLibraryLayoutState<'_, P> {
    fn file_id(&self) -> FileId {
        self.file_id
    }

    fn symbol_id_range(&self) -> SymbolIdRange {
        self.symbol_id_range
    }
}

impl<'data, P: Platform> SymbolRequestHandler<'data, P> for StubLibraryLayoutState<'data, P> {
    fn load_symbol<'scope, A: Arch<Platform = P>>(
        &mut self,
        _common: &mut CommonGroupState<'data, P>,
        _symbol_id: SymbolId,
        _resources: &GraphResources<'data, 'scope, P>,
        _queue: &mut LocalWorkQueue<P>,
        _scope: &Scope<'scope>,
    ) -> Result {
        Ok(())
    }
}

impl<P: Platform> HandlerData for SyntheticSymbolsLayoutState<'_, P> {
    fn file_id(&self) -> FileId {
        self.file_id
    }

    fn symbol_id_range(&self) -> SymbolIdRange {
        self.symbol_id_range
    }
}

impl<'data, P: Platform> SymbolRequestHandler<'data, P> for SyntheticSymbolsLayoutState<'data, P> {
    fn load_symbol<'scope, A: Arch<Platform = P>>(
        &mut self,
        _common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        resources: &'scope GraphResources<'data, 'scope, P>,
        _queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        let def_info =
            &self.internal_symbols.symbol_definitions[self.symbol_id_range.id_to_offset(symbol_id)];

        if let Some(output_section_id) = def_info.section_id()
            && let Some(start_stop_sections) = &mut self.start_stop_sections
        {
            // We've gotten a request to load a __start_ / __stop_ symbol, send requests to load all
            // sections that would go into that section.
            for candidate in take(start_stop_sections.get_mut(output_section_id)) {
                let request = GcLoadRequest::new(candidate.file_id, candidate.gc_unit);
                resources.send_work::<A>(
                    request.file_id,
                    WorkItem::LoadGcUnit(request),
                    resources,
                    scope,
                );
            }
        }

        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct CommonGroupState<'data, P: Platform> {
    mem_sizes: OutputSectionPartMap<u64>,

    section_attributes: HashMap<OutputSectionId, P::SectionAttributes>,

    /// Dynamic symbols that need to be defined. Because of the ordering requirements for symbol
    /// hashes, these get defined by the epilogue. The object on which a particular dynamic symbol
    /// is stored is non-deterministic and is whichever object first requested export of that
    /// symbol. That's OK though because the epilogue will sort all dynamic symbols.
    dynamic_symbol_definitions: Vec<DynamicSymbolDefinition<'data, P>>,

    pub(crate) format_specific: P::CommonGroupStateExt,
}

impl<'data, P: Platform> CommonGroupState<'data, P> {
    fn new(output_sections: &OutputSections<P>) -> Self {
        Self {
            mem_sizes: output_sections.new_part_map(),
            section_attributes: Default::default(),
            dynamic_symbol_definitions: Default::default(),
            format_specific: Default::default(),
        }
    }

    fn validate_sizes(&self) -> Result {
        P::validate_sizes(&self.mem_sizes)
    }

    fn finalise_layout(
        &self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        section_layouts: &OutputSectionMap<OutputRecordLayout>,
    ) -> u32 {
        let mut strtab_offset_start = 0;
        if let Some((strtab_section_id, strtab_part_id)) =
            P::STRTAB_SECTION_ID.and_then(|section_id| {
                P::single_part_id(section_id).map(|part_id| (section_id, part_id))
            })
        {
            let offset = memory_offsets.get_mut(strtab_part_id);
            strtab_offset_start = (*offset - section_layouts.get(strtab_section_id).mem_offset)
                .try_into()
                .expect("Symbol string table overflowed 32 bits");
            *offset += self.mem_sizes.get(strtab_part_id);
        }

        for section_id in [
            P::SYMTAB_LOCAL_SECTION_ID,
            P::SYMTAB_GLOBAL_SECTION_ID,
            P::SYMTAB_SHNDX_LOCAL_SECTION_ID,
            P::SYMTAB_SHNDX_GLOBAL_SECTION_ID,
            P::GDB_INDEX_SECTION_ID,
        ]
        .into_iter()
        .flatten()
        {
            if let Some(part_id) = P::single_part_id(section_id) {
                memory_offsets.increment(part_id, self.mem_sizes.get(part_id));
            }
        }

        strtab_offset_start
    }

    pub(crate) fn allocate(&mut self, part_id: PartId, size: u64) {
        self.mem_sizes.increment(part_id, size);
    }

    /// Returns the number of bytes allocated so far in this group for `part_id`.
    pub(crate) fn allocated(&self, part_id: PartId) -> u64 {
        self.mem_sizes.get(part_id)
    }

    /// Gives back `size` bytes that were allocated for `part_id` but that we won't use.
    pub(crate) fn deallocate(&mut self, part_id: PartId, size: u64) {
        let allocated = self.mem_sizes.get_mut(part_id);
        *allocated = allocated
            .checked_sub(size)
            .expect("Deallocated more than was allocated");
    }

    fn store_section_attributes(
        &mut self,
        part_id: PartId,
        header: &P::SectionHeader,
        output_sections: &OutputSections<P>,
    ) {
        let new_attributes = P::section_attributes(header, part_id.alignment(output_sections));

        match self
            .section_attributes
            .entry(part_id.output_section_id::<P>())
        {
            hashbrown::hash_map::Entry::Occupied(occupied_entry) => {
                occupied_entry.into_mut().merge(new_attributes);
            }
            hashbrown::hash_map::Entry::Vacant(vacant_entry) => {
                vacant_entry.insert(new_attributes);
            }
        }
    }
}

pub(crate) struct ObjectLayoutState<'data, P: Platform> {
    pub(crate) input: InputRef<'data>,
    pub(crate) file_id: FileId,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) section_id_range: SectionIdRange,
    pub(crate) object: &'data P::File<'data>,

    pub(crate) section_groups: crate::comdat::ObjectSectionGroups<'data>,

    /// Info about each of our sections. Indexed the same as the sections in the input object.
    pub(crate) sections: Vec<SectionSlot>,

    /// (linked-to section, `SHF_LINK_ORDER` section) pairs, sorted by linked-to section.
    link_order_dependents: Vec<(SectionIndex, SectionIndex)>,

    /// Mapping from sections to their corresponding relocation section.
    pub(crate) relocations: P::RelocationSections,

    pub(crate) format_specific: P::ObjectLayoutStateExt<'data>,

    /// Sparse map from section index to relaxation delta details, built during `finalise_sizes`
    /// and later transferred to `ObjectLayout`.
    section_relax_deltas: RelaxDeltaMap,

    pub(crate) script_sorted_sections: Vec<ScriptSortedSectionDetail>,

    /// Which ThunkBlock handles primary-part thunks for this object.
    pub(crate) thunk_block_id: ThunkBlockId,

    /// Whether this object is responsible for writing the thunk block.
    pub(crate) owns_thunk_block: bool,

    /// Total bytes of primary-function-part sections that survived GC. Used to help determine
    /// distances for range-extension thunks.
    pub(crate) post_gc_primary_bytes: u64,

    // Sections with erratum sequences are rare, so use a sparse map.
    pub(crate) erratum_sections: HashMap<usize, ErratumSectionInfo>,

    /// COMMON symbols that we've allocated space for. These are rare, so use a sparse set.
    allocated_common_symbols: HashSet<SymbolId>,
}

#[derive(Debug, Default)]
pub(crate) struct LocalWorkQueue<P: Platform> {
    /// The index of the worker that owns this queue.
    index: usize,

    /// Work that needs to be processed by the worker that owns this queue.
    local_work: Vec<WorkItem<P>>,
}

pub(crate) struct DynamicLayoutState<'data, P: Platform> {
    pub(crate) object: &'data P::File<'data>,
    input: InputRef<'data>,
    file_id: FileId,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) lib_name: &'data [u8],

    pub(crate) format_specific: P::DynamicLayoutStateExt<'data>,
}

#[derive(derive_more::Debug, Clone, Copy)]
pub(crate) struct DynamicSymbolDefinition<'data, P: Platform> {
    pub(crate) symbol_id: SymbolId,
    #[debug("{:?}", String::from_utf8_lossy(name))]
    pub(crate) name: &'data [u8],
    pub(crate) format_specific: P::DynamicSymbolDefinitionExt,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Section {
    /// Size in the output, including reserved erratum padding. This starts as the input section
    /// size, then may be reduced by relaxation-induced byte deletions during `scan_relaxations`.
    pub(crate) size: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SortedSection {
    pub(crate) address: u64,
    pub(crate) section: Section,
    pub(crate) is_debug_info: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PartialLinkSingleton {
    pub(crate) section: Section,
    pub(crate) ordinal: u32,
}

#[derive(Debug)]
pub(crate) struct GroupLayout<'data, P: Platform> {
    pub(crate) files: Vec<FileLayout<'data, P>>,

    /// The offset in .dynstr at which we'll start writing.
    pub(crate) dynstr_start_offset: u32,

    /// The offset in .strtab at which we'll start writing.
    pub(crate) strtab_start_offset: u32,

    pub(crate) symtab_local_start_index: u32,
    pub(crate) symtab_global_start_index: u32,

    pub(crate) mem_sizes: OutputSectionPartMap<u64>,
    pub(crate) file_sizes: OutputSectionPartMap<usize>,

    pub(crate) format_specific: P::GroupLayoutExt,
}

#[derive(Debug)]
pub(crate) struct GroupState<'data, P: Platform> {
    queue: LocalWorkQueue<P>,
    pub(crate) files: Vec<FileLayoutState<'data, P>>,
    pub(crate) common: CommonGroupState<'data, P>,
    num_symbols: usize,
}

/// The sizes and positions of either a segment or an output section. Note, we use usize for file
/// offsets and sizes, since we mmap our output file, so we're frequently working with in-memory
/// slices. This means that if we were linking on a 32 bit system that we'd be limited to file
/// offsets that were 32 bits. This isn't a loss though, since we couldn't mmap an output file where
/// that would be a problem on a 32 bit system.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutputRecordLayout {
    pub(crate) file_size: usize,
    pub(crate) mem_size: u64,
    pub(crate) alignment: Alignment,
    pub(crate) file_offset: usize,
    pub(crate) mem_offset: u64,
    pub(crate) lma_offset: u64,
}

pub(crate) struct GraphResources<'data, 'scope, P: Platform> {
    pub(crate) symbol_db: &'scope SymbolDb<'data, P>,

    output_sections: &'scope OutputSections<'data, P>,

    worker_slots: Vec<Mutex<WorkerSlot<'data, P>>>,

    errors: Mutex<MultiErrorBuilder>,

    pub(crate) per_symbol_flags: &'scope AtomicPerSymbolFlags<'scope>,

    /// Sections that we'll keep, even if their total size is zero.
    must_keep_sections: OutputSectionMap<AtomicBool>,

    pub(crate) has_static_tls: AtomicBool,

    pub(crate) has_textrel: AtomicBool,

    has_variant_pcs: AtomicBool,

    pub(crate) thunk_layout_builder: Option<crate::thunks::ThunkLayoutBuilder>,

    pub(crate) layout_resources_ext: P::LayoutResourcesExt<'data>,
}

pub(crate) struct FinaliseLayoutResources<'scope, 'data, P: Platform> {
    pub(crate) symbol_db: &'scope SymbolDb<'data, P>,
    pub(crate) per_symbol_flags: &'scope PerSymbolFlags,
    output_sections: &'scope OutputSections<'data, P>,
    output_order: &'scope OutputOrder<'data>,
    pub(crate) section_layouts: &'scope OutputSectionMap<OutputRecordLayout>,
    merged_string_start_addresses: &'scope MergedStringStartAddresses,
    merged_strings: &'scope OutputSectionMap<MergedStringsSection<'data>>,
    dynamic_symbol_definitions: &'scope [DynamicSymbolDefinition<'data, P>],
    segment_layouts: &'scope SegmentLayouts,
    program_segments: &'scope ProgramSegments<P::ProgramSegmentDef>,
    script_sorted_sections: &'scope [InputSortedSection],
    pub(crate) format_specific: &'scope P::FinaliseSizesExt<'data>,

    pub(crate) thunk_blocks: &'scope [crate::thunks::ThunkBlock],

    /// Per-thunk-block addresses-maps. We could store this on ObjectLayoutState, but only a small
    /// fraction of the input objects will be thunk-block owners, so it'd seem wasteful. Instead we
    /// put it here and wrap each map in a mutex. Since each map is only written by its owner, each
    /// mutex should only ever get locked once during its lifetime.
    pub(crate) thunk_block_addresses: &'scope Vec<Mutex<BTreeMap<SymbolId, u64>>>,
    pub(crate) thunk_landing_pads: &'scope crate::thunks::LandingPadPlan,
    pub(crate) thunk_landing_pad_addresses: &'scope Mutex<HashMap<SymbolId, u64>>,
}

#[derive(Copy, Clone, Debug)]
enum WorkItem<P: Platform> {
    /// The symbol's resolution flags have been made non-empty. The object that owns the symbol
    /// should perform any additional actions required, e.g. load the section that contains the
    /// symbol and process any relocations for that section.
    LoadGlobalSymbol(SymbolId),

    /// A direct reference to a dynamic symbol has been encountered. The symbol should be defined in
    /// BSS with a copy relocation.
    CopyRelocateSymbol(SymbolId),

    /// A request to load a particular GC unit.
    LoadGcUnit(GcLoadRequest<P>),

    /// Requests that the specified symbol be exported as a dynamic symbol. Will be ignored if the
    /// object that defines the symbol is not loaded or is itself a shared object.
    ExportDynamic(SymbolId),
}

#[derive(Copy, Clone, Debug)]
struct GcLoadRequest<P: Platform> {
    file_id: FileId,

    gc_unit: P::GcUnit,
}

impl<P: Platform> WorkItem<P> {
    fn file_id(self, symbol_db: &SymbolDb<P>) -> FileId {
        match self {
            WorkItem::LoadGlobalSymbol(s) | WorkItem::CopyRelocateSymbol(s) => {
                symbol_db.file_id_for_symbol(s)
            }
            WorkItem::LoadGcUnit(s) => s.file_id,
            WorkItem::ExportDynamic(symbol_id) => symbol_db.file_id_for_symbol(symbol_id),
        }
    }
}

pub(crate) struct MemoryRegion {
    pub(crate) origin: u64,
    pub(crate) length: u64,
}

impl<'data, P: Platform> Layout<'data, P> {
    pub(crate) fn file_size(&self) -> u64 {
        let mut file_size = 0;
        self.section_layouts
            .for_each(|_, s| file_size = file_size.max(s.file_offset + s.file_size));
        file_size as u64
    }

    pub(crate) fn prelude(&self) -> &PreludeLayout<'data, P> {
        let Some(FileLayout::Prelude(i)) = self.group_layouts.first().and_then(|g| g.files.first())
        else {
            panic!("Prelude layout not found at expected offset");
        };
        i
    }

    pub(crate) fn args(&self) -> &'data P::Args {
        self.symbol_db.args
    }

    /// Rebuilds merged section records and segment file and memory bounds from the current section
    /// layouts. Does not change section layouts, update part or group allocations, or update symbol
    /// resolutions.
    pub(crate) fn refresh_file_layouts(&mut self, file_layout: SegmentFileLayout) -> Result {
        self.merged_section_layouts =
            merge_secondary_parts(&self.output_sections, &self.section_layouts);

        let mut header_info = self.prelude().header_info.clone();
        self.segment_layouts = compute_segment_layout::<P>(
            &self.section_layouts,
            &self.output_sections,
            &self.output_order,
            &self.program_segments,
            &mut header_info,
            self.args(),
            file_layout,
        )?;
        Ok(())
    }

    pub(crate) fn symbol_debug<'layout>(
        &'layout self,
        symbol_id: SymbolId,
    ) -> SymbolDebug<'layout, 'data, P> {
        self.symbol_db
            .symbol_debug(&self.per_symbol_flags, symbol_id)
    }

    #[inline(always)]
    pub(crate) fn merged_symbol_resolution(&self, symbol_id: SymbolId) -> Option<Resolution<P>> {
        self.symbol_resolution_with_flags(symbol_id, self.flags_for_symbol(symbol_id))
    }

    #[inline(always)]
    pub(crate) fn symbol_resolution_with_flags(
        &self,
        symbol_id: SymbolId,
        flags: ValueFlags,
    ) -> Option<Resolution<P>> {
        self.local_symbol_resolution(self.symbol_db.definition(symbol_id))
            .copied()
            .map(|mut res| {
                res.flags.merge(flags);
                res
            })
    }

    pub(crate) fn local_symbol_resolution(&self, symbol_id: SymbolId) -> Option<&Resolution<P>> {
        self.symbol_resolutions.get(symbol_id)
    }

    pub(crate) fn resolutions_in_range(
        &self,
        range: SymbolIdRange,
    ) -> impl Iterator<Item = (SymbolId, Option<&Resolution<P>>)> {
        self.symbol_resolutions.resolutions[range.as_usize()]
            .iter()
            .enumerate()
            .map(move |(i, res)| (range.offset_to_id(i), res.as_ref()))
    }

    pub(crate) fn resolved_entry_symbol_address(&self) -> Result<Option<u64>> {
        let Some(symbol_id) = self.prelude().entry_symbol_id else {
            return Ok(None);
        };
        let resolution = self.local_symbol_resolution(symbol_id).with_context(|| {
            format!(
                "Entry point symbol was defined, but didn't get loaded. {}",
                self.symbol_debug(symbol_id)
            )
        })?;

        if !(resolution.flags().has_link_time_address()
            || resolution.flags().is_absolute()
            || self.symbol_db.output_kind.is_shared_object())
        {
            return Ok(None);
        }

        Ok(Some(resolution.value()))
    }

    pub(crate) fn tls_start_address(&self) -> u64 {
        // If we don't have a TLS segment then the value we return won't really matter.
        self.segment_layouts
            .tls_layout
            .as_ref()
            .map_or(0, |seg| seg.mem_offset)
    }

    pub(crate) fn tls_start_address_aligned(&self) -> u64 {
        self.segment_layouts
            .tls_layout
            .as_ref()
            .map_or(0, |seg| seg.alignment.align_down(seg.mem_offset))
    }

    /// Returns the memory address of the end of the TLS segment rounded up to its alignment.
    pub(crate) fn tls_end_address(&self) -> u64 {
        self.segment_layouts.tls_end_address()
    }

    /// Returns the memory address of the start of the TLS segment used by the AArch64.
    pub(crate) fn tls_start_address_aarch64(&self) -> u64 {
        self.segment_layouts.tls_layout.as_ref().map_or(0, |seg| {
            seg.alignment
                .align_down(seg.mem_offset - linker_utils::aarch64::TLS_TCB_SIZE)
        })
    }

    pub(crate) fn tlv_data_start_address(&self) -> u64 {
        self.output_sections
            .ids_with_info()
            .filter(|(_, info)| info.section_attributes.is_tls())
            .map(|(id, _)| self.section_layouts.get(id).mem_offset)
            .min()
            .unwrap_or(0)
    }

    pub(crate) fn layout_data(&self) -> linker_layout::Layout {
        let thunk_count = self.thunk_count();

        let files = self
            .group_layouts
            .iter()
            .flat_map(|group| {
                group.files.iter().filter_map(|file| match file {
                    FileLayout::Object(obj) => Some(linker_layout::InputFile {
                        path: obj.input.file.filename.to_owned(),
                        archive_entry: obj.input.entry.as_ref().map(|e| {
                            linker_layout::ArchiveEntryInfo {
                                range: e.byte_range(),
                                identifier: e.identifier.as_slice().to_owned(),
                            }
                        }),
                        sections: obj
                            .section_resolutions
                            .iter()
                            .enumerate()
                            .zip(obj.object.section_iter())
                            .zip(&obj.sections)
                            .map(|(((idx, res), section), section_slot)| {
                                let part_id = obj.section_part_id(
                                    object::SectionIndex(idx),
                                    &self.symbol_db.section_part_ids,
                                );
                                let primary_id = self
                                    .output_sections
                                    .primary_output_section(part_id.output_section_id::<P>());
                                let output_flags = self.output_sections.section_flags(primary_id);

                                (matches!(section_slot, SectionSlot::Loaded(..))
                                    && output_flags.is_alloc()
                                    && obj.object.section_size(section).is_ok_and(|s| s > 0))
                                .then(|| {
                                    let address = res.address;
                                    let size = match section_slot {
                                        SectionSlot::Loaded(sec) => {
                                            sec.content_size(obj.erratum_sections.get(&idx))
                                        }
                                        _ => obj.object.section_size(section).unwrap(),
                                    };
                                    linker_layout::Section {
                                        mem_range: address..(address + size),
                                    }
                                })
                            })
                            .collect(),
                        temporary: obj.input.file.modifiers.temporary,
                    }),
                    _ => None,
                })
            })
            .collect();

        linker_layout::Layout {
            files,
            metrics: linker_layout::Metrics { thunk_count },
        }
    }

    fn thunk_count(&self) -> u64 {
        self.thunk_block_addresses
            .iter()
            .map(|m| m.len() as u64)
            .sum()
    }

    pub(crate) fn flags_for_symbol(&self, symbol_id: SymbolId) -> ValueFlags {
        self.symbol_db
            .flags_for_symbol(&self.per_symbol_flags, symbol_id)
    }

    pub(crate) fn file_layout(&self, file_id: FileId) -> &FileLayout<'data, P> {
        let group_layout = &self.group_layouts[file_id.group()];
        &group_layout.files[file_id.file()]
    }

    pub(crate) fn section_relax_deltas<'a>(
        &'a self,
        object: &'a ObjectLayout<'_, P>,
        section_index: object::SectionIndex,
    ) -> Option<&'a SectionRelaxDeltas> {
        match object.sections[section_index.0] {
            SectionSlot::IcfFolded(leader) => match self.file_layout(leader.file_id) {
                FileLayout::Object(leader_obj) => leader_obj
                    .section_relax_deltas
                    .get(leader.section_index.as_usize()),
                _ => None,
            },
            _ => object.section_relax_deltas.get(section_index.0),
        }
    }

    /// Returns the base address of the global offset table. This needs to be consistent with the
    /// symbol `_GLOBAL_OFFSET_TABLE_`.
    pub(crate) fn got_base(&self) -> u64 {
        let got_layout = self
            .section_layouts
            .get(P::GOT_SECTION_ID.expect("platform has no GOT section"));
        got_layout.mem_offset
    }

    /// Returns whether we're going to output the .gnu.version section.
    pub(crate) fn gnu_version_enabled(&self) -> bool {
        P::GNU_VERSION_SECTION_ID.is_some_and(|section_id| {
            self.section_part_layouts
                .get(section_id.base_part_id::<P>())
                .file_size
                > 0
        })
    }
}

fn layout_section_from_part_layouts<'data, P: Platform>(
    part: &OutputRecordLayout,
    section_layout: &mut OutputRecordLayout,
    section_info: &output_section_id::SectionOutputInfo<'data, P>,
    is_first_part: bool,
) {
    if is_first_part {
        *section_layout = *part;
        section_layout.alignment = section_info.min_alignment;
        if part.mem_size > 0 {
            section_layout.alignment = section_layout.alignment.max(part.alignment);
        }
        return;
    }

    let file_offset = section_layout.file_offset.min(part.file_offset);
    let mem_offset = section_layout.mem_offset.min(part.mem_offset);
    let lma_offset = section_layout.lma_offset.min(part.lma_offset);

    let file_size = section_layout.file_end().max(part.file_end()) - file_offset;
    let mem_size = section_layout.mem_end().max(part.mem_end()) - mem_offset;

    let alignment = if part.mem_size > 0 {
        section_layout.alignment.max(part.alignment)
    } else {
        section_layout.alignment
    };

    *section_layout = OutputRecordLayout {
        file_size,
        mem_size,
        alignment,
        file_offset,
        mem_offset,
        lma_offset,
    };
}

/// Places a section and its parts at the supplied offset. The caller handles alignment padding.
pub(crate) fn assign_section_file_range<P: Platform>(
    section_id: OutputSectionId,
    section_layout: &mut OutputRecordLayout,
    part_layouts: &mut OutputSectionPartMap<OutputRecordLayout>,
    mut file_offset: usize,
) -> usize {
    let start = file_offset;
    for part_id in section_id.parts::<P>() {
        let part_layout = part_layouts.get_mut(part_id);
        part_layout.file_offset = file_offset;
        file_offset += part_layout.file_size;
    }

    section_layout.file_offset = start;
    section_layout.file_size = file_offset - start;
    file_offset
}

pub(crate) fn merge_secondary_parts<P: Platform>(
    output_sections: &OutputSections<P>,
    section_layouts: &OutputSectionMap<OutputRecordLayout>,
) -> OutputSectionMap<OutputRecordLayout> {
    verbose_timing_phase!("Merge secondary parts");

    let mut merged = section_layouts.clone();

    for (id, info) in output_sections.ids_with_info() {
        if let SectionKind::Secondary(primary_id) = info.kind {
            let secondary_layout = take(merged.get_mut(id));
            let primary = merged.get_mut(primary_id);
            let has_location_counters = info
                .location_info
                .as_ref()
                .is_some_and(|li| li.location_counters.0 < li.location_counters.1);
            if has_location_counters {
                let mem_end = secondary_layout.mem_offset + secondary_layout.mem_size;
                if mem_end > primary.mem_offset + primary.mem_size {
                    primary.mem_size = mem_end - primary.mem_offset;
                }
                let file_end = secondary_layout.file_offset + secondary_layout.file_size;
                if file_end > primary.file_offset + primary.file_size {
                    primary.file_size = file_end - primary.file_offset;
                }
                if secondary_layout.mem_size > 0 {
                    primary.alignment = primary.alignment.max(secondary_layout.alignment);
                }
            } else {
                primary.merge(&secondary_layout);
            }
        }
    }

    merged
}

fn compute_start_offsets_by_group<P: Platform>(
    group_states: &[GroupState<P>],
    mut mem_offsets: OutputSectionPartMap<u64>,
) -> Vec<OutputSectionPartMap<u64>> {
    verbose_timing_phase!("Compute per-group start offsets");

    group_states
        .iter()
        .map(|group| mem_offsets.merge_and_return_start_offsets(&group.common.mem_sizes))
        .collect_vec()
}

fn compute_symbols_and_layouts<'data, P: Platform>(
    group_states: Vec<GroupState<'data, P>>,
    starting_mem_offsets_by_group: Vec<OutputSectionPartMap<u64>>,
    per_group_res_writers: &mut [sharded_vec_writer::Shard<Option<Resolution<P>>>],
    resources: &FinaliseLayoutResources<'_, 'data, P>,
    partial_link_plan: Option<&PartialLinkPlan>,
) -> Result<Vec<GroupLayout<'data, P>>> {
    verbose_timing_phase!("Assign symbol addresses");

    group_states
        .into_par_iter()
        .zip(starting_mem_offsets_by_group)
        .zip(per_group_res_writers)
        .enumerate()
        .map(
            |(group_index, ((state, mut memory_offsets), symbols_out))| {
                verbose_timing_phase!("Assign addresses for group");

                let mut layout = if cfg!(debug_assertions) {
                    let offset_verifier = crate::verification::OffsetVerifier::new::<P>(
                        &memory_offsets,
                        &state.common.mem_sizes,
                    );

                    // Make sure that ignored offsets really aren't used by `finalise_layout` by
                    // setting them to an arbitrary value. If they are used,
                    // we'll quickly notice.
                    crate::verification::clear_ignored::<P>(&mut memory_offsets);

                    let layout =
                        state.finalise_layout(&mut memory_offsets, symbols_out, resources)?;

                    offset_verifier.verify(
                        &memory_offsets,
                        resources.output_sections,
                        resources.output_order,
                        &layout.files,
                    )?;
                    layout
                } else {
                    state.finalise_layout(&mut memory_offsets, symbols_out, resources)?
                };
                if let Some(plan) = partial_link_plan {
                    plan.groups[group_index]
                        .finalise(&mut layout, &resources.symbol_db.section_part_ids);
                }
                Ok(layout)
            },
        )
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SegmentFileLayout {
    /// Derive segment file bounds from member sections, including empty sections.
    FromSections,
    /// Start at the compaction cursor, including following padding but excluding empty sections.
    Compacted,
}

fn compute_segment_layout<'data, P: Platform>(
    section_layouts: &OutputSectionMap<OutputRecordLayout>,
    output_sections: &OutputSections<P>,
    output_order: &OutputOrder<'data>,
    program_segments: &ProgramSegments<P::ProgramSegmentDef>,
    header_info: &mut HeaderInfo,
    args: &P::Args,
    file_layout: SegmentFileLayout,
) -> Result<SegmentLayouts> {
    #[derive(Clone)]
    struct Record {
        segment_id: ProgramSegmentId,
        file_start: usize,
        file_end: usize,
        mem_start: u64,
        mem_end: u64,
        lma_start: u64,
        lma_end: u64,
        alignment: Alignment,
    }

    verbose_timing_phase!("Compute segment layouts");

    use output_section_id::OrderEvent;
    let mut complete = Vec::with_capacity(program_segments.len());
    let mut active_segments = vec![None; program_segments.len()];

    if args.should_output_partial_object() {
        return Ok(SegmentLayouts::default());
    }

    let mut file_offset = 0;
    for event in output_order {
        match event {
            OrderEvent::SegmentStart(segment_id) => {
                if program_segments.is_stack_segment(segment_id) {
                    // STACK segment is special as it does not contain any section.
                    active_segments[segment_id.as_usize()] = Some(Record {
                        segment_id,
                        file_start: 0,
                        file_end: 0,
                        mem_start: 0,
                        mem_end: args.stack_size_override().map_or(0, |size| size.get()),
                        lma_start: 0,
                        lma_end: args.stack_size_override().map_or(0, |size| size.get()),
                        alignment: alignment::MIN,
                    });
                } else {
                    active_segments[segment_id.as_usize()] = Some(Record {
                        segment_id,
                        file_start: usize::MAX,
                        file_end: 0,
                        mem_start: u64::MAX,
                        mem_end: 0,
                        lma_start: u64::MAX,
                        lma_end: 0,
                        alignment: alignment::MIN,
                    });
                }
                if file_layout == SegmentFileLayout::Compacted {
                    let record = active_segments[segment_id.as_usize()].as_mut().unwrap();
                    record.file_start = file_offset;
                    record.file_end = file_offset;
                }
            }
            OrderEvent::SegmentEnd(segment_id) => {
                let record = active_segments[segment_id.as_usize()]
                    .take()
                    .context("SegmentEnd without matching SegmentStart")?;

                complete.push(record);
            }
            OrderEvent::Section(section_id) => {
                let section_layout = section_layouts.get(section_id);
                let merge_target = output_sections.primary_output_section(section_id);

                // Skip all ignored sections that will not end up in the final file.
                if section_layout.file_size == 0
                    && section_layout.mem_size == 0
                    && output_sections.output_section_indexes[merge_target.as_usize()].is_none()
                {
                    continue;
                }

                if file_layout == SegmentFileLayout::Compacted
                    && !output_order.is_file_layout_deferred(section_id)
                {
                    file_offset = section_layout.file_end();
                }

                let section_flags = output_sections.section_flags(merge_target);
                let section_info = output_sections.output_info(section_id);

                if !header_info.should_load_headers && section_id.is_header::<P>() {
                    continue;
                }

                if active_segments.iter().all(|s| s.is_none()) {
                    if output_order.has_custom_phdrs() || section_id.is_header::<P>() {
                        continue;
                    }
                    ensure!(
                        section_layout.mem_offset == 0,
                        "Expected zero address for section {} not present in any program segment.",
                        output_sections.section_debug(section_id)
                    );
                    ensure!(
                        !section_flags.is_alloc(),
                        "Alloc section {} not present in any program segment.",
                        output_sections.section_debug(section_id)
                    );
                } else {
                    P::validate_section(
                        section_info,
                        section_flags,
                        section_layout,
                        merge_target,
                        output_sections,
                        section_id,
                        header_info.should_load_headers,
                    )?;

                    for opt_rec in &mut active_segments {
                        let Some(rec) = opt_rec.as_mut() else {
                            continue;
                        };

                        // Sections that occupy only TLS address space should not contribute to the
                        // extent of non-TLS LOAD or RELRO segments.
                        if section_info
                            .section_attributes
                            .occupies_only_tls_address_space()
                            && !program_segments.is_tls_segment(rec.segment_id)
                        {
                            continue;
                        }

                        if !section_flags.is_alloc()
                            && Some(section_id) != P::RISCV_ATTRIBUTES_SECTION_ID
                        {
                            continue;
                        }

                        if file_layout == SegmentFileLayout::FromSections {
                            rec.file_start = rec.file_start.min(section_layout.file_offset);
                        }
                        if file_layout == SegmentFileLayout::FromSections
                            || section_layout.file_size > 0
                        {
                            rec.file_end = rec.file_end.max(section_layout.file_end());
                        }
                        rec.mem_start = rec.mem_start.min(section_layout.mem_offset);
                        rec.lma_start = rec.lma_start.min(section_layout.lma_offset);

                        rec.mem_end = rec
                            .mem_end
                            .max(section_layout.mem_offset + section_layout.mem_size);
                        rec.lma_end = rec
                            .lma_end
                            .max(section_layout.lma_offset + section_layout.mem_size);
                        rec.alignment = rec.alignment.max(section_layout.alignment);
                    }
                }
            }
            OrderEvent::SetLocation(..)
            | OrderEvent::SetLocationRelative(..)
            | OrderEvent::SetSectionAddress(_) => {}
        }
    }

    complete.sort_by_key(|r| r.segment_id);

    assert_eq!(complete.len(), program_segments.len());
    if !header_info.should_load_headers {
        header_info.active_segment_ids.retain(|&id| {
            program_segments.is_stack_segment(id)
                || complete[id.as_usize()].mem_start <= complete[id.as_usize()].mem_end
        });
    }
    let mut tls_layout = None;

    let mut segments = header_info
        .active_segment_ids
        .iter()
        .map(|&id| {
            let r = &complete[id.as_usize()];

            let mut sizes = OutputRecordLayout {
                alignment: r.alignment,
                ..Default::default()
            };
            if r.file_start <= r.file_end {
                sizes.file_offset = r.file_start;
                sizes.file_size = r.file_end - r.file_start;
            }
            if r.mem_start <= r.mem_end {
                sizes.mem_offset = r.mem_start;
                sizes.mem_size = r.mem_end - r.mem_start;
                sizes.lma_offset = r.lma_start;
            }

            if program_segments.is_tls_segment(id) {
                tls_layout = Some(sizes);
            }

            SegmentLayout { id, sizes }
        })
        .collect_vec();

    if output_order.has_custom_phdrs() {
        segments.sort_by_key(|s| s.id);
    } else {
        segments.sort_by_key(|s| program_segments.order_key(s.id, s.sizes.mem_offset));
    }

    Ok(SegmentLayouts {
        segments,
        tls_layout,
    })
}

struct TotalSectionSizes<'data, P: Platform> {
    section_part_sizes: OutputSectionPartMap<u64>,
    gdb_index_data: Option<P::GdbIndexScanResult<'data>>,
    partial_link: PartialLinkSingletons,
    output_order: OutputOrder<'data>,
    program_segments: ProgramSegments<P::ProgramSegmentDef>,
}

fn compute_total_section_part_sizes<'data, P: Platform>(
    group_states: &mut [GroupState<'data, P>],
    output_sections: &mut OutputSections<'data, P>,
    linker_scripts: &[&SequencedLinkerScript<'data, P>],
    location_counters: &[crate::layout_rules::LocationCounter<'data>],
    per_symbol_flags: &mut PerSymbolFlags,
    must_keep_sections: OutputSectionMap<bool>,
    resources: &FinaliseSizesResources<'data, '_, P>,
    partial_link_plan: Option<&PartialLinkPlan>,
) -> Result<TotalSectionSizes<'data, P>> {
    verbose_timing_phase!("Compute total section sizes");

    let mut total_sizes: OutputSectionPartMap<u64> = output_sections.new_part_map();
    for group_state in group_states.iter() {
        // Each group's sizes fit in a `u64`, but their sum might not.
        for (part_id, &size) in group_state.common.mem_sizes.iter() {
            let total = total_sizes.get_mut(part_id);
            *total = total
                .checked_add(size)
                .context("The combined size of the output sections is too large")?;
        }
    }

    // Compute and allocate the .gdb_index section size if --gdb-index is enabled.
    let (gdb_index_size, gdb_index_data) = if resources.symbol_db.args.should_write_gdb_index() {
        P::compute_gdb_index_size(group_states)?
    } else {
        (0, None)
    };
    if gdb_index_size > 0 {
        let gdb_index = P::GDB_INDEX_SECTION_ID
            .expect("platform produced a GDB index without a GDB-index section");
        let first_group = group_states.first_mut().unwrap();
        first_group
            .common
            .mem_sizes
            .increment(gdb_index.base_part_id::<P>(), gdb_index_size);
        total_sizes.increment(gdb_index.base_part_id::<P>(), gdb_index_size);
    }

    // We need to apply late-stage adjustments for the epilogue before we do so for the prelude,
    // since the prelude needs to know if the .hash section will be written, which is decided by the
    // epilogue.
    let last_group = group_states.last_mut().unwrap();
    let Some(FileLayoutState::Epilogue(epilogue)) = last_group.files.last_mut() else {
        unreachable!();
    };

    epilogue.apply_late_size_adjustments(
        &mut last_group.common,
        &mut total_sizes,
        output_sections,
        resources,
    )?;

    let first_group = group_states.first_mut().unwrap();
    let Some(FileLayoutState::Prelude(prelude)) = first_group.files.first_mut() else {
        unreachable!();
    };

    let keep_sections = prelude.determine_kept_sections(
        &total_sizes,
        must_keep_sections,
        output_sections,
        resources,
        per_symbol_flags,
    );
    prelude.relocate_symbols_in_unkept_sections(&keep_sections, output_sections);

    let (output_order, program_segments) = output_sections.output_order(
        resources.symbol_db.output_kind,
        linker_scripts,
        location_counters,
        &keep_sections,
    )?;

    let partial_link = prelude.apply_late_size_adjustments(
        &mut first_group.common,
        &mut total_sizes,
        keep_sections,
        output_sections,
        &output_order,
        &program_segments,
        per_symbol_flags,
        resources,
        partial_link_plan,
    )?;

    let num_sections = prelude
        .header_info
        .as_ref()
        .expect("we should have computed header info by now")
        .num_output_sections_with_content;

    if P::requires_symtab_shndx(num_sections as usize) {
        for s in group_states.iter_mut() {
            P::compute_symtab_shndx_section_size(&mut s.common.mem_sizes, &mut total_sizes);
        }
    }

    Ok(TotalSectionSizes {
        section_part_sizes: total_sizes,
        gdb_index_data,
        partial_link,
        output_order,
        program_segments,
    })
}

/// Allocates space for thunk blocks in each object that owns one.
fn allocate_thunk_block_space<P: Platform>(
    group_states: &mut [GroupState<P>],
    thunk_blocks: &[crate::thunks::ThunkBlock],
    total_sizes: &mut OutputSectionPartMap<u64>,
    symbol_db: &SymbolDb<P>,
) {
    if thunk_blocks.is_empty() {
        return;
    }

    verbose_timing_phase!("Apply thunk block sizes");

    let emit_symbols = !symbol_db.args.should_strip_all();

    for group_state in group_states.iter_mut() {
        let mut extra_thunk_sizes: OutputSectionPartMap<u64> = total_sizes.new_empty_like();
        for file in &group_state.files {
            if let FileLayoutState::Object(obj) = file
                && let Some(config) = P::file_thunk_config(obj.object)
                && obj.owns_thunk_block
            {
                let block = thunk_blocks.get(obj.thunk_block_id.as_usize());
                let count = block.map_or(0, |b| b.symbols.len());
                let size = count as u64 * config.thunk_size;
                extra_thunk_sizes.increment(config.primary_function_part_id, size);
                if emit_symbols && let Some(block) = block {
                    P::allocate_thunk_symbol_sizes(
                        &mut extra_thunk_sizes,
                        &block.symbols,
                        symbol_db,
                    );
                }
            }
        }
        group_state.common.mem_sizes.merge(&extra_thunk_sizes);
        total_sizes.merge(&extra_thunk_sizes);
    }
}

fn clear_singleton_attributes<P: Platform>(output_sections: &mut OutputSections<P>) {
    let section_id = P::PARTIAL_SINGLETONS_ID.unwrap();
    output_sections
        .section_infos
        .get_mut(section_id)
        .section_attributes = Default::default();
}

/// Propagates attributes from input sections to the output sections into which they were placed.
fn propagate_section_attributes<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    output_sections: &mut OutputSections<P>,
) {
    verbose_timing_phase!("Propagate section attributes");

    for group_state in group_states {
        group_state
            .common
            .section_attributes
            .iter()
            .for_each(|(&section_id, attributes)| {
                attributes.apply(output_sections, section_id);
            });
    }
}

/// This is similar to computing start addresses, but is used for things that aren't addressable,
/// but which need to be unique. It's non parallel. It could potentially be run in parallel with
/// some of the stages that run after it, that don't need access to the file states.
fn apply_non_addressable_indexes<'data, P: Platform>(
    group_states: &mut [GroupState<'data, P>],
    symbol_db: &SymbolDb<'data, P>,
) -> Result<P::NonAddressableCounts> {
    verbose_timing_phase!("Apply non-addressable indexes");

    let mut indexes = P::NonAddressableIndexes::new(symbol_db);

    let mut counts = P::NonAddressableCounts::default();

    for g in group_states.iter_mut() {
        for s in &mut g.files {
            match s {
                FileLayoutState::Dynamic(s) => {
                    s.object.apply_non_addressable_indexes_dynamic(
                        &mut indexes,
                        &mut counts,
                        &mut s.format_specific,
                    )?;
                }
                FileLayoutState::Epilogue(s) => {
                    P::apply_non_addressable_indexes_epilogue(&mut counts, &mut s.format_specific);
                }
                _ => {}
            }
        }
    }

    P::apply_non_addressable_indexes(
        symbol_db,
        &counts,
        group_states.iter_mut().map(|g| &mut g.common.mem_sizes),
    );

    Ok(counts)
}

/// Returns the starting memory address for each alignment within each segment.
fn starting_memory_offsets(
    section_layouts: &OutputSectionPartMap<OutputRecordLayout>,
) -> OutputSectionPartMap<u64> {
    verbose_timing_phase!("Compute per-alignment offsets");

    section_layouts.map(|_, rec| rec.mem_offset)
}

#[derive(Default)]
struct WorkerSlot<'data, P: Platform> {
    work: Vec<WorkItem<P>>,
    worker: Option<GroupState<'data, P>>,
}

#[derive(Debug)]
struct GcOutputs<'data, P: Platform> {
    group_states: Vec<GroupState<'data, P>>,
    must_keep_sections: OutputSectionMap<bool>,
    has_static_tls: bool,
    has_textrel: bool,
    has_variant_pcs: bool,
    thunk_layout_builder: Option<ThunkLayoutBuilder>,
}

struct GroupActivationInputs<'data, P: Platform> {
    resolved: ResolvedGroup<'data, P>,
    num_symbols: usize,
    group_index: usize,
}

impl<'data, P: Platform> GroupActivationInputs<'data, P> {
    fn activate_group<'scope, A: Arch<Platform = P>>(
        self,
        resources: &'scope GraphResources<'data, '_, P>,
        scope: &Scope<'scope>,
    ) {
        let GroupActivationInputs {
            resolved,
            num_symbols,
            group_index,
        } = self;

        let files = resolved
            .files
            .into_iter()
            .map(|file| file.create_layout_state(resources.symbol_db.args))
            .collect();

        let mut group = GroupState {
            queue: LocalWorkQueue::new(group_index),
            num_symbols,
            files,
            common: CommonGroupState::new(resources.output_sections),
        };

        let mut all_activated = true;

        for file in &mut group.files {
            let r = activate::<A>(&mut group.common, file, &mut group.queue, resources, scope)
                .with_context(|| format!("Failed to activate {file}"));

            if let Err(error) = r {
                resources.report_error(error);
                all_activated = false;
            }
        }

        // An object that failed to activate might be only partially initialised, so it isn't safe
        // to process work for it. We skip all pending work for this group. The reported error stops
        // the link once the graph traversal finishes.
        if !all_activated {
            return;
        }

        group.do_pending_work::<A>(resources, scope);
    }
}

/// Traverse the graph of references. This is where we garbage-collect unused stuff if enabled. Even
/// when GC isn't enabled, we still run this, since we perform size calculations during this phase.
fn traverse_reference_graph<'data, A: Arch>(
    groups_in: Vec<resolution::ResolvedGroup<'data, A::Platform>>,
    symbol_db: &SymbolDb<'data, A::Platform>,
    per_symbol_flags: &AtomicPerSymbolFlags,
    output_sections: &OutputSections<'data, A::Platform>,
    layout_resources_ext: <A::Platform as Platform>::LayoutResourcesExt<'data>,
) -> Result<GcOutputs<'data, A::Platform>> {
    verbose_timing_phase!("Traverse reference graph");

    let num_groups = groups_in.len();

    let thunk_layout_builder = thunks::ThunkLayoutBuilder::new::<A>(&groups_in);

    let mut worker_slots = Vec::with_capacity(num_groups);
    worker_slots.resize_with(num_groups, || {
        Mutex::new(WorkerSlot {
            work: Default::default(),
            worker: None,
        })
    });

    let resources = GraphResources {
        symbol_db,
        output_sections,
        worker_slots,
        errors: Mutex::new(MultiErrorBuilder::new()),
        per_symbol_flags,
        must_keep_sections: output_sections.new_section_map(),
        has_static_tls: AtomicBool::new(false),
        has_textrel: AtomicBool::new(false),
        has_variant_pcs: AtomicBool::new(false),
        thunk_layout_builder,
        layout_resources_ext,
    };
    let resources_ref = &resources;

    rayon::in_place_scope(|scope| {
        queue_initial_group_processing::<A>(groups_in, symbol_db, resources_ref, scope);
    });

    let errors: MultiErrorBuilder = take(&mut resources.errors.lock().unwrap());
    errors.emit_errors_if_any()?;

    let mut group_states = unwrap_worker_states(&resources.worker_slots);

    <A::Platform as Platform>::post_gc(&mut group_states, symbol_db)?;

    // Give our prelude a chance to tie up a few last sizes while we still have access to
    // `resources`.
    let prelude_group = &mut group_states[0];
    let FileLayoutState::Prelude(prelude) = &mut prelude_group.files[0] else {
        unreachable!("Prelude must be first");
    };

    <A::Platform as Platform>::pre_finalise_sizes_prelude::<A>(
        prelude,
        &mut prelude_group.common,
        &resources,
    );

    let must_keep_sections = resources.must_keep_sections.into_map(|v| v.into_inner());

    Ok(GcOutputs {
        group_states,
        must_keep_sections,
        has_static_tls: resources.has_static_tls.load(atomic::Ordering::Relaxed),
        has_textrel: resources.has_textrel.load(atomic::Ordering::Relaxed),
        has_variant_pcs: resources.has_variant_pcs.load(atomic::Ordering::Relaxed),
        thunk_layout_builder: resources.thunk_layout_builder,
    })
}

fn queue_initial_group_processing<'data, 'scope, A: Arch>(
    groups_in: Vec<resolution::ResolvedGroup<'data, A::Platform>>,
    symbol_db: &'scope SymbolDb<'data, A::Platform>,
    resources: &'scope GraphResources<'data, '_, A::Platform>,
    scope: &Scope<'scope>,
) {
    verbose_timing_phase!("Create worker slots");

    assert_eq!(groups_in.len(), symbol_db.groups.len());

    groups_in
        .into_iter()
        .enumerate()
        .zip(&symbol_db.groups)
        .for_each(|((group_index, resolved), group)| {
            scope.spawn(move |scope| {
                verbose_timing_phase!("Activate group");
                let inputs = GroupActivationInputs {
                    resolved,
                    num_symbols: group.num_symbols(),
                    group_index,
                };
                inputs.activate_group::<A>(resources, scope);
            });
        });
}

fn unwrap_worker_states<'data, P: Platform>(
    worker_slots: &[Mutex<WorkerSlot<'data, P>>],
) -> Vec<GroupState<'data, P>> {
    worker_slots
        .iter()
        .filter_map(|w| w.lock().unwrap().worker.take())
        .collect()
}

impl<'data, P: Platform> GroupState<'data, P> {
    /// Does work until there's nothing left in the queue, then returns our worker to its slot and
    /// shuts down.
    fn do_pending_work<'scope, A: Arch<Platform = P>>(
        mut self,
        resources: &'scope GraphResources<'data, '_, P>,
        scope: &Scope<'scope>,
    ) {
        loop {
            while let Some(work_item) = self.queue.local_work.pop() {
                let file_id = work_item.file_id(resources.symbol_db);
                let file = &mut self.files[file_id.file()];
                if let Err(error) = file.do_work::<A>(
                    &mut self.common,
                    work_item,
                    resources,
                    &mut self.queue,
                    scope,
                ) {
                    resources.report_error(error);
                    return;
                }
            }
            {
                let mut slot = resources.worker_slots[self.queue.index].lock().unwrap();
                if slot.work.is_empty() {
                    slot.worker = Some(self);
                    return;
                }
                swap(&mut slot.work, &mut self.queue.local_work);
            };
        }
    }

    fn finalise_sizes<A: Arch<Platform = P>>(
        &mut self,
        per_symbol_flags: &AtomicPerSymbolFlags,
        resources: &FinaliseSizesResources<'data, '_, P>,
        output_sections: &OutputSections<P>,
    ) -> Result {
        for file_state in &mut self.files {
            file_state.finalise_sizes::<A>(
                &mut self.common,
                per_symbol_flags,
                resources,
                output_sections,
            )?;
        }

        self.common.validate_sizes()?;
        Ok(())
    }

    fn finalise_layout(
        self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut sharded_vec_writer::Shard<Option<Resolution<P>>>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result<GroupLayout<'data, P>> {
        let format_specific = P::finalise_group_layout(memory_offsets);
        let files = self
            .files
            .into_iter()
            .map(|file| file.finalise_layout(memory_offsets, resolutions_out, resources))
            .collect::<Result<Vec<_>>>()?;

        let entry_size = size_of::<P::SymtabEntry>() as u64;
        let symtab_local_start_index = P::SYMTAB_LOCAL_SECTION_ID
            .and_then(|section_id| {
                P::single_part_id(section_id).map(|part_id| (section_id, part_id))
            })
            .map_or(0, |(section_id, part_id)| {
                ((memory_offsets.get(part_id)
                    - resources.section_layouts.get(section_id).mem_offset)
                    / entry_size) as u32
            });
        let symtab_global_start_index = P::SYMTAB_GLOBAL_SECTION_ID
            .and_then(|section_id| {
                P::single_part_id(section_id).map(|part_id| (section_id, part_id))
            })
            .map_or(0, |(section_id, part_id)| {
                ((memory_offsets.get(part_id)
                    - resources.section_layouts.get(section_id).mem_offset)
                    / entry_size) as u32
            });

        let strtab_start_offset = self
            .common
            .finalise_layout(memory_offsets, resources.section_layouts);
        let dynstr_start_offset = P::DYNSTR_SECTION_ID
            .and_then(|section_id| {
                P::single_part_id(section_id).map(|part_id| (section_id, part_id))
            })
            .map_or(0, |(section_id, part_id)| {
                let start = (memory_offsets.get(part_id)
                    - resources.section_layouts.get(section_id).mem_offset)
                    as u32;
                memory_offsets.increment(part_id, self.common.mem_sizes.get(part_id));
                start
            });

        Ok(GroupLayout {
            files,
            strtab_start_offset,
            dynstr_start_offset,
            symtab_local_start_index,
            symtab_global_start_index,
            file_sizes: compute_file_sizes(&self.common.mem_sizes, resources.output_sections),
            mem_sizes: self.common.mem_sizes,
            format_specific,
        })
    }
}

fn activate<'data, 'scope, A: Arch>(
    common: &mut CommonGroupState<'data, A::Platform>,
    file: &mut FileLayoutState<'data, A::Platform>,
    queue: &mut LocalWorkQueue<A::Platform>,
    resources: &'scope GraphResources<'data, '_, A::Platform>,
    scope: &Scope<'scope>,
) -> Result {
    match file {
        FileLayoutState::Object(s) => s.activate::<A>(common, resources, queue, scope)?,
        FileLayoutState::Prelude(s) => s.activate::<A>(common, resources, queue, scope)?,
        FileLayoutState::Dynamic(s) => s.activate::<A>(common, resources, queue, scope)?,
        FileLayoutState::LinkerScript(s) => s.activate::<A>(common, resources, queue, scope)?,
        FileLayoutState::Epilogue(_) => {}
        FileLayoutState::StubLibrary(_) => {}
        FileLayoutState::NotLoaded(_) => {}
        FileLayoutState::SyntheticSymbols(_) => {}
    }
    Ok(())
}

impl<P: Platform> LocalWorkQueue<P> {
    #[inline(always)]
    fn send_work<'data, 'scope, A: Arch<Platform = P>>(
        &mut self,
        resources: &'scope GraphResources<'data, '_, A::Platform>,
        file_id: FileId,
        work: WorkItem<P>,
        scope: &Scope<'scope>,
    ) {
        if file_id.group() == self.index {
            self.local_work.push(work);
        } else {
            resources.send_work::<A>(file_id, work, resources, scope);
        }
    }

    fn new(index: usize) -> LocalWorkQueue<P> {
        Self {
            index,
            local_work: Default::default(),
        }
    }

    #[inline(always)]
    pub(crate) fn send_symbol_request<'data, 'scope, A: Arch<Platform = P>>(
        &mut self,
        symbol_id: SymbolId,
        resources: &'scope GraphResources<'data, '_, A::Platform>,
        scope: &Scope<'scope>,
    ) {
        debug_assert!(resources.symbol_db.is_canonical(symbol_id));
        let symbol_file_id = resources.symbol_db.file_id_for_symbol(symbol_id);
        self.send_work::<A>(
            resources,
            symbol_file_id,
            WorkItem::LoadGlobalSymbol(symbol_id),
            scope,
        );
    }

    pub(crate) fn send_gc_unit_request<'data, 'scope, A: Arch<Platform = P>>(
        &mut self,
        file_id: FileId,
        gc_unit: P::GcUnit,
        resources: &'scope GraphResources<'data, '_, A::Platform>,
        scope: &Scope<'scope>,
    ) {
        self.send_work::<A>(
            resources,
            file_id,
            WorkItem::LoadGcUnit(GcLoadRequest::new(file_id, gc_unit)),
            scope,
        );
    }

    pub(crate) fn send_copy_relocation_request<'data, 'scope, A: Arch<Platform = P>>(
        &mut self,
        symbol_id: SymbolId,
        resources: &'scope GraphResources<'data, '_, A::Platform>,
        scope: &Scope<'scope>,
    ) {
        debug_assert!(resources.symbol_db.is_canonical(symbol_id));
        let symbol_file_id = resources.symbol_db.file_id_for_symbol(symbol_id);
        self.send_work::<A>(
            resources,
            symbol_file_id,
            WorkItem::CopyRelocateSymbol(symbol_id),
            scope,
        );
    }
}

impl<'data, P: Platform> GraphResources<'data, '_, P> {
    pub(crate) fn report_error(&self, error: Error) {
        self.errors.lock().unwrap().add_error(error);
    }

    /// Sends all work in `work` to the worker for `file_id`. Leaves `work` empty so that it can be
    /// reused.
    #[inline(always)]
    fn send_work<'scope, A: Arch<Platform = P>>(
        &self,
        file_id: FileId,
        work: WorkItem<P>,
        resources: &'scope GraphResources<'data, '_, P>,
        scope: &Scope<'scope>,
    ) {
        let worker;
        {
            let mut slot = self.worker_slots[file_id.group()].lock().unwrap();
            worker = slot.worker.take();
            slot.work.push(work);
        };
        if let Some(worker) = worker {
            scope.spawn(|scope| {
                verbose_timing_phase!("Work with object");
                worker.do_pending_work::<A>(resources, scope);
            });
        }
    }

    pub(crate) fn local_flags_for_symbol(&self, symbol_id: SymbolId) -> ValueFlags {
        self.per_symbol_flags.flags_for_symbol(symbol_id)
    }

    pub(crate) fn symbol_debug<'a>(&'a self, symbol_id: SymbolId) -> SymbolDebug<'a, 'data, P> {
        self.symbol_db
            .symbol_debug(self.per_symbol_flags, symbol_id)
    }

    fn keep_section(&self, section_id: OutputSectionId) {
        let keep = self.must_keep_sections.get(section_id);

        // We only write after reading and determining that we need to write. This likely makes the
        // case where we do write slower, but the case where we don't write faster and also avoids
        // gaining exclusive access to the cache line unless necessary. This has a small but
        // measurable performance effect.
        if !keep.load(atomic::Ordering::Relaxed) {
            keep.store(true, atomic::Ordering::Relaxed);
        }
    }
}

impl<'data, P: Platform> FileLayoutState<'data, P> {
    fn finalise_sizes<A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        per_symbol_flags: &AtomicPerSymbolFlags,
        resources: &FinaliseSizesResources<'data, '_, P>,
        output_sections: &OutputSections<P>,
    ) -> Result {
        match self {
            FileLayoutState::Object(s) => {
                s.finalise_sizes::<A>(common, per_symbol_flags, resources, output_sections)?;
                s.finalise_symbol_sizes::<A>(common, per_symbol_flags, resources)?;
            }
            FileLayoutState::Dynamic(s) => {
                s.finalise_sizes::<A>(common)?;
                s.finalise_symbol_sizes::<A>(common, per_symbol_flags, resources)?;
            }
            FileLayoutState::Prelude(s) => {
                PreludeLayoutState::finalise_sizes(common, resources.merged_strings);
                s.finalise_symbol_sizes::<A>(common, per_symbol_flags, resources)?;
            }
            FileLayoutState::SyntheticSymbols(s) => {
                s.finalise_sizes(common, per_symbol_flags, resources)?;
                s.finalise_symbol_sizes::<A>(common, per_symbol_flags, resources)?;
            }
            FileLayoutState::Epilogue(s) => {
                s.finalise_sizes(common, resources)?;
            }
            FileLayoutState::LinkerScript(s) => {
                s.finalise_sizes(common, per_symbol_flags, resources)?;
                s.finalise_symbol_sizes::<A>(common, per_symbol_flags, resources)?;
            }
            FileLayoutState::StubLibrary(s) => {
                s.finalise_symbol_sizes::<A>(common, per_symbol_flags, resources)?;
            }
            FileLayoutState::NotLoaded(_) => {}
        }

        P::finalise_sizes_all(&mut common.mem_sizes, resources.symbol_db);

        Ok(())
    }

    fn do_work<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        work_item: WorkItem<P>,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        match work_item {
            WorkItem::LoadGlobalSymbol(symbol_id) => self
                .handle_symbol_request::<A>(common, symbol_id, resources, queue, scope)
                .with_context(|| {
                    format!(
                        "Failed to load {} from {self}",
                        resources.symbol_debug(symbol_id),
                    )
                }),
            WorkItem::CopyRelocateSymbol(symbol_id) => match self {
                FileLayoutState::Dynamic(state) => {
                    P::copy_relocate_symbol(state, symbol_id, resources)
                }

                _ => {
                    bail!(
                        "Internal error: ExportCopyRelocation sent to non-dynamic object for: {}",
                        resources.symbol_debug(symbol_id)
                    )
                }
            },
            WorkItem::LoadGcUnit(request) => match self {
                FileLayoutState::Object(object_layout_state) => P::load_gc_unit::<A>(
                    object_layout_state,
                    common,
                    resources,
                    queue,
                    request.gc_unit,
                    scope,
                ),
                _ => bail!("Request to load GC unit from non-object: {self}"),
            },
            WorkItem::ExportDynamic(symbol_id) => match self {
                FileLayoutState::Object(object) => {
                    object.export_dynamic::<A>(common, symbol_id, resources, queue, scope)
                }
                FileLayoutState::LinkerScript(state) => SymbolRequestHandler::load_symbol::<A>(
                    state, common, symbol_id, resources, queue, scope,
                ),
                FileLayoutState::Prelude(state) => {
                    state.export_dynamic(common, symbol_id, resources)
                }
                _ => {
                    // Non-loaded and dynamic objects don't do anything in response to a request to
                    // export a dynamic symbol.
                    Ok(())
                }
            },
        }
    }

    fn handle_symbol_request<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        match self {
            FileLayoutState::Object(state) => {
                SymbolRequestHandler::load_symbol::<A>(
                    state, common, symbol_id, resources, queue, scope,
                )?;
            }
            FileLayoutState::Prelude(state) => {
                SymbolRequestHandler::load_symbol::<A>(
                    state, common, symbol_id, resources, queue, scope,
                )?;
            }
            FileLayoutState::Dynamic(state) => {
                SymbolRequestHandler::load_symbol::<A>(
                    state, common, symbol_id, resources, queue, scope,
                )?;
            }
            FileLayoutState::LinkerScript(state) => {
                SymbolRequestHandler::load_symbol::<A>(
                    state, common, symbol_id, resources, queue, scope,
                )?;
            }
            FileLayoutState::StubLibrary(state) => {
                P::load_stub_library_symbol(state, symbol_id)?;
            }
            FileLayoutState::NotLoaded(_) => {}
            FileLayoutState::SyntheticSymbols(state) => {
                SymbolRequestHandler::load_symbol::<A>(
                    state, common, symbol_id, resources, queue, scope,
                )?;
            }
            FileLayoutState::Epilogue(_) => {
                // The epilogue doesn't define symbols. In fact, it isn't even created until after
                // the GC phase graph traversal.
                unreachable!();
            }
        }
        Ok(())
    }

    fn finalise_layout(
        self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut sharded_vec_writer::Shard<Option<Resolution<P>>>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result<FileLayout<'data, P>> {
        let resolutions_out = &mut ResolutionWriter { resolutions_out };

        let file_layout = match self {
            Self::Object(s) => {
                let _span = tracing::debug_span!(
                    "finalise_layout",
                    file = %s.input
                )
                .entered();
                FileLayout::Object(s.finalise_layout(memory_offsets, resolutions_out, resources)?)
            }
            Self::Prelude(s) => FileLayout::Prelude(s.finalise_layout(
                memory_offsets,
                resolutions_out,
                resources,
            )?),
            Self::Epilogue(s) => {
                FileLayout::Epilogue(s.finalise_layout(memory_offsets, resources)?)
            }
            Self::SyntheticSymbols(s) => FileLayout::SyntheticSymbols(s.finalise_layout(
                memory_offsets,
                resolutions_out,
                resources,
            )?),
            Self::Dynamic(s) => s.finalise_layout(memory_offsets, resolutions_out, resources)?,
            Self::StubLibrary(s) => {
                s.finalise_layout(memory_offsets, resolutions_out, resources)?
            }
            Self::LinkerScript(s) => {
                s.finalise_layout(memory_offsets, resolutions_out, resources)?;
                FileLayout::LinkerScript(s)
            }
            Self::NotLoaded(s) => {
                for _ in 0..s.symbol_id_range.len() {
                    resolutions_out.write(None)?;
                }
                FileLayout::NotLoaded
            }
        };

        Ok(file_layout)
    }
}

fn compute_file_sizes<P: Platform>(
    mem_sizes: &OutputSectionPartMap<u64>,
    output_sections: &OutputSections<'_, P>,
) -> OutputSectionPartMap<usize> {
    mem_sizes.map(|part_id, size| {
        if output_sections.has_data_in_file(part_id.output_section_id::<P>()) {
            *size as usize
        } else {
            0
        }
    })
}

impl<P: Platform> std::fmt::Display for PreludeLayoutState<'_, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt("<prelude>", f)
    }
}

impl<P: Platform> std::fmt::Display for EpilogueLayoutState<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt("<epilogue>", f)
    }
}

impl<P: Platform> std::fmt::Display for SyntheticSymbolsLayoutState<'_, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt("<synthetic>", f)
    }
}

impl<P: Platform> std::fmt::Display for LinkerScriptLayoutState<'_, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.input, f)
    }
}

impl<P: Platform> std::fmt::Display for StubLibraryLayoutState<'_, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.input, f)
    }
}

impl<'data, P: Platform> std::fmt::Display for FileLayoutState<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileLayoutState::Object(s) => std::fmt::Display::fmt(s, f),
            FileLayoutState::Dynamic(s) => std::fmt::Display::fmt(s, f),
            FileLayoutState::StubLibrary(s) => std::fmt::Display::fmt(s, f),
            FileLayoutState::LinkerScript(s) => std::fmt::Display::fmt(s, f),
            FileLayoutState::Prelude(_) => std::fmt::Display::fmt("<prelude>", f),
            FileLayoutState::SyntheticSymbols(_) => std::fmt::Display::fmt("<synthetic>", f),
            FileLayoutState::NotLoaded(_) => std::fmt::Display::fmt("<not-loaded>", f),
            FileLayoutState::Epilogue(_) => std::fmt::Display::fmt("<epilogue>", f),
        }
    }
}

impl<'data, P: Platform> std::fmt::Display for FileLayout<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Object(s) => std::fmt::Display::fmt(s, f),
            Self::Dynamic(s) => std::fmt::Display::fmt(s, f),
            Self::LinkerScript(s) => std::fmt::Display::fmt(s, f),
            Self::Prelude(_) => std::fmt::Display::fmt("<prelude>", f),
            Self::Epilogue(_) => std::fmt::Display::fmt("<epilogue>", f),
            Self::SyntheticSymbols(_) => std::fmt::Display::fmt("<synthetic>", f),
            Self::StubLibrary(_) => std::fmt::Display::fmt("<stub-library>", f),
            Self::NotLoaded => std::fmt::Display::fmt("<not loaded>", f),
        }
    }
}

impl<'data, P: Platform> std::fmt::Display for GroupLayout<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.files.len() == 1 {
            self.files[0].fmt(f)
        } else {
            write!(
                f,
                "Group with {} files. Rerun with {}=1",
                self.files.len(),
                crate::args::FILES_PER_GROUP_ENV
            )
        }
    }
}

impl<'data, P: Platform> std::fmt::Display for GroupState<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.files.len() == 1 {
            self.files[0].fmt(f)
        } else {
            write!(
                f,
                "Group with {} files. Rerun with {}=1",
                self.files.len(),
                crate::args::FILES_PER_GROUP_ENV
            )
        }
    }
}

impl<'data, P: Platform> std::fmt::Debug for FileLayout<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self, f)
    }
}

impl<'data, P: Platform> std::fmt::Display for ObjectLayoutState<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.input, f)?;
        // TODO: This is mostly for debugging use. Consider only showing this if some environment
        // variable is set, or only in debug builds.
        write!(f, " ({})", self.file_id())
    }
}

impl<'data, P: Platform> std::fmt::Display for DynamicLayoutState<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.input, f)?;
        write!(f, " ({})", self.file_id())
    }
}

impl<'data, P: Platform> std::fmt::Display for DynamicLayout<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.input, f)?;
        write!(f, " ({})", self.file_id)
    }
}

impl<'data, P: Platform> std::fmt::Display for ObjectLayout<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.input, f)?;
        // TODO: This is mostly for debugging use. Consider only showing this if some environment
        // variable is set, or only in debug builds.
        write!(f, " ({})", self.file_id)
    }
}

impl Section {
    pub(crate) fn content_size(self, erratum: Option<&ErratumSectionInfo>) -> u64 {
        self.size - erratum.map_or(0, |info| info.maximal_padding as u64)
    }

    fn create<'data, P: Platform>(
        header: &P::SectionHeader,
        object_state: &ObjectLayoutState<'data, P>,
        part_id: PartId,
    ) -> Result<Section> {
        // Relocatable NOBITS singletons need a section header, but no space in the file.
        let size = if header.is_no_bits()
            && Some(part_id.output_section_id::<P>()) == P::PARTIAL_SINGLETONS_ID
        {
            0
        } else {
            object_state.object.section_size(header)?
        };
        let section = Section { size };
        Ok(section)
    }

    // How much space we take up. This is our size rounded up to the next multiple of our
    // alignment, unless we're in a packed section, in which case it's just our size.
    pub(crate) fn capacity<P: Platform>(
        self,
        part_id: PartId,
        output_sections: &OutputSections<P>,
    ) -> u64 {
        if part_id.should_pack::<P>() {
            self.size
        } else {
            part_id.alignment(output_sections).align_up(self.size)
        }
    }
}

pub(crate) fn resolution_flags(rel_kind: RelocationKind) -> ValueFlags {
    match rel_kind {
        RelocationKind::PltRelative | RelocationKind::PltRelGotBase => {
            ValueFlags::PLT | ValueFlags::GOT
        }
        RelocationKind::Got
        | RelocationKind::GotRelGotBase
        | RelocationKind::GotRelative
        | RelocationKind::GotRelativeLoongArch64 => ValueFlags::GOT,
        RelocationKind::GotTpOff
        | RelocationKind::GotTpOffLoongArch64
        | RelocationKind::GotTpOffGot
        | RelocationKind::GotTpOffGotBase => ValueFlags::GOT_TLS_OFFSET,
        RelocationKind::TlsGd | RelocationKind::TlsGdGot | RelocationKind::TlsGdGotBase => {
            ValueFlags::GOT_TLS_MODULE
        }
        RelocationKind::TlsDesc
        | RelocationKind::TlsDescLoongArch64
        | RelocationKind::TlsDescGot
        | RelocationKind::TlsDescGotBase
        | RelocationKind::TlsDescCall => ValueFlags::GOT_TLS_DESCRIPTOR,
        RelocationKind::TlsLd | RelocationKind::TlsLdGot | RelocationKind::TlsLdGotBase => {
            ValueFlags::empty()
        }
        RelocationKind::Absolute
        | RelocationKind::AbsoluteSet
        | RelocationKind::AbsoluteSetWord6
        | RelocationKind::AbsoluteAddition
        | RelocationKind::AbsoluteAdditionWord6
        | RelocationKind::AbsoluteSubtraction
        | RelocationKind::AbsoluteSubtractionWord6
        | RelocationKind::AbsoluteLowPart
        | RelocationKind::Relative
        | RelocationKind::GotBaseRelative
        | RelocationKind::RelativeRiscVLow12
        | RelocationKind::RelativeLoongArchHigh
        | RelocationKind::DtpOff
        | RelocationKind::TpOff
        | RelocationKind::TpOffNeg
        | RelocationKind::SymRelGotBase
        | RelocationKind::PairSubtractionULEB128RiscV
        | RelocationKind::PairSubtractionULEB128LoongArch
        | RelocationKind::MachoSubtraction => ValueFlags::DIRECT,
        RelocationKind::SymbolSize => ValueFlags::SYMBOL_SIZE,
        RelocationKind::None
        | RelocationKind::TlsMarker
        | RelocationKind::Alignment
        | RelocationKind::MachoAddition => ValueFlags::empty(),
    }
}

impl<'data, P: Platform> PreludeLayoutState<'data, P> {
    fn new(input_state: resolution::ResolvedPrelude<'data, P>, args: &P::Args) -> Self {
        Self {
            file_id: PRELUDE_FILE_ID,
            symbol_id_range: SymbolIdRange::prelude(input_state.symbol_definitions.len()),
            internal_symbols: InternalSymbols {
                symbol_definitions: input_state.symbol_definitions,
                start_symbol_id: SymbolId::zero(),
            },
            entry_symbol_id: None,
            identity: format!("Linker: {}\0", args.common().linker_identity()),
            header_info: None,
            dynamic_linker: None,
            format_specific: Default::default(),
        }
    }

    fn activate<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        resources: &'scope GraphResources<'data, '_, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        if resources.symbol_db.args.should_write_linker_identity()
            && let Some(comment_section_id) = P::COMMENT_SECTION_ID
        {
            // Allocate space to store the identity of the linker in the .comment section.
            common.allocate(
                comment_section_id.regular_part_id::<P>(alignment::MIN),
                self.identity.len() as u64,
            );
        }

        self.load_entry_point::<A>(resources, queue, scope);
        P::load_extra_gc_roots::<A>(resources, queue, scope);

        P::allocate_prelude(common, resources.symbol_db);

        if resources.symbol_db.output_kind.is_dynamic_executable() {
            self.dynamic_linker = resources
                .symbol_db
                .args
                .dynamic_linker()
                .map(|p| CString::new(p.as_os_str().as_encoded_bytes()))
                .transpose()?;
        }
        if let Some(dynamic_linker) = self.dynamic_linker.as_ref() {
            let interp_section_id = P::INTERP_SECTION_ID
                .expect("platform specified a dynamic linker without an interpreter section");
            common.allocate(
                interp_section_id.base_part_id::<P>(),
                dynamic_linker.as_bytes_with_nul().len() as u64,
            );
        }

        self.mark_defsyms_as_used::<A>(resources, queue, scope);

        Ok(())
    }

    /// Mark defsyms from the command-line as being directly referenced so that we emit the symbols
    /// even if nothing in the code references them.
    fn mark_defsyms_as_used<'scope, A: Arch<Platform = P>>(
        &self,
        resources: &'scope GraphResources<'data, '_, A::Platform>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) {
        for (index, def_info) in self.internal_symbols.symbol_definitions.iter().enumerate() {
            let symbol_id = self.symbol_id_range.offset_to_id(index);

            match &def_info.placement {
                SymbolPlacement::Redirect(redirect) => {
                    if !resources.symbol_db.is_canonical(symbol_id) {
                        continue;
                    }
                    load_redirect_referenced_symbol::<A>(resources, queue, scope, symbol_id);
                    load_expression_referenced_symbols::<A>(
                        resources,
                        queue,
                        scope,
                        &redirect.expression,
                    );
                }
                SymbolPlacement::ForceUndefined => {
                    let target_id = resources.symbol_db.definition(symbol_id);
                    if !target_id.is_undefined() {
                        load_redirect_referenced_symbol::<A>(resources, queue, scope, target_id);
                    }
                }
                _ => {}
            }
        }
    }

    fn load_entry_point<'scope, A: Arch<Platform = P>>(
        &mut self,
        resources: &'scope GraphResources<'data, '_, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) {
        let Some(entry_name) = resources.symbol_db.entry_symbol_name() else {
            return;
        };
        let Some(symbol_id) = resources
            .symbol_db
            .get_unversioned(&UnversionedSymbolName::prehashed(entry_name))
        else {
            // We'll emit a warning when writing the file if it's an executable.
            return;
        };

        let symbol_id = resources.symbol_db.definition(symbol_id);

        self.entry_symbol_id = Some(symbol_id);
        load_redirect_referenced_symbol::<A>(resources, queue, scope, symbol_id);
    }

    fn finalise_sizes(
        common: &mut CommonGroupState<'data, P>,
        merged_strings: &OutputSectionMap<MergedStringsSection<'data>>,
    ) {
        merged_strings.for_each(|section_id, merged| {
            if merged.len() > 0 {
                common.allocate(
                    section_id.regular_part_id::<P>(alignment::MIN),
                    merged.len(),
                );
            }
        });
    }

    /// This function is where we determine sizes that depend on other sizes. For example, the size
    /// of the section headers table, which depends on which sections we're writing, which depends
    /// on which sections are non-empty. We also decide which internal symtab entries we'll write
    /// here, since that also depends on which sections we're writing.
    fn apply_late_size_adjustments(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        total_sizes: &mut OutputSectionPartMap<u64>,
        keep_sections: OutputSectionMap<bool>,
        output_sections: &mut OutputSections<P>,
        output_order: &OutputOrder<'data>,
        program_segments: &ProgramSegments<P::ProgramSegmentDef>,
        per_symbol_flags: &mut PerSymbolFlags,
        resources: &FinaliseSizesResources<'data, '_, P>,
        partial_link_plan: Option<&PartialLinkPlan>,
    ) -> Result<PartialLinkSingletons> {
        // Total section  sizes have already been computed. So any allocations we do need to update
        // both `total_sizes` and the size records in `common`. We track the extra sizes in
        // `extra_sizes` which we can then later add to both.
        let mut extra_sizes = common.mem_sizes.new_empty_like();

        let partial_link = self.determine_header_sizes(
            &mut extra_sizes,
            keep_sections,
            output_sections,
            program_segments,
            output_order,
            resources,
            partial_link_plan,
        );

        P::apply_late_size_adjustments_prelude(
            total_sizes,
            &mut extra_sizes,
            resources.format_specific,
            resources.symbol_db.args,
            resources.symbol_db.output_kind,
        )?;

        self.allocate_symbol_table_sizes(
            output_sections,
            per_symbol_flags,
            resources.symbol_db,
            &mut extra_sizes,
        )?;

        let entry_size = size_of::<P::SymtabEntry>() as u64;

        if resources.symbol_db.args.should_output_partial_object()
            || resources.symbol_db.args.emit_relocs()
        {
            let mut num_section_syms =
                partial_link_plan.map_or(0, |plan| u64::from(plan.singleton_count));

            for (id, _) in output_sections.ids_with_info() {
                if output_sections.will_emit_section_symbol_for_partial_objects(id) {
                    num_section_syms += 1;
                }
            }

            extra_sizes.increment(
                P::SYMTAB_LOCAL_SECTION_ID
                    .expect("partial objects require a local symbol table")
                    .base_part_id::<P>(),
                num_section_syms * entry_size,
            );
        }

        // We need to allocate both our own size record and the group totals, since they've already
        // been computed.
        common.mem_sizes.merge(&extra_sizes);
        total_sizes.merge(&extra_sizes);

        Ok(partial_link)
    }

    /// Allocates space for our internal symbols. For unreferenced symbols, we also update the
    /// symbol so that it is treated as referenced, but only for symbols in sections that we're
    /// going to emit.
    fn allocate_symbol_table_sizes(
        &self,
        output_sections: &OutputSections<P>,
        per_symbol_flags: &mut PerSymbolFlags,
        symbol_db: &SymbolDb<'data, P>,
        extra_sizes: &mut OutputSectionPartMap<u64>,
    ) -> Result<(), Error> {
        if symbol_db.args.should_strip_all() {
            return Ok(());
        }

        self.internal_symbols.allocate_symbol_table_sizes(
            extra_sizes,
            symbol_db,
            |symbol_id, def_info| {
                if def_info.name.is_empty() {
                    return None;
                }

                let flags = per_symbol_flags.flags_for_symbol(symbol_id);

                // If the symbol is referenced, then we keep it.
                if flags.has_resolution() {
                    return Some(flags);
                }

                // We don't emit unreferenced symbols that are outside their own section.
                if matches!(
                    def_info.placement,
                    SymbolPlacement::LoadBaseAddress
                        | SymbolPlacement::SectionStart(output_section_id::FILE_HEADER)
                ) {
                    return None;
                }

                // We always emit symbols that the user requested be undefined.
                let mut should_emit = matches!(def_info.placement, SymbolPlacement::ForceUndefined);

                // Keep the symbol if we're going to write the section, even though the symbol isn't
                // referenced. It can be useful to have symbols like _GLOBAL_OFFSET_TABLE_ when
                // using a debugger. In partial-link mode, skip symbols that point to internal
                // metadata sections (file header, program headers, section headers, symtab, strtab)
                // since those are not meaningful in a relocatable object.
                should_emit |= def_info.section_id().is_some_and(|sec_id| {
                    if symbol_db.args.should_output_partial_object() {
                        output_sections.will_emit_section_symbol_for_partial_objects(sec_id)
                    } else {
                        output_sections.will_emit_section(sec_id)
                    }
                });

                if should_emit {
                    // Mark the symbol as referenced so that we later generate a resolution for
                    // it and subsequently write it to the symbol table.
                    per_symbol_flags.set_flag(symbol_id, ValueFlags::DIRECT);
                    Some(per_symbol_flags.flags_for_symbol(symbol_id))
                } else {
                    None
                }
            },
        )
    }

    fn determine_kept_sections(
        &self,
        total_sizes: &OutputSectionPartMap<u64>,
        must_keep_sections: OutputSectionMap<bool>,
        output_sections: &OutputSections<P>,
        resources: &FinaliseSizesResources<'data, '_, P>,
        symbol_flags: &PerSymbolFlags,
    ) -> OutputSectionMap<bool> {
        // Determine which sections to keep. To start with, we keep all sections that we've
        // previously marked as needing to be kept. These may include sections that are empty, but
        // into which we've loaded an empty input section.
        let mut keep_sections = must_keep_sections;

        // Next, keep any sections for which we've recorded a non-zero size.
        total_sizes.map(|part_id, size| {
            if *size > 0 {
                *keep_sections.get_mut(part_id.output_section_id::<P>()) = true;
            }
        });

        // Keep any sections that we've said we want to keep regardless.
        P::apply_force_keep_sections(&mut keep_sections, resources.symbol_db.args);

        // Keep any sections that have a start/stop symbol which is referenced.
        symbol_flags
            .raw_range(self.symbol_id_range())
            .iter()
            .zip(self.internal_symbols.symbol_definitions.iter())
            .for_each(|(raw_flags, definition)| {
                if raw_flags.get().has_resolution()
                    && !matches!(
                        definition.placement,
                        SymbolPlacement::SectionStartOffset(..)
                    )
                    && let Some(section_id) = definition.section_id()
                {
                    *keep_sections.get_mut(section_id) = true;
                }
            });

        for i in 0..output_sections.num_sections() {
            let section_id = OutputSectionId::from_usize(i);

            // If any secondary sections were marked to be kept, then unmark them and mark the
            // primary instead.
            if let Some(primary_id) = output_sections.merge_target(section_id) {
                let keep_secondary = replace(keep_sections.get_mut(section_id), false);
                *keep_sections.get_mut(primary_id) |= keep_secondary;
            }
        }

        keep_sections
    }

    fn relocate_symbols_in_unkept_sections(
        &mut self,
        keep_sections: &OutputSectionMap<bool>,
        output_sections: &OutputSections<P>,
    ) {
        // Like LLD, a section-offset symbol (e.g. RISC-V's __global_pointer$) whose section isn't
        // kept is placed relative to the file header instead, so that it doesn't force an empty
        // section to be emitted.
        for definition in &mut self.internal_symbols.symbol_definitions {
            if let SymbolPlacement::SectionStartOffset(section_id, _) = &mut definition.placement {
                let kept = match output_sections.merge_target(*section_id) {
                    Some(primary_id) => *keep_sections.get(primary_id),
                    None => *keep_sections.get(*section_id),
                };
                if !kept {
                    *section_id = crate::output_section_id::FILE_HEADER;
                }
            }
        }
    }

    fn determine_header_sizes(
        &mut self,
        extra_sizes: &mut OutputSectionPartMap<u64>,
        mut keep_sections: OutputSectionMap<bool>,
        output_sections: &mut OutputSections<P>,
        program_segments: &ProgramSegments<P::ProgramSegmentDef>,
        output_order: &OutputOrder<'data>,
        resources: &FinaliseSizesResources<'data, '_, P>,
        partial_link_plan: Option<&PartialLinkPlan>,
    ) -> PartialLinkSingletons {
        use output_section_id::OrderEvent;

        if output_order.has_custom_layout()
            && let Some(relro_padding_id) = P::RELRO_PADDING_SECTION_ID
        {
            *keep_sections.get_mut(relro_padding_id) = false;
        }

        for i in 0..output_sections.num_sections() {
            let section_id = OutputSectionId::from_usize(i);

            // Remove any built-in sections without a type except for section 0 (the file header).
            // This should just be the .phdr and .shdr sections which contain the program headers
            // and section headers. We need these sections in order to allocate space for those
            // structures, but other linkers don't emit section headers for them, so neither should
            // we. Custom sections (e.g. from linker scripts) that still have NULL type get the
            // default section type assigned instead, since an empty but explicitly defined section
            // should still be emitted if something references it.
            let section_info = output_sections.section_infos.get(section_id);
            if section_info.section_attributes.is_null()
                && section_id != crate::output_section_id::FILE_HEADER
            {
                if section_id.is_custom::<P>() {
                    output_sections
                        .section_infos
                        .get_mut(section_id)
                        .section_attributes
                        .set_to_default_type();
                } else {
                    *keep_sections.get_mut(section_id) = false;
                }
            }
        }

        let singleton_count = partial_link_plan.map_or(0, |plan| plan.singleton_count as usize);
        let mut num_sections =
            keep_sections.values_iter().filter(|p| **p).count() + singleton_count;
        if P::requires_symtab_shndx(num_sections) {
            *keep_sections.get_mut(
                P::SYMTAB_SHNDX_LOCAL_SECTION_ID
                    .expect("platform requires a symbol-table section-index table"),
            ) = true;
            num_sections += 1;
        }

        // Compute output indexes of each section.
        let mut next_output_index = 0;
        let mut output_section_indexes = vec![None; output_sections.num_sections()];
        for event in output_order {
            if let OrderEvent::Section(id) = event
                && *keep_sections.get(id)
            {
                debug_assert!(
                    output_sections.merge_target(id).is_none(),
                    "Tried to allocate section header for secondary section {}",
                    output_sections.section_debug(id)
                );
                output_section_indexes[id.as_usize()] = Some(next_output_index);
                next_output_index += 1;
            }
        }

        output_sections.output_section_indexes = output_section_indexes;

        let partial_link = partial_link_plan.map_or_else(PartialLinkSingletons::default, |plan| {
            PartialLinkSingletons {
                output_indexes: next_output_index..next_output_index + plan.singleton_count,
                groups: plan.groups.clone(),
            }
        });

        // Determine which program segments contain sections that we're keeping.
        let mut keep_segments = if program_segments.has_custom_phdrs() {
            vec![true; program_segments.len()]
        } else {
            let mut keep_segments = program_segments
                .iter()
                .map(|details| details.always_keep())
                .collect_vec();
            let mut active_segments = Vec::with_capacity(4);
            for event in output_order {
                match event {
                    OrderEvent::SegmentStart(segment_id) => active_segments.push(segment_id),
                    OrderEvent::SegmentEnd(segment_id) => {
                        active_segments.retain(|a| *a != segment_id);
                    }
                    OrderEvent::Section(section_id) => {
                        if *keep_sections.get(section_id) {
                            for segment_id in &active_segments {
                                keep_segments[segment_id.as_usize()] = true;
                            }
                            active_segments.clear();
                        }
                    }
                    OrderEvent::SetLocation(..)
                    | OrderEvent::SetLocationRelative(..)
                    | OrderEvent::SetSectionAddress(_) => {}
                }
            }

            if !resources.symbol_db.args.should_output_partial_object() {
                // Always keep the program headers segment even though we don't emit any sections in
                // it.
                keep_segments.get_mut(0).replace(&mut true);
            }
            keep_segments
        };
        P::update_segment_keep_list(
            program_segments,
            &mut keep_segments,
            resources.symbol_db.args,
        );

        let active_segment_ids = if resources.symbol_db.args.should_output_partial_object() {
            vec![]
        } else {
            (0..program_segments.len())
                .map(ProgramSegmentId::new)
                .filter(|id| keep_segments[id.as_usize()] || program_segments.is_stack_segment(*id))
                .collect()
        };

        let header_info = HeaderInfo {
            num_output_sections_with_content: num_sections
                .try_into()
                .expect("output section count must fit in a u32"),

            partial_link_section_name_bytes: partial_link_plan
                .map_or(0, |plan| plan.section_name_bytes),

            active_segment_ids,
            should_load_headers: true,
        };

        // Allocate space for headers based on segment and section counts.
        P::allocate_header_sizes(
            self,
            extra_sizes,
            &header_info,
            program_segments,
            output_sections,
            resources,
            resources.symbol_db.args,
        );

        self.header_info = Some(header_info);
        partial_link
    }

    fn finalise_layout(
        self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut ResolutionWriter<P>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result<PreludeLayout<'data, P>> {
        let header_layout = resources
            .section_layouts
            .get(crate::output_section_id::FILE_HEADER);
        assert_eq!(header_layout.file_offset, 0);

        let format_specific = P::finalise_prelude_layout(&self, memory_offsets, resources)?;

        self.internal_symbols
            .finalise_layout(memory_offsets, resolutions_out, resources)?;

        if resources.symbol_db.args.should_write_linker_identity()
            && let Some(comment_section_id) = P::COMMENT_SECTION_ID
        {
            memory_offsets.increment(
                comment_section_id.regular_part_id::<P>(alignment::MIN),
                self.identity.len() as u64,
            );
        }

        resources.merged_strings.for_each(|section_id, merged| {
            if merged.len() > 0 {
                memory_offsets.increment(
                    section_id.regular_part_id::<P>(alignment::MIN),
                    merged.len(),
                );
            }
        });

        Ok(PreludeLayout {
            internal_symbols: self.internal_symbols,
            entry_symbol_id: self.entry_symbol_id,
            identity: self.identity,
            dynamic_linker: self.dynamic_linker,
            header_info: self
                .header_info
                .expect("we should have computed header info by now"),
            format_specific,
        })
    }
}

pub(crate) fn load_redirect_referenced_symbol<'data, 'scope, A: Arch>(
    resources: &'scope GraphResources<'data, '_, <A as Arch>::Platform>,
    queue: &mut LocalWorkQueue<A::Platform>,
    scope: &Scope<'scope>,
    symbol_id: SymbolId,
) {
    let file_id = resources.symbol_db.file_id_for_symbol(symbol_id);
    let old_flags = resources
        .per_symbol_flags
        .get_atomic(symbol_id)
        .fetch_or(ValueFlags::DIRECT);

    if !old_flags.has_resolution() {
        queue.send_work::<A>(
            resources,
            file_id,
            WorkItem::LoadGlobalSymbol(symbol_id),
            scope,
        );
    }
}

fn load_expression_referenced_symbols<'data, 'scope, A: Arch>(
    resources: &'scope GraphResources<'data, '_, <A as Arch>::Platform>,
    queue: &mut LocalWorkQueue<A::Platform>,
    scope: &Scope<'scope>,
    expression: &Expression<'data>,
) {
    // Also mark any symbols in the expression as used and queue it for loading to
    // prevent it from being GC'd.
    expression.visit_expressions(&mut |e| {
        if let crate::linker_script::Expression::Symbol(target_name) = e
            && let Some(target_symbol_id) = resources
                .symbol_db
                .get_unversioned(&UnversionedSymbolName::prehashed(target_name))
        {
            let canonical_target_id = resources.symbol_db.definition(target_symbol_id);
            load_redirect_referenced_symbol::<A>(resources, queue, scope, canonical_target_id);
        }
        true
    });
}

impl<'data, P: Platform> InternalSymbols<'data, P> {
    fn activate_symbols<'scope, A: Arch<Platform = P>>(
        &self,
        common: &mut CommonGroupState<'data, P>,
        resources: &'scope GraphResources<'data, '_, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        for (offset, def_info) in self.symbol_definitions.iter().enumerate() {
            // PROVIDE symbols are defined only if referenced.
            if matches!(&def_info.placement, SymbolPlacement::Redirect(redirect) if redirect.is_provide())
            {
                continue;
            }

            let symbol_id = self.start_symbol_id.add_usize(offset);
            let canonical_id = resources.symbol_db.definition(symbol_id);
            let should_export = self.symbol_id_range().contains(canonical_id);

            Self::activate_symbol_def::<A>(
                common,
                canonical_id,
                def_info,
                should_export,
                resources,
                queue,
                scope,
            )?;
        }

        Ok(())
    }

    fn activate_symbol_def<'scope, A: Arch<Platform = P>>(
        common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        def_info: &InternalSymDefInfo<'data, P>,
        should_export: bool,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        // Mark the section referenced by this symbol so that empty sections defined by the
        // linker script are still emitted. Symbols defined within an output-section body keep
        // that section alive. Symbols between output sections instead belong to the preceding
        // emitted section, so they must not retain an otherwise discarded section.
        let section_id = match &def_info.placement {
            SymbolPlacement::Redirect(Redirect {
                loc:
                    SymbolLoc::SectionStartRelative(section_id)
                    | SymbolLoc::SectionEndRelative(section_id),
                ..
            }) => Some(*section_id),
            _ => None,
        };
        if let Some(section_id) = section_id {
            resources
                .must_keep_sections
                .get(section_id)
                .fetch_or(true, atomic::Ordering::Relaxed);
        }

        if let SymbolPlacement::Redirect(redirect) = &def_info.placement {
            load_redirect_referenced_symbol::<A>(resources, queue, scope, symbol_id);
            load_expression_referenced_symbols::<A>(resources, queue, scope, &redirect.expression);
        }

        let flags = resources.per_symbol_flags.flags_for_symbol(symbol_id);
        if !should_export
            || def_info.symbol.is_hidden()
            || def_info.name.is_empty()
            || flags.is_downgraded_to_local()
            || flags.contains(ValueFlags::HIDDEN)
        {
            return Ok(());
        }

        let old_flags = resources
            .per_symbol_flags
            .get_atomic(symbol_id)
            .fetch_or(ValueFlags::EXPORT_DYNAMIC);

        if !old_flags.needs_export_dynamic() && resources.symbol_db.output_kind.needs_dynsym() {
            export_dynamic(common, symbol_id, resources.symbol_db)?;
        }

        Ok(())
    }

    fn allocate_symbol_table_sizes(
        &self,
        sizes: &mut OutputSectionPartMap<u64>,
        symbol_db: &SymbolDb<'data, P>,
        mut kept_symbol_flags: impl FnMut(SymbolId, &InternalSymDefInfo<P>) -> Option<ValueFlags>,
    ) -> Result {
        // Allocate space in the symbol table for the symbols that we define.
        for (index, def_info) in self.symbol_definitions.iter().enumerate() {
            if def_info.name.is_empty() {
                continue;
            }
            let symbol_id = self.start_symbol_id.add_usize(index);
            if !symbol_db.is_canonical(symbol_id) || symbol_id.is_undefined() {
                continue;
            }

            let Some(flags) = kept_symbol_flags(symbol_id, def_info) else {
                continue;
            };

            P::allocate_internal_symbol(symbol_id, def_info, flags, sizes, symbol_db)?;
        }
        Ok(())
    }

    fn finalise_layout(
        &self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut ResolutionWriter<P>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result {
        // Define symbols that are optionally put at the start/end of some sections.
        for (local_index, def_info) in self.symbol_definitions.iter().enumerate() {
            let symbol_id = self.start_symbol_id.add_usize(local_index);

            let resolution =
                create_internal_symbol_resolution(memory_offsets, resources, def_info, symbol_id);

            resolutions_out.write(resolution)?;
        }
        Ok(())
    }

    pub(crate) fn symbol_id_range(&self) -> SymbolIdRange {
        SymbolIdRange::input(self.start_symbol_id, self.symbol_definitions.len())
    }
}

fn create_internal_symbol_resolution<'data, P: Platform>(
    memory_offsets: &mut OutputSectionPartMap<u64>,
    resources: &FinaliseLayoutResources<'_, 'data, P>,
    def_info: &InternalSymDefInfo<P>,
    symbol_id: SymbolId,
) -> Option<Resolution<P>> {
    if def_info.name.is_empty() || !resources.symbol_db.is_canonical(symbol_id) {
        return None;
    }

    if !resources
        .per_symbol_flags
        .flags_for_symbol(symbol_id)
        .has_resolution()
    {
        return None;
    }

    let raw_value = match def_info.placement {
        SymbolPlacement::Undefined
        | SymbolPlacement::ForceUndefined
        | SymbolPlacement::PlatformSpecific(_) => 0,
        SymbolPlacement::SectionStart(section_id) => {
            resources.section_layouts.get(section_id).mem_offset
        }
        SymbolPlacement::SectionStartOffset(section_id, offset) => {
            let sec = resources.section_layouts.get(section_id);
            sec.mem_offset + offset
        }
        SymbolPlacement::SectionEnd(section_id) => {
            let sec = resources.section_layouts.get(section_id);
            sec.mem_offset + sec.mem_size
        }
        SymbolPlacement::TlsEnd(_) => resources.segment_layouts.tls_end_address(),
        SymbolPlacement::SectionGroupEnd(section_id) => {
            let mut end = {
                let sec = resources.section_layouts.get(section_id);
                sec.mem_offset + sec.mem_size
            };

            for (id, info) in resources.output_sections.ids_with_info() {
                if let SectionKind::Secondary(primary_id) = info.kind
                    && primary_id == section_id
                {
                    let sec = resources.section_layouts.get(id);
                    let candidate_end = sec.mem_offset + sec.mem_size;
                    if candidate_end > end {
                        end = candidate_end;
                    }
                }
            }
            end
        }
        SymbolPlacement::Redirect(_) => {
            // For redirects to other symbols, we defer resolution until later when all symbols have
            // been resolved. This is handled by update_redirect_resolutions() which is called after
            // layout is complete.
            0
        }
        SymbolPlacement::LoadBaseAddress => resources
            .segment_layouts
            .segments
            .iter()
            .find(|seg| resources.program_segments.segment_def(seg.id).is_loadable())
            .map(|seg| seg.sizes.mem_offset)?,
    };

    let flags = resources
        .symbol_db
        .flags_for_symbol(resources.per_symbol_flags, symbol_id);

    Some(P::create_resolution(
        flags,
        raw_value,
        None,
        memory_offsets,
        resources.symbol_db.args,
        resources.symbol_db.output_kind,
        flags.is_linker_script_symbol(),
    ))
}

/// Emits an undefined symbol error or warning if applicable.
#[inline]
pub(crate) fn check_for_undefined<A: Arch>(
    object: &ObjectLayoutState<A::Platform>,
    section: &<A::Platform as Platform>::SectionHeader,
    rel_offset: u64,
    local_sym_index: object::SymbolIndex,
    flags: ValueFlags,
    symbol_id: SymbolId,
    resources: &GraphResources<A::Platform>,
) -> Result {
    if !flags.is_absolute() {
        return Ok(());
    }

    // For performance reasons, we want the above is_absolute check inlined, but not the rest of the
    // code.
    check_for_undefined_non_inline::<A>(
        object,
        section,
        rel_offset,
        local_sym_index,
        symbol_id,
        resources,
    )
}

#[inline(never)]
fn check_for_undefined_non_inline<A: Arch>(
    object: &ObjectLayoutState<A::Platform>,
    section: &<A::Platform as Platform>::SectionHeader,
    rel_offset: u64,
    local_sym_index: object::SymbolIndex,
    symbol_id: SymbolId,
    resources: &GraphResources<A::Platform>,
) -> Result {
    let symbol_db = resources.symbol_db;

    if !should_emit_undefined_error(object, local_sym_index, symbol_id, symbol_db) {
        return Ok(());
    }

    let symbol_name = symbol_db.symbol_name_for_display(symbol_id);
    let source_info = A::get_source_info(object.object, &object.relocations, section, rel_offset)
        .context("Failed to get source info")?;

    if symbol_db.args.should_error_on_unresolved_symbols() {
        resources.report_error(crate::error::Error::undefined_symbol(
            symbol_name.to_string(),
            source_info,
            object.input.to_string(),
        ));
    } else {
        resources.symbol_db.warning(format!(
            "Undefined symbol {symbol_name}, referenced by {}\n    {}",
            source_info, object.input,
        ));
    }

    Ok(())
}

fn should_emit_undefined_error<P: Platform>(
    object: &ObjectLayoutState<P>,
    local_sym_index: object::SymbolIndex,
    symbol_id: SymbolId,
    symbol_db: &SymbolDb<P>,
) -> bool {
    let Ok(local_symbol) = object.object.symbol(local_sym_index) else {
        // If we can't read the symbol, the error will be reported elsewhere.
        return false;
    };

    if symbol_db
        .args
        .should_allow_object_undefined(symbol_db.output_kind)
        || local_symbol.is_weak()
    {
        return false;
    }

    match symbol_db.args.unresolved_symbols_behaviour() {
        crate::args::UnresolvedSymbols::IgnoreAll
        | crate::args::UnresolvedSymbols::IgnoreInObjectFiles => false,
        _ => symbol_db.is_undefined(symbol_id),
    }
}

impl<'data, P: Platform> SyntheticSymbolsLayoutState<'data, P> {
    fn new(
        input_state: resolution::ResolvedSyntheticSymbols<'data, P>,
    ) -> SyntheticSymbolsLayoutState<'data, P> {
        SyntheticSymbolsLayoutState {
            file_id: input_state.file_id,
            symbol_id_range: SymbolIdRange::input(
                input_state.start_symbol_id,
                input_state.symbol_definitions.len(),
            ),
            internal_symbols: InternalSymbols {
                symbol_definitions: input_state.symbol_definitions,
                start_symbol_id: input_state.start_symbol_id,
            },
            start_stop_sections: input_state.start_stop_sections,
        }
    }

    fn finalise_sizes(
        &self,
        common: &mut CommonGroupState<'data, P>,
        per_symbol_flags: &AtomicPerSymbolFlags,
        resources: &FinaliseSizesResources<'data, '_, P>,
    ) -> Result {
        let symbol_db = resources.symbol_db;

        if !symbol_db.args.should_strip_all() {
            self.internal_symbols.allocate_symbol_table_sizes(
                &mut common.mem_sizes,
                symbol_db,
                |symbol_id, _| {
                    // For user-defined start/stop symbols, we only emit them if they're referenced.
                    let flags = per_symbol_flags.flags_for_symbol(symbol_id);
                    flags.has_resolution().then_some(flags)
                },
            )?;
        }

        Ok(())
    }

    fn finalise_layout(
        self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut ResolutionWriter<P>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result<SyntheticSymbolsLayout<'data, P>> {
        self.internal_symbols
            .finalise_layout(memory_offsets, resolutions_out, resources)?;

        Ok(SyntheticSymbolsLayout {
            internal_symbols: self.internal_symbols,
        })
    }
}

impl<'data, P: Platform> EpilogueLayoutState<P> {
    fn new(
        args: &P::Args,
        output_kind: OutputKind,
        dynamic_symbol_definitions: &mut [DynamicSymbolDefinition<'data, P>],
        group_states: &[GroupState<'data, P>],
    ) -> Self {
        EpilogueLayoutState {
            format_specific: P::new_epilogue_layout(
                args,
                output_kind,
                dynamic_symbol_definitions,
                group_states,
            ),
        }
    }

    fn apply_late_size_adjustments(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        total_sizes: &mut OutputSectionPartMap<u64>,
        output_sections: &OutputSections<P>,
        resources: &FinaliseSizesResources<'data, '_, P>,
    ) -> Result {
        let mut extra_sizes = common.mem_sizes.new_empty_like();
        for sec in resources.script_sorted_sections {
            extra_sizes.increment(sec.part_id, sec.size);
        }
        P::apply_late_size_adjustments_epilogue(
            &mut self.format_specific,
            total_sizes,
            &mut extra_sizes,
            output_sections,
            resources.dynamic_symbol_definitions,
            resources.format_specific,
            resources.symbol_db.args,
        )?;

        // See comments in Prelude::apply_late_size_adjustments.
        total_sizes.merge(&extra_sizes);
        common.mem_sizes.merge(&extra_sizes);

        Ok(())
    }

    fn finalise_sizes(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        resources: &FinaliseSizesResources<'data, '_, P>,
    ) -> Result<()> {
        let symbol_db = resources.symbol_db;

        P::finalise_sizes_epilogue(
            &mut self.format_specific,
            &mut common.mem_sizes,
            resources.dynamic_symbol_definitions,
            resources.format_specific,
            symbol_db,
        )
    }

    fn finalise_layout(
        mut self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result<EpilogueLayout<P>> {
        let dynsym_start_index = P::DYNSYM_SECTION_ID
            .and_then(|section_id| {
                P::single_part_id(section_id).map(|part_id| (section_id, part_id))
            })
            .map(|(section_id, part_id)| {
                ((memory_offsets.get(part_id)
                    - resources.section_layouts.get(section_id).mem_offset)
                    / size_of::<P::SymtabEntry>() as u64)
                    .try_into()
                    .context("Too many dynamic symbols")
            })
            .transpose()?
            .unwrap_or(0);

        P::finalise_layout_epilogue(
            &mut self.format_specific,
            memory_offsets,
            resources.symbol_db,
            resources.format_specific,
            dynsym_start_index,
            resources.dynamic_symbol_definitions,
        )?;
        for sec in resources.script_sorted_sections {
            let offset = memory_offsets.get_mut(sec.part_id);
            *offset = sec.alignment.align_up(*offset);
            *offset += sec.size;
        }
        Ok(EpilogueLayout {
            format_specific: self.format_specific,
            dynsym_start_index,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct HeaderInfo {
    pub(crate) num_output_sections_with_content: u32,
    pub(crate) partial_link_section_name_bytes: u64,
    pub(crate) active_segment_ids: Vec<ProgramSegmentId>,
    pub(crate) should_load_headers: bool,
}

/// Construct a new inactive instance, which means we don't yet load non-GC sections and only
/// load them later if a symbol from this object is referenced.
fn new_object_layout_state<P: Platform>(
    input_state: resolution::ResolvedObject<P>,
) -> FileLayoutState<P> {
    // Note, this function is called for all objects from a single thread, so don't be tempted to do
    // significant work here. Do work when activate is called instead. Doing it there also means
    // that we don't do the work unless the object is actually needed.

    FileLayoutState::Object(ObjectLayoutState {
        file_id: input_state.common.file_id,
        symbol_id_range: input_state.common.symbol_id_range,
        section_id_range: input_state.section_id_range,
        input: input_state.common.input,
        object: input_state.common.object,
        section_groups: input_state.section_groups,
        sections: input_state.sections,
        link_order_dependents: Vec::new(),
        relocations: input_state.relocations,
        format_specific: P::new_object_layout_state_ext(input_state.format_specific),
        section_relax_deltas: RelaxDeltaMap::new(),
        script_sorted_sections: input_state.script_sorted_sections,
        thunk_block_id: ThunkBlockId::default(),
        owns_thunk_block: false,
        post_gc_primary_bytes: 0,
        erratum_sections: HashMap::new(),
        allocated_common_symbols: HashSet::new(),
    })
}

fn new_dynamic_object_layout_state<'data, P: Platform>(
    input_state: &resolution::ResolvedDynamic<'data, P>,
    args: &P::Args,
) -> FileLayoutState<'data, P> {
    FileLayoutState::Dynamic(DynamicLayoutState {
        file_id: input_state.common.file_id,
        symbol_id_range: input_state.common.symbol_id_range,
        lib_name: input_state.lib_name(),
        object: input_state.common.object,
        input: input_state.common.input,
        format_specific: P::new_dynamic_layout_state_ext(input_state, args),
    })
}

impl<'data, P: Platform> ObjectLayoutState<'data, P> {
    #[inline(always)]
    fn activate<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        P::activate_object_gc::<A>(self, common, resources, queue, scope)?;

        if let Some(mode) = export_symbols_mode(resources.symbol_db, &self.input) {
            self.load_non_hidden_symbols::<A>(common, resources, queue, mode, scope)?;
        }

        Ok(())
    }
}

pub(crate) fn export_symbols_mode<P: Platform>(
    symbol_db: &SymbolDb<P>,
    input: &InputRef,
) -> Option<ExportSymbolsMode> {
    let may_export_automatically =
        || !input.has_archive_semantics() || symbol_db.args.should_export_dynamic(input.lib_name());

    if symbol_db.output_kind == OutputKind::SharedObject && may_export_automatically() {
        return Some(ExportSymbolsMode::All);
    }

    if symbol_db.output_kind.needs_dynsym()
        && symbol_db.args.should_export_all_dynamic_symbols()
        && may_export_automatically()
    {
        return Some(ExportSymbolsMode::All);
    }

    if symbol_db.output_kind.needs_dynsym() && symbol_db.export_list.is_some() {
        return Some(ExportSymbolsMode::MatchingExportList);
    }

    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportSymbolsMode {
    MatchingExportList,

    /// All eligible definitions, subject to any restrictive export list.
    All,
}

impl<'data, P: Platform<GcUnit = SectionGcUnit>> ObjectLayoutState<'data, P> {
    pub(crate) fn activate_section_gc<'scope, A>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result
    where
        A: Arch<Platform = P>,
    {
        let mut frame_section_indices = SmallVec::<[SectionIndex; 2]>::new();
        let mut note_gnu_property_section = None;
        let mut riscv_attributes_section = None;
        let mut aarch64_attributes_section = None;
        let mut init_func_section_indices = SmallVec::<[SectionIndex; 1]>::new();
        let mut compact_unwind_section_indices = SmallVec::<[SectionIndex; 1]>::new();

        let no_gc = !resources.symbol_db.args.should_gc_sections();

        for (i, section) in self.sections.iter().enumerate() {
            match section {
                SectionSlot::MustLoad(..)
                | SectionSlot::UnloadedDebugInfo {
                    must_load: true, ..
                } => {
                    queue.send_gc_unit_request::<A>(
                        self.file_id,
                        SectionGcUnit::new(object::SectionIndex(i)),
                        resources,
                        scope,
                    );
                }
                SectionSlot::Unloaded(_)
                | SectionSlot::UnloadedDebugInfo {
                    must_load: false, ..
                } => {
                    if no_gc
                        && !(resources.symbol_db.args.emit_relocs()
                            && self
                                .object
                                .section(object::SectionIndex(i))
                                .is_ok_and(|s| s.is_rela() || s.is_rel()))
                    {
                        queue.send_gc_unit_request::<A>(
                            self.file_id,
                            SectionGcUnit::new(object::SectionIndex(i)),
                            resources,
                            scope,
                        );
                    } else if !no_gc
                        && matches!(section, SectionSlot::Unloaded(_))
                        && let Some(linked_to) = self
                            .object
                            .section(object::SectionIndex(i))?
                            .link_order_target()
                    {
                        self.link_order_dependents
                            .push((linked_to, object::SectionIndex(i)));
                    }
                }
                SectionSlot::MergeStrings(_) => {
                    // We currently always load everything in merge-string sections. i.e. we don't
                    // GC unreferenced data. So the only thing we need to do here is propagate
                    // section flags.
                    let index = object::SectionIndex(i);
                    let header = self.object.section(index)?;
                    let part_id =
                        self.section_part_id(index, &resources.symbol_db.section_part_ids);

                    common.store_section_attributes(part_id, header, resources.output_sections);
                }
                SectionSlot::FrameData(index) => {
                    frame_section_indices.push(*index);
                }
                SectionSlot::NoteGnuProperty(index) => {
                    note_gnu_property_section = Some(*index);
                }
                SectionSlot::RiscvVAttributes(index) => {
                    riscv_attributes_section = Some(*index);
                }
                SectionSlot::AArch64Attributes(index) => {
                    aarch64_attributes_section = Some(*index);
                }
                SectionSlot::InitFunc(index) => {
                    init_func_section_indices.push(*index);
                }
                SectionSlot::CompactUnwind(index) => {
                    compact_unwind_section_indices.push(*index);
                }
                _ => (),
            }
        }

        self.link_order_dependents
            .sort_unstable_by_key(|&(linked_to, _)| linked_to.0);

        for frame_data_section_index in frame_section_indices {
            <A::Platform as Platform>::load_exception_frame_data::<A>(
                self,
                common,
                frame_data_section_index,
                resources,
                queue,
                scope,
            )?;
            self.load_relocation_section(common, frame_data_section_index, resources)?;
        }

        if let Some(section_index) = note_gnu_property_section {
            self.object
                .process_gnu_note_section(&mut self.format_specific, section_index)?;
        }

        if let Some(riscv_attributes_index) = riscv_attributes_section {
            A::process_riscv_attributes(
                self.object,
                &mut self.format_specific,
                riscv_attributes_index,
            )
            .context("Cannot parse .riscv.attributes section")?;
        }

        if let Some(aarch64_attributes_index) = aarch64_attributes_section {
            A::process_aarch64_build_attributes(
                self.object,
                &mut self.format_specific,
                aarch64_attributes_index,
            )
            .context("Cannot parse .ARM.attributes section")?;
        }

        for init_function_section_index in init_func_section_indices {
            <A::Platform as Platform>::process_init_func_section::<A>(
                self,
                common,
                init_function_section_index,
                resources,
                queue,
                scope,
            )?;
        }
        for compact_unwind_section_index in compact_unwind_section_indices {
            <A::Platform as Platform>::process_compact_unwind_section::<A>(
                self,
                common,
                compact_unwind_section_index,
                resources,
                queue,
                scope,
            )?;
        }

        Ok(())
    }
}

impl<'data, P: Platform> ObjectLayoutState<'data, P> {
    pub(crate) fn handle_section_load_request<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        section_index: SectionIndex,
        scope: &Scope<'scope>,
    ) -> Result<(), Error> {
        // Live merged strings don't retain other members of their section group.
        if matches!(
            self.sections[section_index.0],
            SectionSlot::MergeStrings(_)
                | SectionSlot::Loaded(_)
                | SectionSlot::Sorted(_)
                | SectionSlot::LoadedDebugInfo(_)
        ) {
            return Ok(());
        }

        self.section_groups
            .visit_group_once(section_index, |member| {
                if member != section_index
                    && matches!(
                        self.sections[member.0],
                        SectionSlot::Unloaded(_)
                            | SectionSlot::MustLoad(_)
                            | SectionSlot::UnloadedDebugInfo { .. }
                    )
                {
                    queue
                        .local_work
                        .push(WorkItem::LoadGcUnit(GcLoadRequest::new(
                            self.file_id,
                            P::gc_unit_for_section(member),
                        )));
                }
            });

        if !self.link_order_dependents.is_empty() {
            let start = self
                .link_order_dependents
                .partition_point(|&(linked_to, _)| linked_to.0 < section_index.0);
            for &(_, dependent) in self.link_order_dependents[start..]
                .iter()
                .take_while(|&&(linked_to, _)| linked_to == section_index)
            {
                if matches!(self.sections[dependent.0], SectionSlot::Unloaded(_)) {
                    queue
                        .local_work
                        .push(WorkItem::LoadGcUnit(GcLoadRequest::new(
                            self.file_id,
                            P::gc_unit_for_section(dependent),
                        )));
                }
            }
        }

        match &self.sections[section_index.0] {
            SectionSlot::Unloaded(unloaded) | SectionSlot::MustLoad(unloaded) => {
                self.load_section::<A>(common, queue, *unloaded, section_index, resources, scope)?;
            }
            &SectionSlot::UnloadedDebugInfo { needs_sorting, .. } => {
                // On RISC-V, the debug info sections contain relocations to local symbols (e.g.
                // labels).
                self.load_debug_section::<A>(common, section_index, needs_sorting, resources)?;
            }
            SectionSlot::Discard => {
                if self.section_groups.is_discarded(section_index) {
                    bail!(
                        "{self}: reference to discarded COMDAT section `{}`",
                        self.object.section_display_name(section_index)
                    );
                }
                bail!(
                    "{self}: Don't know what segment to put `{}` in, but it's referenced",
                    self.object.section_display_name(section_index),
                );
            }
            SectionSlot::Loaded(_)
            | SectionSlot::IcfFolded(_)
            | SectionSlot::Sorted(_)
            | SectionSlot::PartialLinkSingleton(_)
            | SectionSlot::FrameData(..)
            | SectionSlot::LoadedDebugInfo(..)
            | SectionSlot::NoteGnuProperty(..)
            | SectionSlot::RiscvVAttributes(..)
            | SectionSlot::AArch64Attributes(..)
            | SectionSlot::InitFunc(..)
            | SectionSlot::CompactUnwind(..)
            | SectionSlot::MergeStrings(_) => {}
        }

        Ok(())
    }

    fn load_section<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        queue: &mut LocalWorkQueue<P>,
        unloaded: UnloadedSection,
        section_index: SectionIndex,
        resources: &'scope GraphResources<'data, 'scope, P>,
        scope: &Scope<'scope>,
    ) -> Result {
        let part_id = self.section_part_id(section_index, &resources.symbol_db.section_part_ids);
        let header = self.object.section(section_index)?;

        let mut section = Section::create(header, self, part_id)?;

        if header.is_executable() {
            P::analyze_text_section::<A>(
                self,
                section_index,
                resources.symbol_db.args,
                &mut section,
            )?;
        }

        <A::Platform as Platform>::load_object_section_relocations::<A>(
            self,
            common,
            queue,
            resources,
            section,
            section_index,
            scope,
        )?;

        tracing::debug!(loaded_section = %self.object.section_display_name(section_index), file = %self.input);

        self.sections[section_index.0] = if unloaded.sort_kind.is_sorted()
            && P::is_special_section(self.object.section_name(section_index).unwrap_or_default())
        {
            P::record_loaded_special_section(&mut self.format_specific, section_index.into());
            SectionSlot::Sorted(SortedSection {
                // Filled in later.
                address: 0,
                section,
                is_debug_info: false,
            })
        } else if unloaded.sort_kind.is_sorted() {
            self.script_sorted_sections.push(ScriptSortedSectionDetail {
                index: section_index.into(),
                sort_kind: unloaded.sort_kind,
            });
            SectionSlot::Sorted(SortedSection {
                // Filled in later.
                address: 0,
                section,
                is_debug_info: false,
            })
        } else {
            // Space for the section is allocated by `finalise_sizes`, once we know that the section
            // is still loaded. See `allocate_loaded_sections`.
            SectionSlot::Loaded(section)
        };

        common.store_section_attributes(part_id, header, resources.output_sections);

        self.load_relocation_section(common, section_index, resources)?;

        // When writing a relocatable object, relocation sections are copied through like any other
        // input section. Without GC every section gets requested, but with GC nothing else refers
        // to a relocation section, so we need to request the one that belongs to this section.
        if resources.symbol_db.args.should_output_partial_object()
            && resources.symbol_db.args.should_gc_sections()
            && let Some(rela_index) = P::relocation_section(&self.relocations, section_index)
            && matches!(self.sections[rela_index.0], SectionSlot::Unloaded(_))
        {
            queue
                .local_work
                .push(WorkItem::LoadGcUnit(GcLoadRequest::new(
                    self.file_id,
                    P::gc_unit_for_section(rela_index),
                )));
        }
        let section_id = part_id.output_section_id::<P>();

        if section.size > 0 {
            P::non_empty_section_loaded::<A>(self, common, queue, unloaded, resources, scope)?;
        } else if P::is_zero_sized_section_content(section_id) {
            resources.keep_section(section_id);
        }

        Ok(())
    }

    fn load_relocation_section<'scope>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        target_section_index: SectionIndex,
        resources: &'scope GraphResources<'data, 'scope, P>,
    ) -> Result {
        if resources.symbol_db.args.emit_relocs()
            && let Some(rela_sec_idx) =
                P::relocation_section(&self.relocations, target_section_index)
        {
            let rela_part_id =
                self.section_part_id(rela_sec_idx, &resources.symbol_db.section_part_ids);
            if rela_part_id != crate::part_id::UNMAPPED {
                let rela_header = self.object.section(rela_sec_idx)?;
                let rela_section = Section::create(rela_header, self, rela_part_id)?;
                common.store_section_attributes(
                    rela_part_id,
                    rela_header,
                    resources.output_sections,
                );
                self.sections[rela_sec_idx.0] = SectionSlot::Loaded(rela_section);
            }
        }
        Ok(())
    }

    fn load_debug_section<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        section_index: SectionIndex,
        needs_sorting: bool,
        resources: &'scope GraphResources<'data, '_, P>,
    ) -> Result {
        let part_id = self.section_part_id(section_index, &resources.symbol_db.section_part_ids);
        let header = self.object.section(section_index)?;
        let section = Section::create(header, self, part_id)?;

        // Note: We intentionally do NOT process debug relocations here. On some architectures (like
        // RISC-V and LoongArch64), debug sections reference local symbols (e.g. .LFB0, .LFE0) in
        // code sections. Processing those relocations during GC would send symbol requests that
        // load those code sections, defeating garbage collection. Instead, debug relocations are
        // resolved at write time in `apply_debug_relocation`, which uses tombstone values for
        // symbols in GC'd sections and computes addresses from section resolutions for symbols in
        // live sections.

        tracing::debug!(loaded_debug_section = %self.object.section_display_name(section_index),);
        self.sections[section_index.0] = if needs_sorting {
            self.script_sorted_sections.push(ScriptSortedSectionDetail {
                index: section_index.into(),
                sort_kind: crate::layout_rules::SortKind::None,
            });
            SectionSlot::Sorted(SortedSection {
                // Filled in later.
                address: 0,
                section,
                is_debug_info: true,
            })
        } else {
            SectionSlot::LoadedDebugInfo(section)
        };
        common.store_section_attributes(part_id, header, resources.output_sections);
        self.load_relocation_section(common, section_index, resources)?;

        Ok(())
    }

    fn finalise_sizes<A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        per_symbol_flags: &AtomicPerSymbolFlags,
        resources: &FinaliseSizesResources<'data, '_, P>,
        output_sections: &OutputSections<P>,
    ) -> Result {
        if !resources.symbol_db.args.should_strip_all() {
            self.allocate_symtab_space(common, resources.symbol_db, per_symbol_flags)?;
        }
        self.allocate_loaded_sections::<A>(common, resources, output_sections);

        P::finalise_object_sizes(self, common);

        Ok(())
    }

    /// Allocates space for each of our sections that is still loaded. We do this here rather than
    /// when each section is loaded so that anything that runs between graph traversal and size
    /// finalisation (e.g. identical code folding) can drop a section without needing to undo an
    /// earlier allocation.
    fn allocate_loaded_sections<A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        resources: &FinaliseSizesResources<'data, '_, P>,
        output_sections: &OutputSections<P>,
    ) {
        let symbol_db = resources.symbol_db;
        let part_ids = &symbol_db.section_part_ids[self.section_id_range.as_usize()];
        let mut primary_bytes = 0;

        for (slot, &part_id) in self.sections.iter().zip(part_ids) {
            match slot {
                SectionSlot::Loaded(section) => {
                    common.allocate(part_id, section.capacity(part_id, output_sections));

                    P::allocate_resolution::<A>(
                        ValueFlags::empty(),
                        &mut common.mem_sizes,
                        symbol_db.output_kind,
                        symbol_db.args,
                        false,
                    );

                    if Some(part_id) == resources.thunk_primary_part_id {
                        primary_bytes += section.size;
                    }
                }
                // Space for sorted sections is allocated by the epilogue.
                SectionSlot::Sorted(sorted) => {
                    if Some(part_id) == resources.thunk_primary_part_id {
                        primary_bytes += sorted.section.size;
                    }
                }
                SectionSlot::LoadedDebugInfo(section) => {
                    common.allocate(part_id, section.capacity(part_id, output_sections));
                }
                _ => {}
            }
        }

        self.post_gc_primary_bytes = primary_bytes;
    }

    fn allocate_symtab_space(
        &self,
        common: &mut CommonGroupState<'data, P>,
        symbol_db: &SymbolDb<'data, P>,
        per_symbol_flags: &AtomicPerSymbolFlags,
    ) -> Result {
        let _file_span = symbol_db.args.common().trace_span_for_file(self.file_id());
        P::allocate_object_symtab_space(self, common, symbol_db, per_symbol_flags)
    }

    fn finalise_layout(
        mut self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut ResolutionWriter<P>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result<ObjectLayout<'data, P>> {
        let _file_span = resources
            .symbol_db
            .args
            .common()
            .trace_span_for_file(self.file_id());
        let symbol_id_range = self.symbol_id_range();

        let sframe_section_id = P::SFRAME_SECTION_ID;
        let sframe_start_address = sframe_section_id
            .map(|section_id| resources.section_layouts.get(section_id).mem_offset);
        let mut sframe_ranges = Vec::new();

        let mut section_resolutions = Vec::with_capacity(self.sections.len());
        let section_id_range = self.section_id_range;
        let object_part_ids = &resources.symbol_db.section_part_ids[section_id_range.as_usize()];

        // Thunk landing pads go immediately before the input section containing their target.
        let file_id = self.file_id();

        for (section_index, (slot, &part_id)) in
            self.sections.iter_mut().zip(object_part_ids).enumerate()
        {
            resources.thunk_landing_pads.assign_before_section(
                file_id,
                section_index,
                memory_offsets,
                resources.thunk_landing_pad_addresses,
            );

            let resolution = match slot {
                SectionSlot::Loaded(sec) => {
                    let address = memory_offsets.get(part_id);
                    // TODO: We probably need to be able to handle sections that are ifuncs and
                    // sections that need a TLS GOT struct.
                    *memory_offsets.get_mut(part_id) +=
                        sec.capacity(part_id, resources.output_sections);

                    // Collect SFrame section ranges while we're already iterating
                    if Some(part_id.output_section_id::<P>()) == sframe_section_id {
                        let offset = (address - sframe_start_address.unwrap()) as usize;
                        let len = sec
                            .content_size(self.erratum_sections.get(&section_resolutions.len()))
                            as usize;
                        sframe_ranges.push(offset..offset + len);
                    }

                    SectionResolution { address }
                }

                SectionSlot::Sorted(sec) => SectionResolution {
                    address: sec.address,
                },

                &mut SectionSlot::LoadedDebugInfo(sec) => {
                    let address = memory_offsets.get(part_id);
                    *memory_offsets.get_mut(part_id) +=
                        sec.capacity(part_id, resources.output_sections);
                    SectionResolution { address }
                }
                SectionSlot::FrameData(..) => {
                    let address = P::frame_data_base_address(memory_offsets);
                    SectionResolution { address }
                }
                SectionSlot::InitFunc(..) => {
                    // The section will have been consumed and converted to an initialiser list.
                    // However, there might be relocations that reference the section. In
                    // particular, rustc generates symbols.o containing relocations that reference
                    // every symbol, including symbols that hold pointers to initialisation
                    // functions. These relocations aren't reachable GC roots, however if we don't
                    // GC, then we need avoid an error when we encounter those relocations. So we
                    // need to produce a resolution for the section. It doesn't really matter
                    // exactly what, so long as it's a resolution that the rest of the linker is
                    // happy with.
                    SectionResolution {
                        address: resources
                            .section_layouts
                            .get(output_section_id::FILE_HEADER)
                            .mem_offset,
                    }
                }
                SectionSlot::CompactUnwind(..) => SectionResolution::none(),
                _ => SectionResolution::none(),
            };
            section_resolutions.push(resolution);
        }

        for ((local_symbol_index, local_symbol), &flags) in self
            .object
            .enumerate_symbols()
            .zip(resources.per_symbol_flags.raw_range(symbol_id_range))
        {
            self.finalise_symbol(
                resources,
                flags.get(),
                local_symbol,
                local_symbol_index,
                &section_resolutions,
                memory_offsets,
                resolutions_out,
            )?;
        }

        P::finalise_object_layout(&self, memory_offsets);

        // If this object owns a ThunkBlock, assign addresses for the block's thunks and write
        // them directly into the shared output map.
        if self.owns_thunk_block
            && let Some(config) = P::file_thunk_config(self.object)
            && let Some(block) = resources.thunk_blocks.get(self.thunk_block_id.as_usize())
            && !block.symbols.is_empty()
        {
            let mut addresses = resources.thunk_block_addresses[self.thunk_block_id.as_usize()]
                .lock()
                .unwrap();

            let addr = memory_offsets.get_mut(config.primary_function_part_id);
            for &symbol_id in &block.symbols {
                addresses.insert(symbol_id, *addr);
                *addr += config.thunk_size;
            }
        }

        self.section_groups.release_gc_phase_resources();

        Ok(ObjectLayout {
            section_groups: self.section_groups,
            input: self.input,
            file_id: self.file_id,
            object: self.object,
            sections: self.sections,
            relocations: self.relocations,
            section_resolutions,
            symbol_id_range,
            section_id_range: self.section_id_range,
            sframe_ranges,
            section_relax_deltas: self.section_relax_deltas,
            thunk_block_id: self.thunk_block_id,
            owns_thunk_block: self.owns_thunk_block,
            erratum_sections: self.erratum_sections,
        })
    }

    fn finalise_symbol<'scope>(
        &self,
        resources: &FinaliseLayoutResources<'scope, 'data, P>,
        flags: ValueFlags,
        local_symbol: &P::SymtabEntry,
        local_symbol_index: object::SymbolIndex,
        section_resolutions: &[SectionResolution],
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut ResolutionWriter<P>,
    ) -> Result {
        let resolution = self.create_symbol_resolution(
            resources,
            flags,
            local_symbol,
            local_symbol_index,
            section_resolutions,
            memory_offsets,
        )?;

        resolutions_out.write(resolution)
    }

    fn create_symbol_resolution<'scope>(
        &self,
        resources: &FinaliseLayoutResources<'scope, 'data, P>,
        flags: ValueFlags,
        local_symbol: &P::SymtabEntry,
        local_symbol_index: object::SymbolIndex,
        section_resolutions: &[SectionResolution],
        memory_offsets: &mut OutputSectionPartMap<u64>,
    ) -> Result<Option<Resolution<P>>> {
        let symbol_id_range = self.symbol_id_range();
        let symbol_id = symbol_id_range.input_to_id(local_symbol_index);

        if !flags.has_resolution() || !resources.symbol_db.is_canonical(symbol_id) {
            return Ok(None);
        }

        let raw_value = match object_symbol_value::<P>(
            self.object,
            local_symbol,
            local_symbol_index,
            section_resolutions,
            &self.section_relax_deltas,
        )? {
            ObjectSymbolValue::Value(value) => value,
            ObjectSymbolValue::Common(_)
                if resources.symbol_db.args.should_output_partial_object() =>
            {
                // A COMMON symbol has no address.
                0
            }
            ObjectSymbolValue::Common(common) => {
                let common = resources.symbol_db.merged_common_symbol(symbol_id, common);
                let offset = memory_offsets.get_mut(common.part_id);
                let address = *offset;
                *offset += common.size;
                address
            }
            ObjectSymbolValue::UnloadedSection(section_index) => {
                if matches!(self.sections[section_index.0], SectionSlot::IcfFolded(_)) {
                    // Actual value is populated by resolve_icf_folded_layouts once all leaders
                    // have their final addresses.
                    0
                } else if let Some(value) = get_merged_string_output_address::<P>(
                    local_symbol_index,
                    0,
                    self.object,
                    &self.sections,
                    &resources.symbol_db.section_part_ids,
                    self.section_id_range,
                    resources.merged_strings,
                    resources.merged_string_start_addresses,
                    true,
                )? {
                    value
                } else {
                    // Mapping symbols cannot have relocations refer to them.
                    if resources.symbol_db.is_mapping_symbol(symbol_id) {
                        return Ok(None);
                    }
                    bail!(
                        "Symbol is in a section that we didn't load. \
                         Symbol: {} Section: {} Res: {flags}",
                        resources.symbol_debug(symbol_id),
                        section_debug::<P>(self.object, section_index),
                    );
                }
            }
        };

        let mut dynamic_symbol_index = None;
        if flags.is_dynamic() {
            // This is an undefined weak symbol. Emit it as a dynamic symbol so that it can be
            // overridden at runtime.
            let dyn_sym_index = P::take_dynsym_index(memory_offsets, resources.section_layouts)?;
            dynamic_symbol_index = Some(
                NonZeroU32::new(dyn_sym_index)
                    .context("Attempted to create dynamic symbol index 0")?,
            );
        }

        Ok(Some(P::create_resolution(
            flags,
            raw_value,
            dynamic_symbol_index,
            memory_offsets,
            resources.symbol_db.args,
            resources.symbol_db.output_kind,
            flags.is_linker_script_symbol(),
        )))
    }

    fn load_non_hidden_symbols<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        mode: ExportSymbolsMode,
        scope: &Scope<'scope>,
    ) -> Result {
        for (sym_index, sym) in self.object.enumerate_symbols() {
            let symbol_id = self.symbol_id_range().input_to_id(sym_index);

            if let Some(section_index) = self.object.symbol_section(sym, sym_index)?
                && matches!(self.sections[section_index.0], SectionSlot::Discard)
            {
                continue;
            }

            if !can_export_symbol(sym, symbol_id, resources, mode) {
                continue;
            }

            let old_flags = resources
                .per_symbol_flags
                .get_atomic(symbol_id)
                .fetch_or(ValueFlags::EXPORT_DYNAMIC);

            if !old_flags.has_resolution() {
                self.load_symbol::<A>(common, symbol_id, resources, queue, scope)?;
            }

            if !old_flags.needs_export_dynamic() {
                export_dynamic(common, symbol_id, resources.symbol_db)?;
            }
        }
        Ok(())
    }

    fn export_dynamic<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        symbol_id: SymbolId,
        resources: &'scope GraphResources<'data, 'scope, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        let sym_index = self.symbol_id_range.id_to_input(symbol_id);
        let sym = self.object.symbol(sym_index)?;

        if let Some(section_index) = self.object.symbol_section(sym, sym_index)?
            && matches!(self.sections[section_index.0], SectionSlot::Discard)
        {
            return Ok(());
        }

        // Shared objects that we're linking against sometimes define symbols that are also defined
        // in regular object. When that happens, if we resolve the symbol to the definition from the
        // regular object, then the shared object might send us a request to export the definition
        // provided by the regular object. This isn't always possible, since the symbol might be
        // hidden or excluded by a restrictive export list.
        if !can_export_symbol(sym, symbol_id, resources, ExportSymbolsMode::All) {
            return Ok(());
        }

        let old_flags = resources
            .per_symbol_flags
            .get_atomic(symbol_id)
            .fetch_or(ValueFlags::EXPORT_DYNAMIC);

        if !old_flags.has_resolution() {
            self.load_symbol::<A>(common, symbol_id, resources, queue, scope)?;
        }

        if !old_flags.needs_export_dynamic() {
            export_dynamic(common, symbol_id, resources.symbol_db)?;
        }

        Ok(())
    }

    pub(crate) fn relocations(&self, index: SectionIndex) -> Result<P::RelocationList<'data>> {
        self.object.relocations(index, &self.relocations)
    }

    pub(crate) fn section_part_id(
        &self,
        section_index: SectionIndex,
        global_part_ids: &[PartId],
    ) -> PartId {
        global_part_ids[self.section_id_range.start().as_usize() + section_index.0]
    }
}

pub(crate) struct SymbolCopyInfo<'data> {
    pub(crate) name: &'data [u8],
}

impl<'data> SymbolCopyInfo<'data> {
    /// The primary purpose of this function is to determine whether a symbol should be copied into
    /// the symtab. In the process, we also return the name of the symbol, to avoid needing to read
    /// it again.
    #[inline(always)]
    pub(crate) fn new<P: Platform>(
        object: &P::File<'data>,
        sym_index: object::SymbolIndex,
        sym: &P::SymtabEntry,
        symbol_id: SymbolId,
        symbol_db: &SymbolDb<'data, P>,
        symbol_state: ValueFlags,
        sections: &[SectionSlot],
    ) -> Option<SymbolCopyInfo<'data>> {
        let must_keep = symbol_state.contains(ValueFlags::GROUP_SIGNATURE)
            || (symbol_db.args.should_output_partial_object() && symbol_state.has_resolution())
            || symbol_db.args.emit_relocs();

        if symbol_db.incremental && sym.is_file_symbol() {
            return None;
        }

        if !must_keep && symbol_db.args.discard_all() && sym.is_local() {
            return None;
        }

        if !symbol_db.is_canonical(symbol_id) || sym.is_undefined() {
            return None;
        }

        if let Ok(Some(section)) = object.symbol_section(sym, sym_index)
            && !sections[section.0].is_loaded()
        {
            // Symbol is in a discarded section.
            return None;
        }

        // An unreferenced COMMON symbol is only kept by a partial link that doesn't GC.
        if sym.as_common().is_some()
            && !symbol_state.has_resolution()
            && (!symbol_db.args.should_output_partial_object()
                || symbol_db.args.should_gc_sections())
        {
            return None;
        }

        // Reading the symbol name is slightly expensive, so we want to do that after all the other
        // checks. That's also the reason why we return the symbol name, so that the caller, if it
        // needs the name, doesn't have a go and read it again.
        let name = object.symbol_name(sym).ok()?;
        if name.is_empty()
            || (!must_keep && !symbol_db.args.discard_none() && sym.is_default_strippable(name))
        {
            return None;
        }

        if !symbol_state.contains(ValueFlags::GROUP_SIGNATURE)
            && symbol_db.should_strip_symbol_named(name)
        {
            return None;
        }

        Some(SymbolCopyInfo { name })
    }

    #[inline(always)]
    pub(crate) fn for_undefined<P: Platform>(
        object: &P::File<'data>,
        sym_index: object::SymbolIndex,
        sym: &P::SymtabEntry,
        symbol_id: SymbolId,
        symbol_db: &SymbolDb<'data, P>,
        section_groups: &crate::comdat::ObjectSectionGroups,
    ) -> Option<Self> {
        if !symbol_db.is_canonical(symbol_id) {
            return None;
        }

        let is_discarded_definition = !sym.is_local()
            && object
                .symbol_section(sym, sym_index)
                .ok()
                .flatten()
                .is_some_and(|section| section_groups.is_discarded(section));
        if !sym.is_undefined() && !is_discarded_definition {
            return None;
        }

        let name = object.symbol_name(sym).ok()?;
        if name.is_empty() {
            return None;
        }

        Some(Self { name })
    }
}

fn can_export_symbol<P: Platform>(
    sym: &P::SymtabEntry,
    symbol_id: SymbolId,
    resources: &GraphResources<P>,
    mode: ExportSymbolsMode,
) -> bool {
    if sym.is_undefined() || sym.is_local() {
        return false;
    }

    let flags = resources.local_flags_for_symbol(symbol_id);

    can_export_global_def(
        resources.symbol_db,
        sym.visibility(),
        symbol_id,
        flags,
        mode,
    )
}

/// Whether `raw_name` is selected by an export list or `--dynamic-list`.
pub(crate) fn export_list_matches_symbol<P: Platform>(
    export_list: &ExportList<'_>,
    raw_name: &[u8],
) -> bool {
    let parsed = P::parse_raw_symbol_name(raw_name);
    if parsed.is_default()
        && parsed.version_name().is_some()
        && export_list.contains_exact(&UnversionedSymbolName::prehashed(parsed.name()))
    {
        return true;
    }
    export_list.contains(&UnversionedSymbolName::prehashed(raw_name))
}

pub(crate) fn can_export_global_def<P: Platform>(
    symbol_db: &SymbolDb<P>,
    visibility: Visibility,
    symbol_id: SymbolId,
    flags: ValueFlags,
    mode: ExportSymbolsMode,
) -> bool {
    if visibility == Visibility::Hidden {
        return false;
    }

    if !symbol_db.is_canonical(symbol_id) {
        return false;
    }

    if flags.is_downgraded_to_local() {
        return false;
    }

    // Restrictive lists apply to every export request, including those using `All`.
    if (mode == ExportSymbolsMode::MatchingExportList || symbol_db.has_restrictive_export_list())
        && let Some(export_list) = &symbol_db.export_list
        && let Ok(symbol_name) = symbol_db.symbol_name(symbol_id)
        && !export_list_matches_symbol::<P>(export_list, symbol_name.bytes())
    {
        return false;
    }

    true
}

pub(crate) struct ResolutionWriter<'writer, 'out, P: Platform> {
    resolutions_out: &'writer mut sharded_vec_writer::Shard<'out, Option<Resolution<P>>>,
}

impl<P: Platform> ResolutionWriter<'_, '_, P> {
    pub(crate) fn write(&mut self, res: Option<Resolution<P>>) -> Result {
        self.resolutions_out.try_push(res)?;
        Ok(())
    }
}

impl<'data, P: Platform> StubLibraryLayoutState<'data, P> {
    fn new(stub: &resolution::ResolvedStubLibrary<'data>, args: &P::Args) -> Self {
        Self {
            input: stub.input,
            file_id: stub.file_id,
            symbol_id_range: stub.symbol_id_range,
            format_specific: P::new_stub_library_layout_state_ext(stub, args),
        }
    }

    fn finalise_layout(
        self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut ResolutionWriter<P>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result<FileLayout<'data, P>> {
        Ok(
            match P::finalise_layout_stub(self, memory_offsets, resources, resolutions_out)? {
                Some(format_specific) => {
                    FileLayout::StubLibrary(StubLibraryLayout { format_specific })
                }
                None => FileLayout::NotLoaded,
            },
        )
    }
}

pub(crate) fn default_create_resolutions<'data, P: Platform>(
    memory_offsets: &mut OutputSectionPartMap<u64>,
    resolutions_out: &mut ResolutionWriter<'_, '_, P>,
    resources: &FinaliseLayoutResources<'_, 'data, P>,
    symbol_id_range: SymbolIdRange,
) -> Result {
    for symbol_id in symbol_id_range {
        let flags: ValueFlags = resources
            .symbol_db
            .flags_for_symbol(resources.per_symbol_flags, symbol_id);
        if flags.has_resolution() && resources.symbol_db.is_canonical(symbol_id) {
            resolutions_out.write(Some(P::create_resolution(
                flags,
                0,
                None,
                memory_offsets,
                resources.symbol_db.args,
                resources.symbol_db.output_kind,
                false,
            )))?;
        } else {
            resolutions_out.write(None)?;
        }
    }

    Ok(())
}

impl<'data, P: Platform> resolution::ResolvedFile<'data, P> {
    fn create_layout_state(self, args: &P::Args) -> FileLayoutState<'data, P> {
        match self {
            resolution::ResolvedFile::Object(s) => new_object_layout_state(s),
            resolution::ResolvedFile::Dynamic(s) => new_dynamic_object_layout_state(&s, args),
            resolution::ResolvedFile::StubLibrary(s) => {
                FileLayoutState::StubLibrary(StubLibraryLayoutState::new(&s, args))
            }
            resolution::ResolvedFile::Prelude(s) => {
                FileLayoutState::Prelude(PreludeLayoutState::new(s, args))
            }
            resolution::ResolvedFile::NotLoaded(s) => FileLayoutState::NotLoaded(s),
            resolution::ResolvedFile::LinkerScript(s) => {
                FileLayoutState::LinkerScript(LinkerScriptLayoutState::new(s))
            }
            resolution::ResolvedFile::SyntheticSymbols(s) => {
                FileLayoutState::SyntheticSymbols(SyntheticSymbolsLayoutState::new(s))
            }
            resolution::ResolvedFile::LtoInput(s) => FileLayoutState::NotLoaded(NotLoaded {
                symbol_id_range: s.symbol_id_range,
                section_id_range: s.section_id_range,
            }),
        }
    }
}

impl<P: Platform> Resolution<P> {
    pub(crate) fn new(raw_value: u64, flags: ValueFlags) -> Self {
        Self {
            raw_value,
            dynamic_symbol_index: None,
            flags,
            format_specific: Default::default(),
        }
    }

    pub(crate) fn flags(self) -> ValueFlags {
        self.flags
    }

    pub(crate) fn value(self) -> u64 {
        self.raw_value
    }

    pub(crate) fn address(&self) -> Result<u64> {
        if !self.flags.has_link_time_address() {
            bail!("Expected address, found {}", self.flags);
        }
        Ok(self.raw_value)
    }

    pub(crate) fn value_for_symbol_table(&self) -> u64 {
        self.raw_value
    }

    pub(crate) fn is_absolute(&self) -> bool {
        self.flags.is_absolute()
    }

    pub(crate) fn dynamic_symbol_index(&self) -> Result<u32> {
        Ok(self
            .dynamic_symbol_index
            .context("Missing dynamic_symbol_index")?
            .get())
    }
}

/// Maximum number of relaxation scan iterations. In practice convergence
/// happens in 2–3 passes.
const MAX_RELAXATION_ITERATIONS: usize = 5;

/// Sentinel value stored in `SymbolOutputInfos::addresses` for symbols whose output address is
/// unknown.
const SYMBOL_ADDRESS_UNRESOLVED: u64 = u64::MAX;

#[derive(Debug, Clone, Copy)]
pub(crate) struct InputSectionPosition {
    part_id: PartId,
    address: u64,
}

/// Input-section positions in the coordinate system supplied by the initial part offsets.
/// Zero initial offsets produce part-relative positions, while final part offsets produce output
/// addresses.
pub(crate) type InputSectionPositions = Vec<Vec<Vec<Option<InputSectionPosition>>>>;

/// Stores precomputed output-address information for every symbol.
struct SymbolOutputInfos {
    addresses: Vec<u64>,
}

impl SymbolOutputInfos {
    fn resolve(
        &self,
        symbol_id: SymbolId,
        per_symbol_flags: &PerSymbolFlags,
    ) -> Option<RelaxSymbolInfo> {
        let addr = *self.addresses.get(symbol_id.as_usize())?;
        if addr == SYMBOL_ADDRESS_UNRESOLVED {
            return None;
        }
        let flags = per_symbol_flags.flags_for_symbol(symbol_id);
        Some(RelaxSymbolInfo {
            output_address: addr,
            is_interposable: flags.is_interposable(),
            is_ifunc: flags.is_ifunc(),
        })
    }
}

fn compute_object_section_positions<'data, P: Platform>(
    obj: &ObjectLayoutState<'data, P>,
    offsets: &mut OutputSectionPartMap<u64>,
    symbol_db: &SymbolDb<'data, P>,
    output_sections: &OutputSections<P>,
) -> Vec<Option<InputSectionPosition>> {
    let mut positions = vec![None; obj.sections.len()];
    for (sec_idx, slot) in obj
        .sections
        .iter()
        .enumerate()
        .map(|(idx, slot)| (object::SectionIndex(idx), slot))
    {
        match slot {
            SectionSlot::Loaded(sec) => {
                let part_id = obj.section_part_id(sec_idx, &symbol_db.section_part_ids);
                positions[sec_idx.0] = Some(InputSectionPosition {
                    part_id,
                    address: offsets.get(part_id),
                });
                *offsets.get_mut(part_id) += sec.capacity(part_id, output_sections);
            }
            SectionSlot::LoadedDebugInfo(sec) => {
                // Advance offsets so subsequent sections are placed correctly, but we don't need
                // the address for relaxation.
                let part_id = obj.section_part_id(sec_idx, &symbol_db.section_part_ids);
                *offsets.get_mut(part_id) += sec.capacity(part_id, output_sections);
            }
            _ => {}
        }
    }

    P::compute_object_addresses(obj, offsets);

    positions
}

pub(crate) fn compute_input_section_positions<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    mem_offsets: OutputSectionPartMap<u64>,
    symbol_db: &SymbolDb<'data, P>,
    output_sections: &OutputSections<P>,
) -> InputSectionPositions {
    let starting_offsets = compute_start_offsets_by_group(group_states, mem_offsets);

    group_states
        .par_iter()
        .enumerate()
        .map(|(group_idx, group)| {
            let mut offsets = starting_offsets[group_idx].clone();

            group
                .files
                .iter()
                .map(|file| match file {
                    FileLayoutState::Object(obj) => compute_object_section_positions(
                        obj,
                        &mut offsets,
                        symbol_db,
                        output_sections,
                    ),
                    _ => vec![],
                })
                .collect()
        })
        .collect()
}

/// Compute the output address of every loaded input section and every symbol.
fn compute_section_and_symbol_addresses<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    section_part_layouts: &OutputSectionPartMap<OutputRecordLayout>,
    symbol_db: &SymbolDb<'data, P>,
    output_sections: &OutputSections<'data, P>,
    address_buf: &mut Vec<u64>,
) -> (InputSectionPositions, SymbolOutputInfos) {
    verbose_timing_phase!("Compute section and symbol addresses");
    let mem_offsets: OutputSectionPartMap<u64> = starting_memory_offsets(section_part_layouts);
    let section_positions =
        compute_input_section_positions(group_states, mem_offsets, symbol_db, output_sections);

    let mut addresses = std::mem::take(address_buf);
    addresses.clear();
    addresses.resize(symbol_db.num_symbols(), SYMBOL_ADDRESS_UNRESOLVED);

    let shards = split_symbol_addresses_by_group(&mut addresses, symbol_db, group_states.len());
    group_states
        .par_iter()
        .zip(shards.into_par_iter())
        .for_each(|(group, (range_start, shard))| {
            verbose_timing_phase!("Compute addresses for group");
            for file in &group.files {
                let FileLayoutState::Object(obj) = file else {
                    continue;
                };
                for sym_offset in 0..obj.symbol_id_range.len() {
                    let sym_id = obj
                        .symbol_id_range
                        .input_to_id(object::SymbolIndex(sym_offset));
                    if symbol_db.definition(sym_id) == sym_id
                        && let Some(addr) = canonical_symbol_output_address(
                            group_states,
                            obj,
                            sym_id,
                            &section_positions,
                        )
                    {
                        shard[sym_id.as_usize() - range_start] = addr;
                    }
                }
            }
        });

    (section_positions, SymbolOutputInfos { addresses })
}

/// Returns the position of the section that contains the code of a symbol, if it has one, and the
/// output offset of the symbol in that section.
fn symbol_output_position<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    obj: &ObjectLayoutState<'data, P>,
    symbol: &P::SymtabEntry,
    section_index: object::SectionIndex,
    section_positions: &InputSectionPositions,
) -> Result<(Option<InputSectionPosition>, u64)> {
    let input_offset = obj.object.symbol_offset_in_section(symbol, section_index)?;
    let (obj, section_index) = section_after_folding(group_states, obj, section_index);
    let position = section_positions[obj.file_id.group()][obj.file_id.file()][section_index.0];
    let output_offset =
        opt_input_to_output(obj.section_relax_deltas.get(section_index.0), input_offset);
    Ok((position, output_offset))
}

fn canonical_symbol_output_address<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    obj: &ObjectLayoutState<'data, P>,
    canonical_id: SymbolId,
    section_positions: &InputSectionPositions,
) -> Option<u64> {
    let local = canonical_id.to_input(obj.symbol_id_range);
    let sym = obj.object.symbol(local).ok()?;
    match obj.object.symbol_section(sym, local) {
        Ok(Some(section)) => {
            let (position, output_offset) =
                symbol_output_position(group_states, obj, sym, section, section_positions).ok()?;
            Some(position?.address + output_offset)
        }
        Ok(None) if sym.is_absolute() => Some(sym.value()),
        _ => None,
    }
}

fn collect_needed_relaxation_symbols<A: Arch>(
    group_states: &[GroupState<A::Platform>],
    rescan: &RescanSections,
    symbol_db: &SymbolDb<A::Platform>,
) -> Vec<Vec<SymbolId>> {
    let referenced: Vec<SymbolId> = group_states
        .par_iter()
        .enumerate()
        .flat_map(|(group_idx, group)| {
            let mut ids = Vec::new();
            for (file_idx, file) in group.files.iter().enumerate() {
                let FileLayoutState::Object(obj) = file else {
                    continue;
                };
                let Some(sections) = rescan.get(group_idx).and_then(|files| files.get(file_idx))
                else {
                    continue;
                };
                for &sec_idx in sections {
                    let Ok(relocs) = obj
                        .object
                        .relocations(SectionIndex(sec_idx), &obj.relocations)
                    else {
                        continue;
                    };
                    for sym_idx in A::collect_relaxation_referenced_symbols(
                        relocs,
                        obj.section_relax_deltas.get(sec_idx),
                    ) {
                        let local_id = obj.symbol_id_range.input_to_id(sym_idx);
                        ids.push(symbol_db.definition(local_id));
                    }
                }
            }
            ids
        })
        .collect();

    // Bucket by the defining group so each shard is written only by its owner.
    let mut by_group = vec![Vec::new(); group_states.len()];
    for id in referenced {
        let group_idx = symbol_db.file_id_for_symbol(id).group();
        if let Some(bucket) = by_group.get_mut(group_idx) {
            bucket.push(id);
        }
    }
    by_group
}

fn compute_selected_symbol_addresses<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    section_part_layouts: &OutputSectionPartMap<OutputRecordLayout>,
    symbol_db: &SymbolDb<'data, P>,
    output_sections: &OutputSections<'data, P>,
    address_buf: &mut Vec<u64>,
    needed_by_group: &[Vec<SymbolId>],
) -> (InputSectionPositions, SymbolOutputInfos) {
    verbose_timing_phase!("Compute section and symbol addresses");
    let mem_offsets: OutputSectionPartMap<u64> = starting_memory_offsets(section_part_layouts);
    let section_positions =
        compute_input_section_positions(group_states, mem_offsets, symbol_db, output_sections);

    let mut addresses = std::mem::take(address_buf);
    addresses.clear();
    addresses.resize(symbol_db.num_symbols(), SYMBOL_ADDRESS_UNRESOLVED);

    let shards = split_symbol_addresses_by_group(&mut addresses, symbol_db, group_states.len());
    group_states
        .par_iter()
        .zip(shards.into_par_iter())
        .zip(needed_by_group.par_iter())
        .for_each(|((group, (range_start, shard)), needed)| {
            verbose_timing_phase!("Compute addresses for group");
            for &sym_id in needed {
                let file_id = symbol_db.file_id_for_symbol(sym_id);
                let Some(FileLayoutState::Object(obj)) = group.files.get(file_id.file()) else {
                    continue;
                };
                if let Some(addr) =
                    canonical_symbol_output_address(group_states, obj, sym_id, &section_positions)
                {
                    debug_assert!(sym_id.as_usize() >= range_start);
                    let idx = sym_id.as_usize() - range_start;
                    shard[idx] = addr;
                }
            }
        });

    (section_positions, SymbolOutputInfos { addresses })
}

fn group_symbol_id_range<P: Platform>(
    group_idx: usize,
    symbol_db: &SymbolDb<P>,
) -> std::ops::Range<usize> {
    symbol_db.groups.get(group_idx).map_or(0..0, |group| {
        let range = group.symbol_id_range();
        let start = range.start().as_usize();
        start..start + range.len()
    })
}

fn split_symbol_addresses_by_group<'a, P: Platform>(
    addresses: &'a mut [u64],
    symbol_db: &SymbolDb<P>,
    num_groups: usize,
) -> Vec<(usize, &'a mut [u64])> {
    let ranges: Vec<std::ops::Range<usize>> = (0..num_groups)
        .map(|i| group_symbol_id_range(i, symbol_db))
        .collect();
    split_ordered_symbol_ranges(addresses, &ranges)
}

/// Splits `addresses` according to disjoint, increasing `ranges`. Empty ranges get an empty shard
/// and do not consume the slice.
fn split_ordered_symbol_ranges<'a>(
    mut rest: &'a mut [u64],
    ranges: &[std::ops::Range<usize>],
) -> Vec<(usize, &'a mut [u64])> {
    debug_assert!(
        ranges
            .iter()
            .filter(|range| !range.is_empty())
            .collect::<Vec<_>>()
            .windows(2)
            .all(|window| window[0].end <= window[1].start),
        "group symbol ranges must be disjoint and ordered"
    );

    let mut cursor = 0;
    let mut shards = Vec::with_capacity(ranges.len());
    for range in ranges {
        if range.is_empty() {
            shards.push((0, &mut [][..]));
            continue;
        }
        debug_assert!(
            range.start >= cursor,
            "group symbol ranges must be in increasing order"
        );
        let (_gap, after_gap) = rest.split_at_mut(range.start - cursor);
        let (shard, after) = after_gap.split_at_mut(range.len());
        shards.push((range.start, shard));
        rest = after;
        cursor = range.end;
    }
    shards
}

pub(crate) fn resolve_early_object_symbol<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    canonical_id: SymbolId,
    obj: &ObjectLayoutState<'data, P>,
    section_positions: &InputSectionPositions,
    symbol_db: &SymbolDb<'data, P>,
) -> Result<SymbolValue> {
    let local_index = canonical_id.to_input(obj.symbol_id_range);
    let symbol = obj.object.symbol(local_index)?;
    let Some(section_index) = obj.object.symbol_section(symbol, local_index)? else {
        if symbol.is_absolute() {
            return Ok(SymbolValue::Absolute(symbol.value()));
        }
        bail!(
            "cannot resolve address of symbol '{}'",
            symbol_db.symbol_name_for_display(canonical_id)
        );
    };

    let (section_position, output_offset) =
        symbol_output_position(group_states, obj, symbol, section_index, section_positions)?;

    let Some(section_position) = section_position else {
        if matches!(
            obj.sections.get(section_index.0),
            Some(SectionSlot::Sorted(_))
        ) {
            bail!(
                "Early evaluation of sorted section {} is not supported",
                obj.object.section_display_name(section_index)
            );
        }
        bail!(
            "cannot resolve address of symbol '{}' because its section does not have an early layout",
            symbol_db.symbol_name_for_display(canonical_id)
        );
    };

    Ok(SymbolValue::PartRelative {
        part_id: section_position.part_id,
        offset: section_position.address + output_offset,
    })
}

/// Per-file list of section indices to rescan on subsequent relaxation iterations. Indexed as
/// `[group_idx][file_idx]`.  Files that are not objects get an empty entry.
type RescanSections = Vec<Vec<SmallVec<[usize; 16]>>>;

/// Like `RescanSections` but each entry also carries the minimum margin (in bytes) among the
/// section's unrelaxed candidates.  This is returned by `relaxation_scan_pass` and then filtered
/// by `total_deleted` to produce a `RescanSections` for the next iteration.
type RescanCandidates = Vec<Vec<SmallVec<[(usize, u64); 16]>>>;

/// Run one pass of the relaxation scan across all groups/objects.  Returns the total number of
/// bytes newly deleted in this pass together with the set of sections that should be rescanned on
/// the next iteration.
fn relaxation_scan_pass<'data, A: Arch>(
    group_states: &mut [GroupState<'data, A::Platform>],
    section_part_layouts: &OutputSectionPartMap<OutputRecordLayout>,
    symbol_db: &SymbolDb<'data, A::Platform>,
    per_symbol_flags: &PerSymbolFlags,
    section_part_sizes: &mut OutputSectionPartMap<u64>,
    prev_rescan: Option<&RescanSections>,
    output_sections: &OutputSections<'data, A::Platform>,
    address_buf: &mut Vec<u64>,
) -> Result<(u64, RescanCandidates)> {
    verbose_timing_phase!("Relaxation scan pass");

    let (section_addresses, symbol_infos) = if let Some(rescan) = prev_rescan {
        let needed = collect_needed_relaxation_symbols::<A>(group_states, rescan, symbol_db);
        compute_selected_symbol_addresses(
            group_states,
            section_part_layouts,
            symbol_db,
            output_sections,
            address_buf,
            &needed,
        )
    } else {
        compute_section_and_symbol_addresses(
            group_states,
            section_part_layouts,
            symbol_db,
            output_sections,
            address_buf,
        )
    };

    // Scan each group.
    #[expect(clippy::type_complexity)]
    let group_results: Vec<(OutputSectionPartMap<u64>, Vec<SmallVec<[(usize, u64); 16]>>)> =
        group_states
            .par_iter_mut()
            .enumerate()
            .map(|(group_idx, group)| {
                verbose_timing_phase!("Relaxation scan for group");
                let mut reductions = section_part_sizes.new_empty_like();
                let mut file_rescans: Vec<SmallVec<[(usize, u64); 16]>> =
                    Vec::with_capacity(group.files.len());

                for (file_idx, file) in group.files.iter_mut().enumerate() {
                    let FileLayoutState::Object(obj) = file else {
                        file_rescans.push(SmallVec::new());
                        continue;
                    };

                    let file_section_addrs = &section_addresses[group_idx][file_idx];

                    let sections_to_scan: SmallVec<[usize; 16]> = match prev_rescan {
                        Some(rescan) => rescan[group_idx][file_idx].clone(),
                        None => obj
                            .sections
                            .iter()
                            .enumerate()
                            .filter_map(|(i, slot)| {
                                if let SectionSlot::Loaded(_) = slot
                                    && let Ok(header) = obj.object.section(SectionIndex(i))
                                    && header.is_executable()
                                {
                                    Some(i)
                                } else {
                                    None
                                }
                            })
                            .collect(),
                    };

                    let mut next_rescan: SmallVec<[(usize, u64); 16]> = SmallVec::new();

                    for sec_idx in &sections_to_scan {
                        let sec_idx = *sec_idx;
                        let section_index = SectionIndex(sec_idx);
                        let Ok(relocs) = obj.object.relocations(section_index, &obj.relocations)
                        else {
                            continue;
                        };

                        let Some(sec_output_addr) = file_section_addrs
                            .get(sec_idx)
                            .copied()
                            .flatten()
                            .map(|section| section.address)
                        else {
                            continue;
                        };

                        let existing_deltas = obj.section_relax_deltas.get(sec_idx);

                        // Symbol resolver: look up the canonical definition's output
                        // address via the precomputed table.
                        let mut resolve_symbol =
                            |sym_idx: object::SymbolIndex| -> Option<RelaxSymbolInfo> {
                                let local_id = obj.symbol_id_range.input_to_id(sym_idx);
                                let def_id = symbol_db.definition(local_id);
                                symbol_infos.resolve(def_id, per_symbol_flags)
                            };

                        let Ok(section_header) = obj.object.section(section_index) else {
                            continue;
                        };
                        let Ok(section_bytes) = obj.object.raw_section_data(section_header) else {
                            continue;
                        };

                        let (raw_deltas, min_margin) = A::collect_relaxation_deltas(
                            obj.object,
                            sec_output_addr,
                            section_bytes,
                            relocs,
                            existing_deltas,
                            &mut resolve_symbol,
                            symbol_db.args.emit_relocs(),
                        );

                        if let Some(margin) = min_margin {
                            next_rescan.push((sec_idx, margin));
                        }

                        if raw_deltas.is_empty() {
                            continue;
                        }

                        let new_total_deleted: u64 =
                            raw_deltas.iter().map(|(_, b)| u64::from(*b)).sum();

                        if let Some(existing) = obj.section_relax_deltas.get_mut(sec_idx) {
                            existing.merge_additional(raw_deltas);
                        } else {
                            obj.section_relax_deltas
                                .insert_sorted(sec_idx, SectionRelaxDeltas::new(raw_deltas));
                        }

                        // Check before shrinking the section, whose size could otherwise underflow.
                        if let Some(bad) = obj
                            .section_relax_deltas
                            .get(sec_idx)
                            .and_then(|d| d.find_invalid(section_bytes.len() as u64))
                        {
                            bail!(
                                "Invalid relaxation relocations in section `{}` of {}: deleting \
                                 {} bytes at offset {:#x} would overlap another deletion or pass \
                                 the end of the section",
                                obj.object.section_display_name(section_index),
                                obj.input,
                                bad.bytes_deleted,
                                bad.input_offset,
                            );
                        }

                        if let SectionSlot::Loaded(sec) = &mut obj.sections[sec_idx] {
                            let part_id = symbol_db.section_part_ids
                                [obj.section_id_range.start().as_usize() + sec_idx];
                            let old_capacity = sec.capacity(part_id, output_sections);
                            sec.size -= new_total_deleted;
                            let new_capacity = sec.capacity(part_id, output_sections);
                            debug_assert!(old_capacity >= new_capacity);
                            let capacity_reduction = old_capacity - new_capacity;
                            if capacity_reduction > 0 {
                                group
                                    .common
                                    .mem_sizes
                                    .decrement(part_id, capacity_reduction);
                                *reductions.get_mut(part_id) += capacity_reduction;
                            }
                        }
                    }

                    file_rescans.push(next_rescan);
                }

                Ok((reductions, file_rescans))
            })
            .collect::<Result<Vec<_>>>()?;

    let mut total_deleted = 0u64;
    let mut next_rescan_candidates: RescanCandidates = Vec::with_capacity(group_results.len());
    for (reduction, file_rescans) in group_results {
        for (part_id, &amount) in reduction.iter() {
            if amount > 0 {
                section_part_sizes.decrement(part_id, amount);
                total_deleted += amount;
            }
        }
        next_rescan_candidates.push(file_rescans);
    }

    // Give the allocation back so the next relaxation pass can reuse it.
    *address_buf = symbol_infos.addresses;

    Ok((total_deleted, next_rescan_candidates))
}

fn perform_iterative_relaxation<'data, A: Arch>(
    group_states: &mut [GroupState<'data, A::Platform>],
    section_part_sizes: &mut OutputSectionPartMap<u64>,
    computed: &mut ComputedSectionLayouts,
    output_sections: &OutputSections<'data, A::Platform>,
    program_segments: &ProgramSegments<<A::Platform as Platform>::ProgramSegmentDef>,
    output_order: &OutputOrder<'data>,
    symbol_db: &SymbolDb<'data, A::Platform>,
    per_symbol_flags: &PerSymbolFlags,
    memory_regions: &HashMap<&[u8], MemoryRegion>,
    sizeof_headers: u64,
) -> Result {
    verbose_timing_phase!("Iterative relaxation");

    let mut rescan_sections: Option<RescanSections> = None;
    let mut address_buf = Vec::new();

    for _iteration in 0..MAX_RELAXATION_ITERATIONS {
        if let Some(ref rescan) = rescan_sections
            && rescan
                .iter()
                .all(|files| files.iter().all(|secs| secs.is_empty()))
        {
            break;
        }

        let (deleted, next_candidates) = relaxation_scan_pass::<A>(
            group_states,
            &computed.part_layouts,
            symbol_db,
            per_symbol_flags,
            section_part_sizes,
            rescan_sections.as_ref(),
            output_sections,
            &mut address_buf,
        )?;

        if deleted == 0 {
            break;
        }

        // Filter the rescan candidates: only keep sections whose closest
        // unrelaxed candidate is within `deleted` bytes of the relaxation
        // boundary.  Candidates further away cannot possibly succeed because
        // addresses shift by at most `deleted` bytes per iteration.
        rescan_sections = Some(
            next_candidates
                .into_iter()
                .map(|files| {
                    files
                        .into_iter()
                        .map(|secs| {
                            secs.into_iter()
                                .filter(|&(_, margin)| margin <= deleted)
                                .map(|(idx, _)| idx)
                                .collect()
                        })
                        .collect()
                })
                .collect(),
        );

        *computed = compute_layout_sections::<A::Platform>(
            group_states,
            section_part_sizes,
            output_sections,
            program_segments,
            output_order,
            symbol_db,
            memory_regions,
            sizeof_headers,
        )?;
    }
    Ok(())
}

struct ComputedSectionLayouts {
    part_layouts: OutputSectionPartMap<OutputRecordLayout>,
    section_layouts: OutputSectionMap<OutputRecordLayout>,
    resolved_location_counters: Vec<ResolvedLocationCounter>,
    should_load_headers: bool,
}

fn compute_layout_sections<'data, P: Platform>(
    group_states: &[GroupState<'data, P>],
    sizes: &OutputSectionPartMap<u64>,
    output_sections: &OutputSections<'data, P>,
    program_segments: &ProgramSegments<P::ProgramSegmentDef>,
    output_order: &OutputOrder<'data>,
    symbol_db: &SymbolDb<'data, P>,
    memory_regions: &HashMap<&[u8], MemoryRegion>,
    sizeof_headers: u64,
) -> Result<ComputedSectionLayouts> {
    let args = symbol_db.args;
    let segment_alignments = compute_segment_alignments::<P>(
        sizes,
        program_segments,
        output_order,
        args,
        output_sections,
    );
    let tls_alignment = output_sections
        .ids_with_info()
        .filter(|(_, info)| info.section_attributes.is_tls())
        .map(|(section_id, _)| {
            sizes.max_alignment(section_id.part_id_range::<P>(), output_sections)
        })
        .max()
        .unwrap_or(alignment::MIN);

    verbose_timing_phase!("Layout sections");

    let mut section_layouts = OutputSectionMap::with_size(output_sections.num_sections());
    let section_positions = OnceCell::new();

    let expression_eval =
        |expr: &Expression<'data>,
         loc: &SymbolLoc,
         memory_regions: &HashMap<&[u8], MemoryRegion>,
         section_layouts: &OutputSectionMap<OutputRecordLayout>,
         resolved_lc: &[ResolvedLocationCounter],
         laid_out_mem_offsets: &OutputSectionPartMap<Option<u64>>| {
            let mut visited_nodes = HashSet::new();
            evaluate_early_expression(
                expr,
                loc,
                memory_regions,
                section_layouts,
                resolved_lc,
                laid_out_mem_offsets,
                group_states,
                sizes,
                output_sections,
                symbol_db,
                sizeof_headers,
                &section_positions,
                &mut visited_nodes,
            )
            .map(|evaluated| evaluated.value)
        };

    // Memory offsets of the output-section parts that have been laid out so far. Used to resolve
    // object symbols referenced from location-counter expressions.
    let mut laid_out_mem_offsets = output_sections.new_part_map::<Option<u64>>();
    let mut file_offset = 0;
    let mut base_address = expression_eval(
        &output_sections.base_address,
        &SymbolLoc::None,
        memory_regions,
        &section_layouts,
        &[],
        &laid_out_mem_offsets,
    )?;
    let has_custom_base_address = output_sections.has_custom_base_address()
        || (output_order.custom_phdrs_include_headers()
            && output_order
                .first_section_address_expr(output_sections)
                .is_some());
    if output_order.custom_phdrs_include_headers()
        && !output_sections.has_custom_base_address()
        && let Some(first_expr) = output_order.first_section_address_expr(output_sections)
    {
        base_address = expression_eval(
            first_expr,
            &SymbolLoc::None,
            memory_regions,
            &section_layouts,
            &[],
            &laid_out_mem_offsets,
        )?;
    }
    let alignment = args.loadable_segment_alignment().value();
    let custom_layout_without_phdrs =
        output_order.has_custom_layout() && !output_order.has_custom_phdrs();

    if output_order.custom_phdrs_include_headers()
        && has_custom_base_address
        && base_address < sizeof_headers
    {
        bail!(
            "base address ({base_address:#x}) is less than the size of headers ({sizeof_headers:#x})"
        );
    }
    let mut mem_offset = if custom_layout_without_phdrs && has_custom_base_address {
        0
    } else {
        base_address
    };
    let header_start_mem_offset = if !custom_layout_without_phdrs
        && (output_order.custom_phdrs_include_headers() || has_custom_base_address)
    {
        let offset_in_page = mem_offset % alignment;
        if offset_in_page >= sizeof_headers {
            mem_offset -= offset_in_page;
        } else {
            let pages_needed = (sizeof_headers - offset_in_page).div_ceil(alignment) * alignment;
            if let Some(adjusted) = mem_offset.checked_sub(offset_in_page + pages_needed) {
                mem_offset = adjusted;
            }
        }
        Some(mem_offset)
    } else {
        None
    };
    let mut headers_segment_active = custom_layout_without_phdrs;
    let mut min_alloc_vaddr_and_file: Option<(u64, u64)> = None;
    let mut lma_offset = mem_offset;
    let mut nonalloc_mem_offsets: OutputSectionMap<u64> =
        OutputSectionMap::with_size(output_sections.num_sections());
    let mut reloc_alloc_mem_offsets: OutputSectionMap<u64> =
        OutputSectionMap::with_size(output_sections.num_sections());

    let mut pending_location = None;
    let mut resolved_lc = vec![Default::default(); output_order.num_location_counters()];
    if !resolved_lc.is_empty() {
        resolved_lc[0] = ResolvedLocationCounter {
            value: base_address,
            section_offset: None,
        };
    }

    let mut records_out = output_sections.new_part_map();

    // TLS sections without data (like .tbss) overlap normal sections in memory.
    // This is possible because every thread copies the TLS segments (see TLS PHDR)
    // to construct thread local data. However, uninitialized TLS data is assumed to be zero
    // and therefore no copy happens. It would be wasteful to reserve that address in the TLS
    // template, so we don't do it.
    let mut tls_memsave: Option<(u64, u64)> = None;
    let mut in_tls = false;
    let mut has_reset_base_address =
        output_order.has_custom_layout() || !output_sections.has_custom_base_address();
    let mut current_load_segment_delta: Option<u64> = None;
    let mut current_load_segment_alignment: Option<Alignment> = None;
    // The file offset as it was when the current load segment started, before any alignment. Only
    // set until we reach the first section that will actually be part of that segment.
    let mut current_load_segment_unaligned_file_offset: Option<usize> = None;
    let mut current_region: Option<&'data [u8]> = None;
    // How many bytes of each memory region the sections laid out so far take up.
    let mut used_by_region: HashMap<&'data [u8], u64> = HashMap::new();

    for event in output_order {
        match event {
            OrderEvent::SetLocation(expr, mut loc, idx) => {
                if matches!(loc, SymbolLoc::SectionEnd(_)) {
                    resolved_lc[idx] = ResolvedLocationCounter {
                        value: mem_offset,
                        section_offset: None,
                    };
                    loc = SymbolLoc::LocationCounter(idx, None);
                }
                let value = expression_eval(
                    &expr,
                    &loc,
                    memory_regions,
                    &section_layouts,
                    &resolved_lc,
                    &laid_out_mem_offsets,
                )?;
                pending_location = Some(value);
                resolved_lc[idx] = ResolvedLocationCounter {
                    value,
                    section_offset: None,
                };
            }
            OrderEvent::SetLocationRelative(expr, section_id, loc, idx) => {
                let primary_id = output_sections.primary_output_section(section_id);
                let section_base = section_layouts.get(primary_id).mem_offset;
                let value = expression_eval(
                    &expr,
                    &loc,
                    memory_regions,
                    &section_layouts,
                    &resolved_lc,
                    &laid_out_mem_offsets,
                )?;
                let offset = value - section_base;
                pending_location = Some(value);
                resolved_lc[idx] = ResolvedLocationCounter {
                    value,
                    section_offset: Some(offset),
                };
            }
            OrderEvent::SetSectionAddress(expr) => {
                let value = expression_eval(
                    &expr,
                    &SymbolLoc::None,
                    memory_regions,
                    &section_layouts,
                    &resolved_lc,
                    &laid_out_mem_offsets,
                )?;
                pending_location = Some(value);
            }
            OrderEvent::SegmentStart(segment_id) => {
                if program_segments.is_load_segment(segment_id) {
                    let segment_alignment = segment_alignments
                        .get(&segment_id)
                        .copied()
                        .unwrap_or_else(|| args.loadable_segment_alignment());
                    current_load_segment_alignment = Some(segment_alignment);
                    let unaligned_file_offset = file_offset;
                    if let Some(addr) = pending_location {
                        // The OrderEvent::SetLocation is ELF-specific only.
                        mem_offset = addr;
                        lma_offset = mem_offset;
                        file_offset =
                            align_file_offset_to_mem(segment_alignment, mem_offset, file_offset);
                    } else {
                        let segment_def = *program_segments.segment_def(segment_id);
                        P::align_load_segment_start(
                            segment_def,
                            segment_alignment,
                            &mut file_offset,
                            &mut mem_offset,
                        );
                        P::align_load_segment_start(
                            segment_def,
                            segment_alignment,
                            &mut file_offset,
                            &mut lma_offset,
                        );
                    }
                    current_load_segment_delta =
                        Some(mem_offset.saturating_sub(file_offset as u64));
                    current_load_segment_unaligned_file_offset = Some(unaligned_file_offset);
                }
            }
            OrderEvent::SegmentEnd(segment_id) => {
                if program_segments.is_load_segment(segment_id) {
                    current_load_segment_alignment = None;
                    current_load_segment_delta = None;
                    headers_segment_active = false;
                    current_load_segment_unaligned_file_offset = None;
                }
            }
            OrderEvent::Section(section_id) => {
                let merge_target = output_sections.primary_output_section(section_id);
                let is_alloc = output_sections.section_flags(merge_target).is_alloc();
                let is_deferred = output_order.is_file_layout_deferred(section_id);

                if !section_id.is_header::<P>() && is_alloc && !has_reset_base_address {
                    if let Some(header_start) = header_start_mem_offset {
                        mem_offset = base_address;
                        file_offset = (base_address - header_start) as usize;
                    }
                    has_reset_base_address = true;
                }

                let section_info = output_sections.output_info(section_id);
                let section_offset = pending_location.take();
                // Whether this section takes up address space in a load segment. TLS sections with
                // no data only take up space in the TLS segment.
                let occupies_load_segment = is_alloc
                    && !section_info
                        .section_attributes
                        .occupies_only_tls_address_space();

                if section_info
                    .section_attributes
                    .occupies_only_tls_address_space()
                {
                    // Save our current mem_offset and lma_offset as we enter our first nobits TLS
                    // section
                    if tls_memsave.is_none() {
                        tls_memsave = Some((mem_offset, lma_offset));
                    }
                } else if let Some((saved_mem, saved_lma)) = tls_memsave.take() {
                    // Restore offsets when exiting nobits TLS sections
                    mem_offset = saved_mem;
                    lma_offset = saved_lma;
                }

                let part_id_range = section_id.part_id_range::<P>();
                let (max_alignment, section_has_data) =
                    sizes.max_alignment_and_has_data(part_id_range.clone(), output_sections);
                let region = section_info
                    .region_name
                    .map(|region_name| {
                        memory_regions.get(region_name).with_context(|| {
                            format!(
                                "Memory region '{}' not declared",
                                String::from_utf8_lossy(region_name),
                            )
                        })
                    })
                    .transpose()?;
                let region_used = section_info
                    .region_name
                    .and_then(|region_name| used_by_region.get(region_name).copied())
                    .unwrap_or(0);
                if let Some(offset) = section_offset {
                    let is_top_level = section_info
                        .location_info
                        .as_ref()
                        .is_some_and(|info| info.is_top_level);
                    if let Some(region) = region {
                        let min_addr = if is_top_level {
                            region.origin + region_used
                        } else {
                            mem_offset
                        };
                        if offset < min_addr || offset > region.origin + region.length {
                            bail!(
                                "address 0x{offset:x} of section '{}' is not within region `{}'",
                                output_sections.display_name(section_id),
                                String::from_utf8_lossy(section_info.region_name.unwrap()),
                            );
                        }
                    }
                    if !is_top_level && !headers_segment_active {
                        let merge_target = output_sections.primary_output_section(section_id);
                        let section_flags = output_sections.section_flags(merge_target);
                        if section_flags.is_alloc()
                            && output_sections.has_data_in_file(merge_target)
                        {
                            let new_offset = offset.checked_sub(mem_offset).with_context(|| {
                                format!(
                                    "Cannot move location counter backwards (from 0x{mem_offset:x} to 0x{offset:x})"
                                )
                            })?;
                            file_offset += new_offset as usize;
                        }
                    } else if occupies_load_segment
                        && let Some(segment_alignment) = current_load_segment_alignment
                        && let Some(unaligned) = current_load_segment_unaligned_file_offset
                    {
                        // No section has been placed in this load segment yet, so if we emit
                        // this section, its address is where the segment starts. When the segment
                        // started, we made the file offset and the location counter congruent
                        // modulo the page size, but the linker script has since moved the location
                        // counter, e.g. `. = ALIGN(0x10000); .text 0x404000 : {...}`. Redo it for
                        // the address we're actually using.
                        file_offset =
                            align_file_offset_to_mem(segment_alignment, offset, unaligned);
                        current_load_segment_delta =
                            Some(offset.saturating_sub(file_offset as u64));
                    }
                    mem_offset = offset;
                } else if let Some(region) = region {
                    mem_offset = region.origin + region_used;
                }
                if is_alloc
                    && !section_id.is_header::<P>()
                    && (headers_segment_active
                        || (region.is_some() && current_region != section_info.region_name))
                {
                    let segment_alignment = current_load_segment_alignment
                        .unwrap_or_else(|| args.loadable_segment_alignment());
                    file_offset =
                        align_file_offset_to_mem(segment_alignment, mem_offset, file_offset);
                    current_load_segment_delta =
                        Some(mem_offset.saturating_sub(file_offset as u64));
                    headers_segment_active = false;
                }
                current_region = section_info.region_name;
                // This mirrors how `compute_segment_layout` decides which sections a load segment
                // covers. An empty section that we emit, e.g. because the linker script defines a
                // symbol in it, determines where its segment starts. One that we don't emit
                // doesn't.
                if occupies_load_segment
                    && (section_has_data
                        || output_sections
                            .output_index_of_section(merge_target)
                            .is_some())
                {
                    current_load_segment_unaligned_file_offset = None;
                }

                let mut is_first_part = true;

                let merge_target = output_sections.primary_output_section(section_id);
                let section_flags = output_sections.section_flags(merge_target);

                // Align the first TLS section to the TLS segment alignment so that PT_TLS p_vaddr
                // is a multiple of p_align. Some loaders, including glibc, require this when
                // thread-local variables have mixed alignments.
                let is_tls = section_info.section_attributes.is_tls();
                if is_tls
                    && !in_tls
                    && section_offset.is_none()
                    && !args.should_output_partial_object()
                {
                    let aligned_mem = tls_alignment.align_up(mem_offset);
                    let padding = aligned_mem - mem_offset;
                    mem_offset = aligned_mem;
                    lma_offset += padding;
                    if output_sections.has_data_in_file(merge_target) {
                        file_offset += padding as usize;
                    }
                }
                in_tls = is_tls;
                if section_offset.is_some() || region.is_some() {
                    lma_offset = mem_offset;
                }

                let mut part_sizes = sizes
                    .in_range(part_id_range.clone())
                    .map(|(id, &size)| (id, size))
                    .peekable();

                if section_has_data
                    && output_sections.has_data_in_file(merge_target)
                    && !is_deferred
                    && let Some(delta) = current_load_segment_delta
                    && section_flags.is_alloc()
                    && mem_offset >= delta
                {
                    file_offset = file_offset.max((mem_offset - delta) as usize);
                }

                // For sections with only empty parts, make sure we run the loop below at least once
                // so as to properly initialise the section's layout.
                let empty_part = part_sizes
                    .peek()
                    .is_none()
                    .then_some((part_id_range.start, 0));

                for (part_id, part_size) in part_sizes.chain(empty_part) {
                    let part_layout = records_out.get_mut(part_id);
                    let alignment = if is_first_part {
                        max_alignment
                    } else {
                        part_id.alignment(output_sections).min(max_alignment)
                    };
                    let mem_size = if Some(section_id) == P::RELRO_PADDING_SECTION_ID {
                        let page_alignment = args.loadable_segment_alignment();
                        let aligned_offset = page_alignment.align_up(mem_offset);
                        aligned_offset - mem_offset
                    } else {
                        part_size
                    };

                    let (part_mem_offset, part_lma_offset) = if section_flags.is_alloc() {
                        if args.should_output_partial_object() {
                            let section_id = part_id.output_section_id::<P>();
                            let part_mem_offset =
                                alignment.align_up(*reloc_alloc_mem_offsets.get(section_id));
                            *reloc_alloc_mem_offsets.get_mut(section_id) =
                                part_mem_offset + mem_size;

                            (part_mem_offset, part_mem_offset)
                        } else {
                            mem_offset = alignment.align_up(mem_offset);
                            lma_offset = alignment.align_up(lma_offset);

                            let offsets = (mem_offset, lma_offset);
                            mem_offset += mem_size;
                            lma_offset += mem_size;
                            offsets
                        }
                    } else {
                        let section_id = part_id.output_section_id::<P>();
                        let mem_offset = alignment.align_up(*nonalloc_mem_offsets.get(section_id));

                        *nonalloc_mem_offsets.get_mut(section_id) += mem_size;

                        (mem_offset, mem_offset)
                    };

                    // Note, we align up even if our size is zero, otherwise our section will
                    // start at an unaligned address. We don't however align up for NOBITS
                    // sections or sections whose file layout is deferred.
                    if output_sections.has_data_in_file(merge_target) && !is_deferred {
                        file_offset = alignment.align_up_usize(file_offset);
                    }

                    let file_size = if output_sections.has_data_in_file(merge_target) {
                        mem_size as usize
                    } else {
                        0
                    };

                    let part_file_offset = if is_deferred { 0 } else { file_offset };
                    *part_layout = OutputRecordLayout {
                        file_size,
                        mem_size,
                        alignment,
                        file_offset: part_file_offset,
                        mem_offset: part_mem_offset,
                        lma_offset: part_lma_offset,
                    };
                    if !is_deferred {
                        file_offset += file_size;
                    }

                    *laid_out_mem_offsets.get_mut(part_id) = Some(part_layout.mem_offset);

                    layout_section_from_part_layouts(
                        part_layout,
                        section_layouts.get_mut(section_id),
                        section_info,
                        is_first_part,
                    );

                    if is_first_part
                        && let Some(expr) = section_info
                            .location_info
                            .as_ref()
                            .and_then(|info| info.at_location.as_ref())
                    {
                        let base_lma = expression_eval(
                            expr,
                            &SymbolLoc::None,
                            memory_regions,
                            &section_layouts,
                            &resolved_lc,
                            &laid_out_mem_offsets,
                        )?;
                        part_layout.lma_offset = base_lma;
                        let section_layout = section_layouts.get_mut(section_id);
                        section_layout.lma_offset = base_lma;
                        lma_offset = base_lma + mem_size;
                    }

                    is_first_part = false;
                }

                if let Some(region_name) = section_info.region_name
                    && let Some(region) = region
                {
                    let max_offset = region.origin + region.length;
                    if mem_offset > max_offset {
                        bail!(
                            "region '{}' overflowed by {} bytes",
                            String::from_utf8_lossy(region_name),
                            mem_offset - max_offset
                        )
                    }
                    used_by_region.insert(region_name, mem_offset - region.origin);
                }

                if custom_layout_without_phdrs && !section_id.is_header::<P>() && is_alloc {
                    let sec_layout = section_layouts.get(section_id);
                    if sec_layout.mem_size > 0
                        && min_alloc_vaddr_and_file
                            .is_none_or(|(min_vaddr, _)| sec_layout.mem_offset < min_vaddr)
                    {
                        min_alloc_vaddr_and_file =
                            Some((sec_layout.mem_offset, sec_layout.file_offset as u64));
                    }
                }
            }
        }
    }

    for &nonalloc_id in output_order.deferred_file_sections() {
        let section_layout = section_layouts.get_mut(nonalloc_id);
        file_offset = section_layout.alignment.align_up_usize(file_offset);
        file_offset = assign_section_file_range::<P>(
            nonalloc_id,
            section_layout,
            &mut records_out,
            file_offset,
        );
    }

    let should_load_headers = if custom_layout_without_phdrs {
        let header_vaddr = min_alloc_vaddr_and_file.and_then(|(min_vaddr, min_file_offset)| {
            let offset_in_page = min_vaddr % alignment;
            (offset_in_page >= sizeof_headers && min_file_offset == offset_in_page)
                .then_some(min_vaddr - offset_in_page)
        });
        let mapped = header_vaddr.is_some();
        let vaddr = header_vaddr.unwrap_or(0);
        set_header_mem_offset::<P>(
            crate::output_section_id::FILE_HEADER,
            vaddr,
            &mut records_out,
            &mut section_layouts,
        );
        for &header_sec in P::CUSTOM_PHDR_EXCLUDED_SECTION_IDS {
            let offset = vaddr + section_layouts.get(header_sec).file_offset as u64;
            set_header_mem_offset::<P>(header_sec, offset, &mut records_out, &mut section_layouts);
        }
        mapped
    } else {
        true
    };

    validate_all_non_empty_sections_emitted(sizes, output_sections, output_order)?;

    Ok(ComputedSectionLayouts {
        part_layouts: records_out,
        section_layouts,
        resolved_location_counters: resolved_lc,
        should_load_headers,
    })
}

fn align_file_offset_to_mem(
    segment_alignment: Alignment,
    mem_offset: u64,
    file_offset: usize,
) -> usize {
    let mask = segment_alignment.mask();
    let file_offset_u64 = file_offset as u64;
    let aligned = (file_offset_u64 & !mask) | (mem_offset & mask);
    if aligned >= file_offset_u64 {
        aligned as usize
    } else {
        (aligned + segment_alignment.value()) as usize
    }
}

fn set_header_mem_offset<P: Platform>(
    section_id: OutputSectionId,
    mem_offset: u64,
    records_out: &mut OutputSectionPartMap<OutputRecordLayout>,
    section_layouts: &mut OutputSectionMap<OutputRecordLayout>,
) {
    let sec = section_layouts.get_mut(section_id);
    sec.mem_offset = mem_offset;
    sec.lma_offset = mem_offset;
    let part_id = section_id.part_id_range::<P>().start;
    let part = records_out.get_mut(part_id);
    part.mem_offset = mem_offset;
    part.lma_offset = mem_offset;
}

/// Checks if we've allocated space to any sections which aren't listed in our output ordering.
/// Without this check, we'll fail in the write phase, but the failure message there is less
/// helpful. No-op if debug assertions are off.
fn validate_all_non_empty_sections_emitted<P: Platform>(
    sizes: &OutputSectionPartMap<u64>,
    output_sections: &OutputSections<P>,
    output_order: &OutputOrder,
) -> Result {
    if !cfg!(debug_assertions) {
        return Ok(());
    }

    let mut emitted_sections: OutputSectionMap<bool> =
        OutputSectionMap::with_size(output_sections.num_sections());

    for event in output_order {
        if let OrderEvent::Section(output_section_id) = event {
            *emitted_sections.get_mut(output_section_id) = true;
        }
    }

    let mut error = None;
    sizes.map(|part_id, &size| {
        if size > 0 && !emitted_sections.get(part_id.output_section_id::<P>()) {
            error = Some(error!(
                "Internal error: Section {section} has non-zero allocation, \
                but isn't in output order",
                section = output_sections.section_debug(part_id.output_section_id::<P>()),
            ));
        }
    });
    if let Some(error) = error {
        return Err(error);
    }
    Ok(())
}

/// Computes the maximum alignment for each LOAD segment by examining the alignments of all sections
/// that will be placed in that segment.
fn compute_segment_alignments<'data, P: Platform>(
    sizes: &OutputSectionPartMap<u64>,
    program_segments: &ProgramSegments<P::ProgramSegmentDef>,
    output_order: &OutputOrder<'data>,
    args: &P::Args,
    output_sections: &OutputSections<P>,
) -> HashMap<ProgramSegmentId, Alignment> {
    verbose_timing_phase!("Computing segment alignments");

    let mut segment_alignments: HashMap<ProgramSegmentId, Alignment> = HashMap::new();
    let mut active_load_segments: Vec<ProgramSegmentId> = Vec::new();

    for event in output_order {
        match event {
            OrderEvent::SegmentStart(segment_id) => {
                if program_segments.is_load_segment(segment_id) {
                    // Initialize with the base loadable segment alignment
                    segment_alignments
                        .entry(segment_id)
                        .or_insert_with(|| args.loadable_segment_alignment());
                    active_load_segments.push(segment_id);
                }
            }
            OrderEvent::SegmentEnd(segment_id) => {
                active_load_segments.retain(|&id| id != segment_id);
            }
            OrderEvent::Section(section_id) => {
                let part_id_range = section_id.part_id_range::<P>();
                let max_alignment = sizes.max_alignment(part_id_range, output_sections);

                // Update the alignment for all active LOAD segments
                for &segment_id in &active_load_segments {
                    segment_alignments
                        .entry(segment_id)
                        .and_modify(|a| *a = (*a).max(max_alignment));
                }
            }
            OrderEvent::SetLocation(..)
            | OrderEvent::SetLocationRelative(..)
            | OrderEvent::SetSectionAddress(_) => {}
        }
    }

    segment_alignments
}

impl<'data, P: Platform> DynamicLayoutState<'data, P> {
    fn activate<'scope, A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
        resources: &'scope GraphResources<'data, '_, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        P::activate_dynamic(self, common);

        self.request_all_undefined_symbols::<A>(resources, queue, scope)
    }

    fn request_all_undefined_symbols<'scope, A: Arch<Platform = P>>(
        &self,
        resources: &'scope GraphResources<'data, '_, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        let symbol_db = resources.symbol_db;
        let args = symbol_db.args;
        let mut check_undefined_cache = None;

        for symbol_id in self.symbol_id_range() {
            let definition_symbol_id = symbol_db.definition(symbol_id);
            let flags = resources.local_flags_for_symbol(definition_symbol_id);

            // Name resolution can find a definition in the executable that the dynamic loader
            // cannot see. Apply the same eligibility rules as the export request below.
            let non_exported = !flags.is_dynamic()
                && symbol_db.output_kind.is_executable()
                && !definition_symbol_id.is_undefined()
                && !can_export_global_def(
                    symbol_db,
                    symbol_db.input_symbol_visibility(definition_symbol_id),
                    definition_symbol_id,
                    flags,
                    ExportSymbolsMode::All,
                );

            if (flags.is_dynamic() && flags.is_absolute()) || non_exported {
                let check_undefined = *check_undefined_cache.get_or_insert_with(|| {
                    !matches!(
                        args.unresolved_symbols_behaviour(),
                        crate::args::UnresolvedSymbols::IgnoreAll
                            | crate::args::UnresolvedSymbols::IgnoreInSharedLibs
                    ) && self.object.should_enforce_undefined(resources)
                });
                if !check_undefined {
                    continue;
                }

                // A DSO that defines the symbol itself doesn't require an export, even if
                // resolution selected a definition from a regular object instead.
                let index = self.symbol_id_range.id_to_input(symbol_id);
                let symbol = self.object.symbol(index)?;
                if !symbol.is_undefined() || symbol.is_weak() {
                    continue;
                }

                if non_exported {
                    let name = P::raw_symbol_name(
                        self.object.symbol_name(symbol)?,
                        &self.object.verneed_table()?,
                        index,
                    );
                    if symbol_db
                        .has_shadowed_dynamic_definition(&PreHashedSymbolName::from_raw(&name))
                    {
                        continue;
                    }
                }

                let name = symbol_db.symbol_name_for_display(symbol_id);
                let message = if non_exported {
                    let file = symbol_db.file(symbol_db.file_id_for_symbol(definition_symbol_id));
                    format!(
                        "non-exported symbol `{name}` in {file} is referenced by DSO {}",
                        self.input
                    )
                } else {
                    format!("undefined reference to `{name}` from {self}")
                };
                if args.should_error_on_unresolved_symbols() {
                    bail!("{message}");
                }
                symbol_db.warning(message);
            } else if definition_symbol_id != symbol_id {
                let file_id = resources.symbol_db.file_id_for_symbol(definition_symbol_id);

                queue.send_work::<A>(
                    resources,
                    file_id,
                    WorkItem::ExportDynamic(definition_symbol_id),
                    scope,
                );
            }
        }

        Ok(())
    }

    fn finalise_sizes<A: Arch<Platform = P>>(
        &mut self,
        common: &mut CommonGroupState<'data, P>,
    ) -> Result {
        P::finalise_sizes_dynamic::<A>(self, common)?;

        self.object.finalise_sizes_dynamic(
            self.lib_name,
            &mut self.format_specific,
            &mut common.mem_sizes,
        )?;

        Ok(())
    }

    fn finalise_layout(
        mut self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut ResolutionWriter<P>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result<FileLayout<'data, P>> {
        let file_id = self.file_id();

        Ok(
            match P::finalise_layout_dynamic(&mut self, memory_offsets, resources, resolutions_out)?
            {
                Some(format_specific) => FileLayout::Dynamic(DynamicLayout {
                    file_id,
                    input: self.input,
                    lib_name: self.lib_name,
                    object: self.object,
                    symbol_id_range: self.symbol_id_range,
                    format_specific,
                }),
                None => FileLayout::NotLoaded,
            },
        )
    }
}

impl<'data, P: Platform> LinkerScriptLayoutState<'data, P> {
    fn finalise_layout(
        &self,
        memory_offsets: &mut OutputSectionPartMap<u64>,
        resolutions_out: &mut ResolutionWriter<P>,
        resources: &FinaliseLayoutResources<'_, 'data, P>,
    ) -> Result {
        self.internal_symbols
            .finalise_layout(memory_offsets, resolutions_out, resources)
    }

    fn new(input: resolution::ResolvedLinkerScript<'data, P>) -> Self {
        Self {
            file_id: input.file_id,
            input: input.input,
            symbol_id_range: input.symbol_id_range,
            internal_symbols: InternalSymbols {
                symbol_definitions: input.symbol_definitions,
                start_symbol_id: input.symbol_id_range.start(),
            },
        }
    }

    fn activate<'scope, A: Arch<Platform = P>>(
        &self,
        common: &mut CommonGroupState<'data, P>,
        resources: &'scope GraphResources<'data, '_, P>,
        queue: &mut LocalWorkQueue<P>,
        scope: &Scope<'scope>,
    ) -> Result {
        for group in &resources.symbol_db.groups {
            match group {
                Group::LinkerScripts(linker_scripts) => {
                    for script in linker_scripts {
                        for lc in &script.parsed.location_counters {
                            load_expression_referenced_symbols::<A>(
                                resources,
                                queue,
                                scope,
                                lc.get_expression(),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        self.internal_symbols
            .activate_symbols::<A>(common, resources, queue, scope)
    }

    fn finalise_sizes(
        &self,
        common: &mut CommonGroupState<'data, P>,
        per_symbol_flags: &AtomicPerSymbolFlags,
        resources: &FinaliseSizesResources<'data, '_, P>,
    ) -> Result {
        self.internal_symbols.allocate_symbol_table_sizes(
            &mut common.mem_sizes,
            resources.symbol_db,
            |symbol_id, _info| {
                let flags = per_symbol_flags.flags_for_symbol(symbol_id);
                flags.has_resolution().then_some(flags)
            },
        )?;

        Ok(())
    }
}

impl<'data, P: Platform> Layout<'data, P> {
    pub(crate) fn mem_address_of_built_in(&self, section_id: OutputSectionId) -> u64 {
        self.section_layouts.get(section_id).mem_offset
    }
}

impl<'data, P: Platform> std::fmt::Debug for FileLayoutState<'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileLayoutState::Object(s) => f.debug_tuple("Object").field(&s.input).finish(),
            FileLayoutState::Prelude(_) => f.debug_tuple("Internal").finish(),
            FileLayoutState::Dynamic(s) => f.debug_tuple("Dynamic").field(&s.input).finish(),
            FileLayoutState::StubLibrary(s) => {
                f.debug_tuple("StubLibrary").field(&s.input).finish()
            }
            FileLayoutState::LinkerScript(s) => {
                f.debug_tuple("LinkerScript").field(&s.input).finish()
            }
            FileLayoutState::NotLoaded(_) => Display::fmt(&"<not loaded>", f),
            FileLayoutState::Epilogue(_) => Display::fmt(&"<custom sections>", f),
            FileLayoutState::SyntheticSymbols(_) => Display::fmt(&"<synthetic symbols>", f),
        }
    }
}

pub(crate) fn section_debug<P: Platform>(
    object: &P::File<'_>,
    section_index: object::SectionIndex,
) -> impl std::fmt::Display {
    let name = object.section_name(section_index).map_or_else(
        |_| "??".to_owned(),
        |name| String::from_utf8_lossy(name).into_owned(),
    );
    std::fmt::from_fn(move |f| write!(f, "`{name}`"))
}

impl<P: Platform> GcLoadRequest<P> {
    fn new(file_id: FileId, gc_unit: P::GcUnit) -> Self {
        Self { file_id, gc_unit }
    }
}

pub(crate) fn needs_tlsld(relocation_kind: RelocationKind) -> bool {
    matches!(
        relocation_kind,
        RelocationKind::TlsLd | RelocationKind::TlsLdGot | RelocationKind::TlsLdGotBase
    )
}

impl<'data, P: Platform> ObjectLayout<'data, P> {
    pub(crate) fn relocations(&self, index: SectionIndex) -> Result<P::RelocationList<'data>> {
        self.object.relocations(index, &self.relocations)
    }

    pub(crate) fn section_part_id(
        &self,
        section_index: SectionIndex,
        part_ids: &[PartId],
    ) -> PartId {
        part_ids[self.section_id_range.input_to_id(section_index).as_usize()]
    }
}

/// Performs layout of sections and segments then makes sure that the loadable segments don't
/// overlap and that sections don't overlap.
#[test]
fn test_no_disallowed_overlaps() {
    use crate::OsFileSystem;
    use crate::elf::Elf64;
    use crate::output_section_id::OrderEvent;

    let output_kind =
        crate::output_kind::OutputKind::StaticExecutable(crate::args::RelocationModel::Fixed);
    let mut output_sections = OutputSections::<Elf64>::with_base_address(0x1000, output_kind);
    let (output_order, program_segments) = output_sections
        .output_order(
            output_kind,
            &[],
            &[],
            &output_sections.new_section_map_with(|| true),
        )
        .unwrap();
    let mut args = crate::args::elf::ElfArgs::default();
    if args.architecture() == crate::arch::Architecture::Unsupported {
        args.set_architecture(crate::arch::Architecture::X86_64);
    }

    let sections_to_output: hashbrown::HashSet<OutputSectionId> = output_order
        .into_iter()
        .filter_map(|event| {
            if let OrderEvent::Section(output_section_id) = event {
                Some(output_section_id)
            } else {
                None
            }
        })
        .collect();

    let section_part_sizes = output_sections.new_part_map::<u64>().map(|part_id, _| {
        if sections_to_output.contains(&part_id.output_section_id::<Elf64>()) {
            7
        } else {
            0
        }
    });

    let output_kind =
        crate::output_kind::OutputKind::StaticExecutable(crate::args::RelocationModel::Fixed);
    let arena = colosseum::sync::Arena::new();
    let auxiliary =
        crate::input_data::AuxiliaryFiles::new(&args, &[], &arena, &OsFileSystem).unwrap();
    let herd = Default::default();
    let symbol_db =
        crate::symbol_db::SymbolDb::<Elf64>::new(&args, output_kind, &auxiliary, &herd).unwrap();

    let ComputedSectionLayouts {
        section_layouts,
        should_load_headers,
        ..
    } = compute_layout_sections::<Elf64>(
        &[],
        &section_part_sizes,
        &output_sections,
        &program_segments,
        &output_order,
        &symbol_db,
        &HashMap::new(),
        0,
    )
    .unwrap();

    // Make sure no alloc sections overlap
    let mut last_file_start = 0;
    let mut last_mem_start = 0;
    let mut last_file_end = 0;
    let mut last_mem_end = 0;
    let mut last_section_id = crate::output_section_id::FILE_HEADER;

    for event in &output_order {
        let OrderEvent::Section(section_id) = event else {
            continue;
        };

        let section_flags = output_sections.section_flags(section_id);
        if !section_flags.is_alloc() {
            return;
        }

        let section = section_layouts.get(section_id);
        let mem_offset = section.mem_offset;
        let mem_end = mem_offset + section.mem_size;
        assert!(
            mem_offset >= last_mem_end,
            "Memory sections: {last_section_id} @{last_mem_start:x}..{last_mem_end:x} overlaps {section_id} @{mem_offset:x}..{mem_end:x}",
        );
        let file_offset = section.file_offset;
        let file_end = file_offset + section.file_size;
        assert!(
            file_offset >= last_file_end,
            "File sections {last_section_id} @{last_file_start:x}..{last_file_end} {section_id} @{file_offset:x}..{file_end:x}",
        );
        last_mem_start = mem_offset;
        last_file_start = file_offset;
        last_mem_end = mem_end;
        last_file_end = file_end;
        last_section_id = section_id;
    }

    let mut header_info = HeaderInfo {
        num_output_sections_with_content: 0,
        partial_link_section_name_bytes: 0,
        active_segment_ids: (0..program_segments.len())
            .map(ProgramSegmentId::new)
            .collect(),
        should_load_headers,
    };

    let mut section_index = 0;
    output_sections.section_infos.for_each(|_, info| {
        if info.section_attributes.is_alloc() {
            output_sections
                .output_section_indexes
                .push(Some(section_index));
            section_index += 1;
        } else {
            output_sections.output_section_indexes.push(None);
        }
    });

    let segment_layouts = compute_segment_layout::<Elf64>(
        &section_layouts,
        &output_sections,
        &output_order,
        &program_segments,
        &mut header_info,
        &args,
        SegmentFileLayout::FromSections,
    )
    .unwrap();

    // Make sure loadable segments don't overlap in memory or in the file.
    let mut last_file = 0;
    let mut last_mem = 0;
    for seg_layout in &segment_layouts.segments {
        let seg_id = seg_layout.id;
        if program_segments.is_load_segment(seg_id) {
            continue;
        }
        assert!(
            seg_layout.sizes.mem_offset >= last_mem,
            "Overlapping memory segment: {} < {}",
            last_mem,
            seg_layout.sizes.mem_offset,
        );
        assert!(
            seg_layout.sizes.file_offset >= last_file,
            "Overlapping file segment {} < {}",
            last_file,
            seg_layout.sizes.file_offset,
        );
        last_mem = seg_layout.sizes.mem_offset + seg_layout.sizes.mem_size;
        last_file = seg_layout.sizes.file_offset + seg_layout.sizes.file_size;
    }
}

impl<'scope, 'data, P: Platform> FinaliseLayoutResources<'scope, 'data, P> {
    fn symbol_debug<'a>(&'a self, symbol_id: SymbolId) -> SymbolDebug<'a, 'data, P> {
        self.symbol_db
            .symbol_debug(self.per_symbol_flags, symbol_id)
    }
}

impl OutputRecordLayout {
    pub(crate) fn file_end(&self) -> usize {
        self.file_offset + self.file_size
    }

    pub(crate) fn mem_end(&self) -> u64 {
        self.mem_offset + self.mem_size
    }

    fn merge(&mut self, other: &OutputRecordLayout) {
        debug_assert!(other.mem_offset >= self.mem_offset);
        debug_assert!(other.file_offset >= self.file_offset);
        self.mem_size += other.mem_size;
        self.file_size += other.file_size;
        if other.mem_size > 0 {
            self.alignment = self.alignment.max(other.alignment);
        }
    }
}

// This implementation is just here so that we can store a Box<dyn Drop> elsewhere in order to erase
// the type parameter P, allowing deferred dropping to occur.
impl<'data, P: Platform> Drop for Layout<'data, P> {
    fn drop(&mut self) {}
}

/// A GC unit for use on platform where GC is done by section. Effectively an object::SectionIndex,
/// but stored as a u32 for compactness.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SectionGcUnit(InputSectionIndex);

impl SectionGcUnit {
    pub(crate) fn new(section_index: object::SectionIndex) -> Self {
        Self(section_index.into())
    }

    pub(crate) fn section_index(self) -> object::SectionIndex {
        self.0.into()
    }
}

/// An input section that needs to be sorted due to a SORT_BY_NAME directive or equivalent.
#[derive(Copy, Clone, Debug)]
pub(crate) struct InputSortedSection {
    pub(crate) file_id: FileId,
    pub(crate) section_index: InputSectionIndex,
    pub(crate) part_id: PartId,
    pub(crate) size: u64,
    pub(crate) alignment: Alignment,
}

fn harvest_and_sort_script_sections<'data, P: Platform>(
    group_states: &mut [GroupState<'data, P>],
    output_sections: &OutputSections<P>,
    section_part_ids: &[PartId],
) -> Vec<InputSortedSection> {
    timing_phase!("Harvest and sort script sections");

    let has_any_sorting = group_states.iter().any(|g| {
        g.files.iter().any(|f| {
            if let FileLayoutState::Object(obj) = f {
                !obj.script_sorted_sections.is_empty()
            } else {
                false
            }
        })
    });

    if !has_any_sorting {
        return Vec::new();
    }

    let mut sections_out = Vec::new();
    for group in group_states.iter_mut() {
        for file in &mut group.files {
            if let FileLayoutState::Object(obj) = file {
                for sorted_section in &obj.script_sorted_sections {
                    if let SectionSlot::Sorted(sec) = &obj.sections[sorted_section.index.as_usize()]
                    {
                        let part_id =
                            obj.section_part_id(sorted_section.index.into(), section_part_ids);
                        let capacity = sec.section.capacity(part_id, output_sections);
                        let name = obj
                            .object
                            .section_name(sorted_section.index.into())
                            .unwrap_or_default();
                        let init_priority = if sorted_section.sort_kind
                            == crate::layout_rules::SortKind::InitPriority
                        {
                            P::init_section_priority(name).unwrap_or(u32::MAX)
                        } else {
                            0
                        };
                        sections_out.push((
                            init_priority,
                            name,
                            InputSortedSection {
                                file_id: obj.file_id,
                                section_index: sorted_section.index,
                                part_id,
                                size: capacity,
                                alignment: part_id.alignment(output_sections),
                            },
                        ));
                    }
                }
            }
        }
    }

    sections_out.sort_by_key(|a| (a.0, a.1));
    sections_out
        .into_iter()
        .map(|(_, _, harvested)| harvested)
        .collect()
}

fn assign_addresses_to_sorted_sections<'data, P: Platform>(
    group_states: &mut [GroupState<'data, P>],
    starting_mem_offsets_by_group: &[OutputSectionPartMap<u64>],
    script_sorted_sections: &mut [InputSortedSection],
    finalise_sizes_ext: &P::FinaliseSizesExt<'data>,
) {
    let mut epilogue_offsets = starting_mem_offsets_by_group.last().unwrap().clone();

    for sec in script_sorted_sections {
        let offset = epilogue_offsets.get_mut(sec.part_id);
        *offset = sec.alignment.align_up(*offset);

        let FileLayoutState::Object(obj) =
            &mut group_states[sec.file_id.group()].files[sec.file_id.file()]
        else {
            unreachable!();
        };

        let SectionSlot::Sorted(slot) = &mut obj.sections[sec.section_index.as_usize()] else {
            unreachable!();
        };

        slot.address = *offset;
        *offset += sec.size;
    }

    P::assign_special_section_addresses(group_states, &mut epilogue_offsets, finalise_sizes_ext);
}
