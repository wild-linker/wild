//! ELF incremental linking implementation.

use crate::FileReplacementMode;
use crate::FileSystem;
use crate::FileWriteMode;
use crate::InputFileData;
use crate::LinkedOutput;
use crate::Linker;
use crate::OutputFileData;
use crate::OutputOptions;
use crate::alignment::Alignment;
use crate::arch::Architecture;
use crate::args::RelocationModel;
use crate::args::elf::BuildIdOption;
use crate::args::elf::ElfArgs;
use crate::args::elf::IcfMode;
use crate::args::elf::Strip;
use crate::bail;
use crate::comdat::ObjectSectionGroups;
use crate::elf::Class64;
use crate::elf::EhFrameHdr;
use crate::elf::EhFrameHdrEntry;
use crate::elf::Elf64;
use crate::elf::ElfClass;
use crate::elf::ElfCrel;
use crate::elf::File;
use crate::elf::RelocationList;
use crate::elf::RelocationRequirement;
use crate::elf::SymbolTableSizes;
use crate::elf::output_section_id;
use crate::elf::part_id;
use crate::elf_writer::StrTabWriter;
use crate::elf_writer::SymbolTableWriter;
use crate::elf_x86_64::ElfX86_64;
use crate::ensure;
use crate::error::Context as _;
use crate::error::Result;
use crate::grouping::SequencedInputObject;
use crate::incremental::ComdatSelection;
use crate::incremental::InputObject;
use crate::incremental::NameReferences;
use crate::incremental::ObjectReferences;
use crate::incremental::ObjectWrite;
use crate::incremental::Options;
use crate::incremental::RangeAllocator;
use crate::incremental::ReferenceIndex;
use crate::incremental::Replacement;
use crate::incremental::SectionAllocationRequest;
use crate::incremental::clear_output_ranges;
use crate::incremental::defined_symbol_value;
use crate::incremental::replacement_symbol_id;
use crate::input_data::FileId;
use crate::input_data::InputRef;
use crate::layout::FileLayout;
use crate::layout::GroupLayout;
use crate::layout::Layout;
use crate::layout::ObjectLayout;
use crate::layout::Resolution;
use crate::layout::Section;
use crate::layout::SectionResolution;
use crate::layout::SymbolCopyInfo;
use crate::layout_rules::LayoutRulesBuilder;
use crate::layout_rules::SectionRuleInput;
use crate::layout_rules::SectionRuleOutcome;
use crate::layout_rules::SectionRules;
use crate::output_kind::OutputKind;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::OutputSections;
use crate::output_section_id::SectionName;
use crate::output_section_part_map::OutputSectionPartMap;
use crate::parsing::ParsedInputObject;
use crate::part_id::PartId;
use crate::platform::Args as _;
use crate::platform::ObjectFile as _;
use crate::platform::Platform as _;
use crate::platform::RawSymbolName as _;
use crate::platform::Relocation as _;
use crate::platform::RelocationList as _;
use crate::resolution::SectionSlot;
use crate::symbol::PreHashedSymbolName;
use crate::symbol::UnversionedSymbolName;
use crate::symbol_db::SymbolId;
use crate::symbol_db::SymbolIdRange;
use crate::timing::timing_phase;
use crate::timing::verbose_timing_phase;
use crate::value_flags::ValueFlags;
use crate::writable_elf::WritableRela as _;
use crate::writable_elf::WritableSectionHeader as _;
use hashbrown::HashMap;
use hashbrown::HashSet;
use itertools::Itertools;
use linker_utils::relaxation::RelocationModifier;
use linker_utils::utils::slice_from_all_bytes;
use linker_utils::utils::slice_from_all_bytes_mut;
use object::LittleEndian;
use object::SectionIndex;
use object::SymbolIndex;
use object::elf;
use object::read::elf::FileHeader as _;
use object::read::elf::Rela as _;
use object::read::elf::SectionHeader as _;
use object::read::elf::Sym as _;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use zerocopy::FromBytes as _;

pub(crate) struct Session<'data, F: FileSystem> {
    linker: &'data Linker<F>,
    output: Arc<Path>,
    linked: LinkedOutput<'data, Elf64>,
    output_options: OutputOptions,
    objects: Vec<InputObject<ObjectState>>,
    /// Current sizes keyed by the original canonical IDs, whose input symbols remain unchanged.
    symbol_sizes: HashMap<SymbolId, u64>,
    references: ReferenceIndex<'data>,
    section_rules: SectionRules<'data>,
    free: FreeList,
    symbol_table: Option<IncrementalSymbolTable>,
    runtime_relocations: RuntimeRelocations,
    frames: Frames,
}

impl<'data, F: FileSystem> Session<'data, F> {
    pub(crate) fn new(
        linker: &'data Linker<F>,
        args: &'data ElfArgs,
        options: Options,
    ) -> Result<Self> {
        validate_incremental_args(args)?;

        let mut objects = Vec::new();
        let mut reserved = Vec::new();

        let mut linked = linker.link_for_arch_with_layout::<Elf64, ElfX86_64>(
            args,
            Some(&mut |output_sections, sizes| {
                reserved = reserve(options, output_sections, sizes)?;

                if !args.should_strip_all() {
                    InitialSymbolTable::reserve(sizes, options)?;
                }

                Ok(())
            }),
            |layout| {
                layout.format_specific.incremental_frames = Some(Default::default());
                if !args.should_strip_all() {
                    layout.format_specific.incremental_symbols = Some(Default::default());
                }

                ensure!(
                    matches!(
                        layout.symbol_db.output_kind,
                        OutputKind::StaticExecutable(RelocationModel::Fixed)
                            | OutputKind::DynamicExecutable(_)
                    ),
                    "Incremental linking requires a fixed-address or dynamically linked PIE executable"
                );

                objects = InputObject::collect(layout, linker.file_system.as_ref())?;

                Ok(())
            },
        )?;

        reserved.retain(|(part, _)| !matches!(*part, part_id::EH_FRAME | part_id::EH_FRAME_HDR));
        let free = FreeList::from_reserved(linked.layout(), reserved)?;

        let initial_frames = linked
            .layout_mut()
            .format_specific
            .incremental_frames
            .take()
            .unwrap();

        let frames = Frames::new(linked.layout(), initial_frames)?;

        let output_path: Arc<Path> = linker.file_system.absolute_path(args.output())?.into();

        let output_options = OutputOptions {
            size: linked.layout().file_size(),
            file_replacement_mode: FileReplacementMode::UnlinkAndReplace,
            write_mode: args.common.file_write_mode,
            fallocate: args.common.fallocate_output_file,
            madvise_huge_pages: args.common.madvise_huge_pages,
        };

        let symbol_table = if args.should_strip_all() {
            None
        } else {
            let (output, _) = linker.file_system.open_input(&output_path, false)?;

            let initial = linked
                .layout_mut()
                .format_specific
                .incremental_symbols
                .take()
                .unwrap();

            Some(IncrementalSymbolTable::new(
                linked.layout(),
                output.bytes(),
                initial,
            ))
        };

        let runtime_relocations = if linked
            .layout()
            .merged_section_layouts
            .get(output_section_id::RELA_DYN_RELATIVE)
            .file_size
            != 0
        {
            let (output, _) = linker.file_system.open_input(&output_path, false)?;
            RuntimeRelocations::new(linked.layout(), output.bytes())?
        } else {
            RuntimeRelocations::default()
        };

        Ok(Session {
            frames,
            runtime_relocations,
            symbol_table,
            output_options,
            linker,
            output: output_path,
            objects,
            symbol_sizes: HashMap::new(),
            references: ReferenceIndex::new(linked.layout())?,
            section_rules: LayoutRulesBuilder::default()
                .build::<Elf64>(args)
                .section_rules,
            linked,
            free,
        })
    }
}

impl<'data, F: FileSystem> Session<'data, F> {
    pub(crate) fn update<P: AsRef<Path>>(&mut self, paths: &[Replacement<P>]) -> Result<F::Output> {
        let mut clear_ranges = Vec::new();
        let replacements = self.prepare_replacements(paths, &mut clear_ranges)?;

        let inputs = replacements.iter().map(|r| r.input).collect_vec();

        let result = self.write_replacements(replacements, clear_ranges);

        for input in inputs {
            ensure!(
                input.storage().unwrap().verify_unchanged()?,
                "Replacement changed while being read: {}",
                input.filename.display()
            );
        }

        result
    }

    fn write_replacements(
        &mut self,
        replacements: Vec<PreparedReplacement<'data, F::Input>>,
        mut clear_ranges: Vec<Allocation>,
    ) -> Result<F::Output> {
        for replacement in &replacements {
            self.references
                .remove_object(self.objects[replacement.input_index].current_file_id);
        }

        let mut replacements = self.register_replacement_symbols(replacements)?;

        let removed = replacements
            .iter()
            .flat_map(|r| r.prepared.removed_globals.iter().copied())
            .collect::<HashSet<_>>();

        self.remove_globals(&removed, &mut clear_ranges)?;

        let generated_updates = self.update_global_resolutions(&replacements);

        let mut writes = self.dependent_writes(&generated_updates, &removed)?;

        self.prepare_replacement_relocations(&mut replacements, &removed)?;

        let symbols_with_new_entries = self.allocate_new_table_entries(&replacements)?;

        let replaced_objects = self.register_replacement_objects(replacements, &mut writes)?;

        if let Some(table) = &mut self.symbol_table {
            table.update(self.linked.layout(), &replaced_objects)?;
        }

        let mut runtime_relocations = std::mem::take(&mut self.runtime_relocations);

        runtime_relocations.release_for_update(self.linked.layout(), &clear_ranges, &writes);

        let mut output = {
            timing_phase!("Open incremental output");

            self.linker
                .file_system
                .open_output_for_update(Arc::clone(&self.output), self.output_options)?
        };

        for update in &generated_updates {
            write_generated_updates(
                self.linked.layout(),
                update,
                output.bytes_mut(),
                &mut runtime_relocations,
            )?;
        }

        if let Some(table) = &mut self.symbol_table {
            table.write(output.bytes_mut())?;
        }

        clear_output_ranges(output.bytes_mut(), &clear_ranges)?;

        for id in symbols_with_new_entries {
            write_got_update(
                self.linked.layout(),
                id,
                output.bytes_mut(),
                &mut runtime_relocations,
            )?;
        }

        self.write_objects(&writes, output.bytes_mut(), &mut runtime_relocations)?;
        self.frames.write(
            self.linked.layout(),
            &writes,
            output.bytes_mut(),
            &self.symbol_sizes,
            &mut runtime_relocations,
        )?;
        runtime_relocations.write(output.bytes_mut())?;
        self.runtime_relocations = runtime_relocations;

        Ok(output)
    }

    fn prepare_replacements<P: AsRef<Path>>(
        &mut self,
        paths: &[Replacement<P>],
        clear_ranges: &mut Vec<Allocation>,
    ) -> Result<Vec<PreparedReplacement<'data, F::Input>>> {
        timing_phase!("Prepare replacements");
        let indices = InputObject::replacement_indices(
            &self.objects,
            self.linker.file_system.as_ref(),
            paths,
        )?;
        let mut inputs = Vec::with_capacity(indices.len());

        for (index, path) in indices {
            let file_id = self.objects[index].current_file_id;
            let preferred = self.release_object_allocations(file_id, clear_ranges)?;
            inputs.push((index, path, preferred));
        }

        let mut replacements = Vec::new();

        for (index, path, preferred) in inputs {
            replacements.push(self.prepare_replacement(index, &path, preferred)?);
        }

        Ok(replacements)
    }

    fn release_object_allocations(
        &mut self,
        file_id: FileId,
        clear_ranges: &mut Vec<Allocation>,
    ) -> Result<HashMap<PartId, u64>> {
        let FileLayout::Object(object) = self.linked.layout().file_layout(file_id) else {
            unreachable!("Direct input must have an object layout");
        };

        self.frames.release(object, &mut self.runtime_relocations);

        Ok(self.free.release_for_replacement(
            object_allocations(object, self.linked.layout())?,
            clear_ranges,
        ))
    }

    fn prepare_replacement(
        &mut self,
        index: usize,
        path: &Path,
        preferred: HashMap<PartId, u64>,
    ) -> Result<PreparedReplacement<'data, F::Input>> {
        let input_object = &mut self.objects[index];
        let layout = self.linked.layout();

        let FileLayout::Object(object) = layout.file_layout(input_object.current_file_id) else {
            unreachable!("Direct input must have an object layout");
        };

        if input_object.state.is_none() {
            input_object.state = Some(ObjectState::capture(object, layout).with_context(|| {
                format!(
                    "Object `{}` cannot be replaced",
                    input_object.path.display()
                )
            })?);
        }

        let state = input_object.state.as_mut().unwrap();
        let (input, _) = self.linker.file_system.open_input(path, false)?;
        let modifiers = object.input.file.modifiers;

        let input: &crate::input_data::InputFile<F::Input> =
            self.linker
                .inputs_arena
                .alloc(crate::input_data::InputFile::replacement(
                    path.to_path_buf(),
                    input,
                    modifiers,
                ));

        let prepare = || {
            let input_ref = input.input_ref();
            let header = elf::FileHeader64::<LittleEndian>::parse(input_ref.data)?;

            ensure!(
                header.e_type(LittleEndian) == elf::ET_REL
                    && header.e_machine(LittleEndian) == elf::EM_X86_64,
                "Replacement must be an x86-64 ELF relocatable object"
            );

            let object = File::<Class64>::parse_bytes(input_ref.data, false)?;

            let prepared = state.prepare(
                &object,
                input_ref,
                self.linked.layout(),
                &self.section_rules,
                &mut SectionAllocator {
                    free: &mut self.free,
                    preferred,
                },
            )?;

            Ok((
                ParsedInputObject {
                    input: input_ref,
                    object,
                    modifiers,
                },
                prepared,
            ))
        };

        let (parsed, prepared) = prepare()
            .with_context(|| format!("Unsupported replacement for `{}`", path.display()))?;

        Ok(PreparedReplacement {
            input_index: index,
            input,
            parsed,
            prepared,
        })
    }

    fn register_replacement_symbols(
        &mut self,
        replacements: Vec<PreparedReplacement<'data, F::Input>>,
    ) -> Result<Vec<RegisteredReplacement<'data>>> {
        timing_phase!("Register and resolve replacement symbols");

        let replacements = replacements
            .into_iter()
            .map(|replacement| {
                replacement.register_symbols(&mut self.linked, &self.references.names)
            })
            .collect::<Result<Vec<_>>>()?;

        for replacement in &replacements {
            replacement.resolve_globals(self.linked.layout_mut())?;
        }

        Ok(replacements)
    }

    fn remove_globals(
        &mut self,
        removed: &HashSet<SymbolId>,
        clear_ranges: &mut Vec<Allocation>,
    ) -> Result {
        timing_phase!("Remove global definitions");

        for &id in removed {
            validate_global_removal(self.linked.layout(), id)?;
            let layout = self.linked.layout_mut();
            let name = layout.symbol_db.symbol_name(id)?;

            layout
                .symbol_db
                .remove_symbol_names(&crate::elf::RawSymbolName::parse(name.bytes()), id);

            let previous = layout.symbol_resolutions.replace(id, None);
            self.symbol_sizes.remove(&id);

            let Some(resolution) = previous else {
                continue;
            };

            for (part, address, capacity) in [
                (part_id::GOT, resolution.format_specific.got_address, 8),
                (
                    part_id::PLT_GOT,
                    resolution.format_specific.plt_address,
                    crate::elf::plt_entry_size(Architecture::X86_64) as usize,
                ),
            ] {
                let Some(address) = address else {
                    continue;
                };

                let output = layout.section_part_layouts.get(part);
                let address = address.get();
                let allocation = Allocation {
                    address,
                    file_offset: Some(
                        output.file_offset + usize::try_from(address - output.mem_offset)?,
                    ),
                    capacity,
                    attributes: SectionAttributes {
                        flags: layout
                            .output_sections
                            .section_flags(part.output_section_id::<Elf64>()),
                        section_type: elf::SHT_PROGBITS,
                    },
                };

                self.free.release(part, allocation);
                clear_ranges.push(allocation);
            }
        }

        Ok(())
    }

    fn update_global_resolutions(
        &mut self,
        replacements: &[RegisteredReplacement<'data>],
    ) -> Vec<GlobalUpdate> {
        let mut generated_updates = Vec::new();

        timing_phase!("Update global resolutions");

        for replacement in replacements {
            for update in &replacement.prepared.globals {
                if update.address_changed || update.size_changed {
                    generated_updates.push(*update);
                }

                crate::incremental::update_global_resolution(
                    self.linked.layout_mut(),
                    &mut self.symbol_sizes,
                    update.symbol_id,
                    update.address,
                    update.size,
                );
            }
        }

        generated_updates
    }

    fn dependent_writes(
        &self,
        updates: &[GlobalUpdate],
        removed: &HashSet<SymbolId>,
    ) -> Result<Vec<ObjectWrite>> {
        self.references.dependent_writes(
            self.linked.layout(),
            updates.iter().map(|update| update.symbol_id),
            removed,
            |object, index, layout| {
                if matches!(object.sections[index.0], SectionSlot::FrameData(_)) {
                    self.frames.destination(object.file_id, index)
                } else {
                    dependent_section_destination(object, index, layout)
                }
            },
        )
    }

    fn prepare_replacement_relocations(
        &self,
        replacements: &mut [RegisteredReplacement<'data>],
        removed: &HashSet<SymbolId>,
    ) -> Result {
        timing_phase!("Prepare replacement relocations");

        for replacement in replacements {
            replacement
                .prepared
                .prepare_relocations(
                    &replacement.object.parsed.object,
                    replacement.object.parsed.input,
                    replacement.object.symbol_id_range,
                    self.linked.layout(),
                    removed,
                )
                .with_context(|| {
                    format!(
                        "Unsupported replacement for `{}`",
                        replacement.object.parsed.input
                    )
                })?;
        }

        Ok(())
    }

    fn allocate_new_table_entries(
        &mut self,
        replacements: &[RegisteredReplacement<'data>],
    ) -> Result<Vec<SymbolId>> {
        let mut symbols_with_new_entries = Vec::new();

        for &(id, needed) in replacements
            .iter()
            .flat_map(|r| &r.prepared.table_entry_requests)
        {
            let layout = self.linked.layout_mut();
            let mut resolution = *layout.symbol_resolutions.get(id).unwrap();

            for (flag, part, size, address) in [
                (
                    ValueFlags::GOT,
                    part_id::GOT,
                    8,
                    &mut resolution.format_specific.got_address,
                ),
                (
                    ValueFlags::PLT,
                    part_id::PLT_GOT,
                    crate::elf::plt_entry_size(Architecture::X86_64) as usize,
                    &mut resolution.format_specific.plt_address,
                ),
            ] {
                if !needed.contains(flag) || address.is_some() {
                    continue;
                }

                let allocation = self
                    .free
                    .allocate(
                        part,
                        size,
                        part.alignment(&layout.output_sections),
                        SectionAttributes {
                            flags: layout
                                .output_sections
                                .section_flags(part.output_section_id::<Elf64>()),
                            section_type: elf::SHT_PROGBITS,
                        },
                        None,
                    )
                    .with_context(|| {
                        format!(
                            "Missing retained allocation: {flag} capacity exhausted for `{}`",
                            layout.symbol_db.symbol_name_for_display(id)
                        )
                    })?;

                *address = NonZeroU64::new(allocation.address);

                symbols_with_new_entries.push(id);
            }

            resolution.flags |= needed;
            layout.symbol_resolutions.replace(id, Some(resolution));
            layout.per_symbol_flags.set_flag(id, needed);
        }

        symbols_with_new_entries.sort_unstable();
        symbols_with_new_entries.dedup();

        Ok(symbols_with_new_entries)
    }

    fn register_replacement_objects(
        &mut self,
        replacements: Vec<RegisteredReplacement<'data>>,
        writes: &mut Vec<ObjectWrite>,
    ) -> Result<Vec<(FileId, FileId)>> {
        timing_phase!("Register replacement objects");
        let mut replaced_objects = Vec::new();

        for replacement in replacements {
            let input = &mut self.objects[replacement.input_index];
            let path = replacement.object.parsed.input.file.filename.to_path_buf();
            let mut write = replacement.register(&mut self.linked)?;
            input.path = path;
            input.current_file_id = write.file_id;
            replaced_objects.push((input.original_file_id, write.file_id));

            let FileLayout::Object(object) = self.linked.layout().file_layout(write.file_id) else {
                unreachable!();
            };

            self.frames.allocate(object, &mut write)?;

            let references = ObjectReferences::new(object, self.linked.layout())?;
            self.references.add_object(write.file_id, references);
            writes.push(write);
        }

        Ok(replaced_objects)
    }

    fn write_objects(
        &self,
        writes: &[ObjectWrite],
        output: &mut [u8],
        runtime_relocations: &mut RuntimeRelocations,
    ) -> Result {
        timing_phase!("Write incremental sections");
        let layout = self.linked.layout();
        let mut relocations = Vec::new();

        for write in writes {
            let FileLayout::Object(object) = layout.file_layout(write.file_id) else {
                unreachable!()
            };

            for (index, range) in &write.destinations {
                if matches!(object.sections[index.0], SectionSlot::FrameData(_)) {
                    continue;
                }

                let bytes = output
                    .get_mut(range.clone())
                    .context("Incremental output allocation is outside the output")?;

                crate::elf_writer::write_fixed_section::<Class64, ElfX86_64>(
                    object,
                    layout,
                    *index,
                    &self.symbol_sizes,
                    bytes,
                    &mut relocations,
                )
                .with_context(|| format!("Failed to update `{}`", object.input))?;
            }
        }

        for relocation in relocations {
            runtime_relocations.insert(relocation)?;
        }

        Ok(())
    }
}

fn dependent_section_destination(
    object: &ObjectLayout<Elf64>,
    index: SectionIndex,
    layout: &Layout<Elf64>,
) -> Result<Range<usize>> {
    let header = object.object.section(index)?;
    let name = object.object.section_name(index)?;
    let context = || format!("Unsupported dependent section in {}", object.input);
    validate_allocated_section(name, header).with_context(context)?;

    ensure!(
        header.sh_type(LittleEndian) == elf::SHT_PROGBITS,
        "Unsupported dependent NOBITS section in {}",
        object.input
    );

    let (_, allocation) =
        section_allocation(object, index, header, layout).with_context(context)?;

    let start = allocation
        .file_offset
        .expect("PROGBITS section has a file offset");

    Ok(start..start + allocation.capacity)
}

fn validate_incremental_args(args: &ElfArgs) -> Result {
    ensure!(
        args.architecture() == Architecture::X86_64,
        "Incremental linking requires x86-64"
    );

    ensure!(
        !matches!(
            args.common.file_write_mode,
            Some(FileWriteMode::BufferThenWrite)
        ),
        "Incremental linking does not support --no-mmap-output-file"
    );

    ensure!(
        matches!(args.strip, Strip::All | Strip::Debug),
        "Incremental linking requires --strip-all or --strip-debug"
    );

    ensure!(
        !args.gc_sections,
        "Incremental linking requires --no-gc-sections"
    );

    ensure!(
        args.icf == IcfMode::None,
        "Incremental linking requires --icf=none (default)"
    );

    ensure!(
        matches!(args.build_id, BuildIdOption::None),
        "Incremental linking requires --build-id=none"
    );

    ensure!(
        args.wrap.is_empty() && args.defsym.is_empty() && args.version_script_path.is_none(),
        "Incremental linking does not support wrapping, --defsym or version scripts"
    );

    ensure!(
        args.plugin_path.is_none(),
        "Incremental linking does not support LTO plugins"
    );

    ensure!(
        !args.is_relr_enabled(),
        "Incremental linking does not support RELR packing"
    );

    ensure!(
        !args.emit_relocs(),
        "Incremental linking does not support --emit-relocs"
    );

    ensure!(
        !args.common.write_layout && !args.common.write_trace && args.dependency_file.is_none(),
        "Incremental linking does not support auxiliary layout, trace or dependency output"
    );

    Ok(())
}

struct ObjectState {
    comdat_selection: ComdatSelection,
    globals: HashMap<Vec<u8>, Global>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Global {
    address: u64,
    size: u64,
    info: elf::SymbolInfo,
    other: elf::SymbolOther,
    absolute: bool,
}

#[derive(Clone, Copy)]
struct GlobalUpdate {
    symbol_id: SymbolId,
    address: u64,
    size: u64,
    address_changed: bool,
    size_changed: bool,
}

impl ObjectState {
    fn capture(object: &ObjectLayout<Elf64>, layout: &Layout<Elf64>) -> Result<Self> {
        validate_sections(object.object, &object.section_groups)?;
        let state = Self {
            comdat_selection: ComdatSelection::capture(object)?,
            globals: Self::globals(
                object.object,
                &object.section_resolutions,
                &object.section_groups,
            )?,
        };

        validate_original_symbols(object, layout)?;

        Ok(state)
    }

    fn globals(
        object: &File<Class64>,
        section_resolutions: &[SectionResolution],
        section_groups: &ObjectSectionGroups,
    ) -> Result<HashMap<Vec<u8>, Global>> {
        let mut globals = HashMap::new();

        for (index, symbol) in object.symbols.enumerate() {
            if object
                .symbol_section(symbol, index)?
                .is_some_and(|section| section_groups.is_discarded(section))
            {
                continue;
            }

            validate_symbol_attributes(object, symbol)?;

            if symbol.st_bind() == elf::STB_LOCAL || symbol.is_undefined(LittleEndian) {
                continue;
            }

            let name = object.symbol_name(symbol)?;
            let address = defined_symbol_value::<Elf64>(object, index, section_resolutions)?;

            ensure!(
                globals
                    .insert(
                        name.to_owned(),
                        Global {
                            address,
                            size: symbol.st_size(LittleEndian),
                            info: symbol.st_info(),
                            other: symbol.st_other(),
                            absolute: symbol.is_absolute(LittleEndian),
                        }
                    )
                    .is_none(),
                "Duplicate global symbol `{}`",
                String::from_utf8_lossy(name)
            );
        }

        Ok(globals)
    }

    fn prepare<'data>(
        &mut self,
        object: &File<'data, Class64>,
        input: InputRef<'data>,
        layout: &Layout<'data, Elf64>,
        section_rules: &SectionRules,
        allocator: &mut SectionAllocator,
    ) -> Result<PreparedObject<'data>> {
        let section_groups = self.comdat_selection.restore::<Elf64>(object)?;
        validate_sections(object, &section_groups)?;
        let mut prepared = PreparedObject::new(object)?;
        prepared.section_groups = section_groups;

        prepared.prepare_sections(object, input, layout, section_rules, allocator)?;

        self.prepare_global_updates(object, layout, &mut prepared)?;
        Ok(prepared)
    }

    fn prepare_global_updates(
        &mut self,
        object: &File<Class64>,
        layout: &Layout<Elf64>,
        prepared: &mut PreparedObject,
    ) -> Result {
        let globals = Self::globals(
            object,
            &prepared.section_resolutions,
            &prepared.section_groups,
        )?;

        for (name, original) in &self.globals {
            let symbol_id = layout
                .symbol_db
                .get(
                    &PreHashedSymbolName::from_raw(&crate::elf::RawSymbolName::parse(name)),
                    true,
                )
                .context("Missing retained global definition")?;

            let symbol_id = layout.symbol_db.definition(symbol_id);

            let Some(updated) = globals.get(name) else {
                prepared.removed_globals.push(symbol_id);
                continue;
            };

            ensure!(
                updated.info == original.info
                    && updated.other == original.other
                    && updated.absolute == original.absolute,
                "Global symbol `{}` changed attributes",
                String::from_utf8_lossy(name)
            );

            prepared.globals.push(GlobalUpdate {
                symbol_id,
                address: updated.address,
                size: updated.size,
                address_changed: original.address != updated.address,
                size_changed: original.size != updated.size,
            });
        }

        for (index, symbol) in object.symbols.enumerate() {
            if symbol.st_bind() == elf::STB_LOCAL || symbol.is_undefined(LittleEndian) {
                continue;
            }

            let name = object.symbol_name(symbol)?;

            if let Some(&global) = globals.get(name)
                && !self.globals.contains_key(name)
            {
                prepared.new_globals.push((index, global));
            }
        }

        self.globals = globals;
        Ok(())
    }
}

fn validate_symbol_attributes(object: &File<Class64>, symbol: &Sym) -> Result {
    ensure!(
        matches!(
            symbol.st_type(),
            elf::STT_NOTYPE | elf::STT_OBJECT | elf::STT_FUNC | elf::STT_SECTION | elf::STT_FILE
        ) || (symbol.st_type() == elf::STT_TLS && symbol.is_undefined(LittleEndian)),
        "Unsupported symbol type for `{}`",
        String::from_utf8_lossy(object.symbol_name(symbol)?)
    );

    ensure!(
        matches!(
            symbol.st_bind(),
            elf::STB_LOCAL | elf::STB_GLOBAL | elf::STB_WEAK
        ),
        "Unsupported symbol binding"
    );

    ensure!(
        !symbol.is_common(LittleEndian),
        "Common symbols are not supported"
    );

    Ok(())
}

fn validate_original_symbols(object: &ObjectLayout<Elf64>, layout: &Layout<Elf64>) -> Result {
    for (index, symbol) in object.object.symbols.enumerate() {
        if object
            .object
            .symbol_section(symbol, index)?
            .is_some_and(|section| object.section_groups.is_discarded(section))
        {
            continue;
        }

        if symbol.st_bind() != elf::STB_LOCAL && !symbol.is_undefined(LittleEndian) {
            let id = object.symbol_id_range.input_to_id(index);

            ensure!(
                layout.symbol_db.is_canonical(id),
                "Object contains an overridden symbol definition"
            );
        }

        if symbol.st_bind() == elf::STB_LOCAL {
            let id = object.symbol_id_range.input_to_id(index);

            ensure!(
                layout.local_symbol_resolution(id).is_none_or(|resolution| {
                    resolution.format_specific.got_address.is_none()
                        && resolution.format_specific.plt_address.is_none()
                }),
                "Local symbol `{}` has retained GOT/PLT entries",
                String::from_utf8_lossy(object.object.symbol_name(symbol)?)
            );
        }

        if symbol.st_bind() == elf::STB_LOCAL
            && object.object.symbol_name(symbol)?
                == layout.symbol_db.entry_symbol_name().unwrap_or_default()
        {
            bail!("Local entry symbols are not supported");
        }
    }

    Ok(())
}

fn validate_generated_symbol_change(layout: &Layout<Elf64>, id: SymbolId) -> Result {
    let flags = layout.flags_for_symbol(id);
    let resolution = layout.merged_symbol_resolution(id);

    ensure!(
        !flags.intersects(
            ValueFlags::EXPORT_DYNAMIC | ValueFlags::COPY_RELOCATION | ValueFlags::CANONICAL_PLT
        ) && resolution.is_none_or(|r| r.dynamic_symbol_index.is_none()),
        "Cannot change `{}`: symbol has unsupported generated references",
        layout.symbol_db.symbol_name_for_display(id)
    );

    Ok(())
}

fn validate_init_fini_change(layout: &Layout<Elf64>, id: SymbolId) -> Result {
    for name in [&layout.args().init, &layout.args().fini]
        .into_iter()
        .flatten()
    {
        if let Some(target) = layout.symbol_db.get(
            &PreHashedSymbolName::from_raw(&crate::elf::RawSymbolName::parse(name.as_bytes())),
            true,
        ) {
            ensure!(
                layout.symbol_db.definition(target) != id,
                "Cannot change `{name}`: symbol is used by -init or -fini"
            );
        }
    }

    Ok(())
}

fn validate_global_removal(layout: &Layout<Elf64>, id: SymbolId) -> Result {
    validate_generated_symbol_change(layout, id)?;
    validate_init_fini_change(layout, id)?;

    ensure!(
        layout
            .prelude()
            .entry_symbol_id
            .is_none_or(|entry| layout.symbol_db.definition(entry) != id),
        "Cannot remove `{}`: symbol is the entry point",
        layout.symbol_db.symbol_name_for_display(id)
    );

    if let Some(resolution) = layout.merged_symbol_resolution(id)
        && resolution.format_specific.got_address.is_some()
    {
        let flags = layout.flags_for_symbol(id);

        ensure!(
            !flags.needs_tls_got()
                && matches!(
                    crate::elf::got_relocation_kind(
                        flags,
                        layout.symbol_db.output_kind,
                        false,
                        layout.args()
                    ),
                    crate::elf::GotRelocationKind::None | crate::elf::GotRelocationKind::Relative
                ),
            "Cannot remove `{}`: GOT entry requires a runtime relocation",
            layout.symbol_db.symbol_name_for_display(id)
        );
    }

    Ok(())
}

fn validate_sections(object: &File<Class64>, groups: &ObjectSectionGroups) -> Result {
    for (index, section) in object.enumerate_sections().skip(1) {
        if groups.is_discarded(index) {
            continue;
        }

        let name = object.section_name(index)?;
        let flags = section.sh_flags(LittleEndian);
        let kind = section.sh_type(LittleEndian);

        if flags.contains(elf::SHF_ALLOC) {
            validate_allocated_section(name, section)?;
        } else {
            ensure!(
                matches!(
                    kind,
                    elf::SHT_NULL
                        | elf::SHT_SYMTAB
                        | elf::SHT_STRTAB
                        | elf::SHT_RELA
                        | elf::SHT_CREL
                        | elf::SHT_GROUP
                ) || ((name == b".comment" || name.starts_with(b".debug_"))
                    && kind == elf::SHT_PROGBITS)
                    || (name == b".note.GNU-stack"
                        && flags.0 == 0
                        && section.sh_size(LittleEndian) == 0),
                "Unsupported non-allocated section `{}`",
                String::from_utf8_lossy(name)
            );
        }
    }

    Ok(())
}

fn validate_allocated_section(name: &[u8], section: &crate::elf::SectionHeader<Class64>) -> Result {
    let flags = section.sh_flags(LittleEndian);
    let supported_type = if name == b".eh_frame" {
        matches!(
            section.sh_type(LittleEndian),
            elf::SHT_PROGBITS | elf::SHT_X86_64_UNWIND
        )
    } else {
        matches!(
            section.sh_type(LittleEndian),
            elf::SHT_PROGBITS | elf::SHT_NOBITS
        )
    };

    ensure!(
        flags.contains(elf::SHF_ALLOC)
            && supported_type
            && flags.0
                & !(elf::SHF_ALLOC
                    | elf::SHF_WRITE
                    | elf::SHF_EXECINSTR
                    | elf::SHF_GROUP
                    | elf::SHF_MERGE
                    | elf::SHF_STRINGS)
                    .0
                == 0
            && !matches!(
                name,
                b".sframe" | b".init" | b".fini" | b".ctors" | b".dtors"
            ),
        "Unsupported allocated section `{}`",
        String::from_utf8_lossy(name)
    );

    Ok(())
}

struct PreparedObject<'data> {
    section_groups: ObjectSectionGroups<'data>,
    relocations: object::read::elf::RelocationSections,
    section_resolutions: Vec<SectionResolution>,
    sections: Vec<SectionSlot>,
    parts: Vec<PartId>,
    destinations: Vec<(SectionIndex, Range<usize>)>,
    resolutions: Vec<Option<Resolution<Elf64>>>,
    globals: Vec<GlobalUpdate>,
    new_globals: Vec<(SymbolIndex, Global)>,
    removed_globals: Vec<SymbolId>,
    table_entry_requests: Vec<(SymbolId, ValueFlags)>,
}

impl<'data> PreparedObject<'data> {
    fn new(object: &File<'data, Class64>) -> Result<Self> {
        Ok(Self {
            section_groups: Default::default(),
            relocations: object.parse_relocations()?,
            section_resolutions: vec![SectionResolution::none(); object.num_sections()],
            sections: vec![SectionSlot::Discard; object.num_sections()],
            parts: vec![crate::part_id::UNMAPPED; object.num_sections()],
            destinations: Vec::new(),
            resolutions: vec![None; object.num_symbols()],
            globals: Vec::new(),
            new_globals: Vec::new(),
            removed_globals: Vec::new(),
            table_entry_requests: Vec::new(),
        })
    }

    fn prepare_sections(
        &mut self,
        object: &File<Class64>,
        input: InputRef,
        layout: &Layout<Elf64>,
        section_rules: &SectionRules,
        allocator: &mut SectionAllocator,
    ) -> Result {
        let file = Some(SectionRuleInput::new(input));

        for (index, section) in object.enumerate_sections() {
            if !section.sh_flags(LittleEndian).contains(elf::SHF_ALLOC)
                || self.section_groups.is_discarded(index)
            {
                continue;
            }

            let name = object.section_name(index)?;
            let size = section.sh_size(LittleEndian);

            let section_id = match section_rules.lookup::<Elf64>(name, file, section) {
                SectionRuleOutcome::EhFrame => {
                    self.sections[index.0] = SectionSlot::FrameData(index);
                    self.parts[index.0] = part_id::EH_FRAME;
                    continue;
                }
                SectionRuleOutcome::Section(info) if !info.sort_kind.is_sorted() => {
                    Some(info.section_id)
                }
                SectionRuleOutcome::Custom | SectionRuleOutcome::CustomKeep => layout
                    .output_sections
                    .custom_identity_to_id(Elf64::section_identity(
                        object,
                        SectionName(name),
                        section,
                    )),
                _ => bail!(
                    "Unsupported allocated section `{}`",
                    String::from_utf8_lossy(name)
                ),
            };

            if size == 0 && section_id.is_none() {
                continue;
            }

            let section_id = section_id.with_context(|| {
                format!(
                    "No retained output section for `{}`",
                    String::from_utf8_lossy(name)
                )
            })?;

            let alignment = Alignment::new(section.sh_addralign(LittleEndian).max(1))?;

            let part = section_id.part_id::<Elf64>(alignment);

            let loaded = Section { size };
            let Some(allocation) = allocator.allocate(
                SectionAllocationRequest {
                    size,
                    attributes: SectionAttributes::from_header(section),
                    file_backed: section.sh_type(LittleEndian) != elf::SHT_NOBITS,
                },
                name,
                part,
                alignment,
                layout,
            )?
            else {
                continue;
            };

            let address = allocation.address;
            let capacity = allocation.capacity;
            self.section_resolutions[index.0] = SectionResolution::at(address);
            self.sections[index.0] = SectionSlot::Loaded(loaded);
            self.parts[index.0] = part;

            if let Some(file_offset) = allocation.file_offset {
                let start = file_offset;
                self.destinations.push((index, start..start + capacity));
            } else {
                ensure!(
                    object
                        .relocations(index, &self.relocations)?
                        .num_relocations()
                        == 0,
                    "Relocations in NOBITS sections are not supported"
                );
            }
        }

        Ok(())
    }

    fn register_new_globals(
        &self,
        object: &SequencedInputObject<'data, Elf64>,
        layout: &mut Layout<'data, Elf64>,
        references: &NameReferences,
    ) -> Result {
        for &(index, _) in &self.new_globals {
            let symbol = object.parsed.object.symbol(index)?;
            let name = object.parsed.object.symbol_name(symbol)?;
            let id = object.symbol_id_range.input_to_id(index);
            let flags = layout.flags_for_symbol(id);

            if let Some(mode) =
                crate::layout::export_symbols_mode(&layout.symbol_db, &object.parsed.input)
            {
                ensure!(
                    !crate::layout::can_export_global_def(
                        &layout.symbol_db,
                        crate::platform::Symbol::visibility(symbol),
                        id,
                        flags,
                        mode,
                    ),
                    "New global `{}` requires a dynamic export",
                    String::from_utf8_lossy(name)
                );
            }

            let parsed_name = crate::elf::RawSymbolName::parse(name);

            layout
                .symbol_db
                .insert_new_symbol(&parsed_name, id)
                .with_context(|| {
                    format!("Unsupported replacement for `{}`", object.parsed.input)
                })?;

            ensure!(
                !references.references_definition(&parsed_name),
                "New global `{parsed_name}` conflicts with a retained undefined reference"
            );

            for target in [
                layout.symbol_db.entry_symbol_name(),
                layout.args().init.as_deref().map(str::as_bytes),
                layout.args().fini.as_deref().map(str::as_bytes),
            ]
            .into_iter()
            .flatten()
            {
                let target =
                    PreHashedSymbolName::from_raw(&crate::elf::RawSymbolName::parse(target));

                ensure!(
                    layout.symbol_db.get(&target, true) != Some(id),
                    "New global `{}` is used by the entry point, -init or -fini",
                    String::from_utf8_lossy(name)
                );
            }
        }

        Ok(())
    }

    fn resolve_locals_for_symtab(
        &mut self,
        object: &SequencedInputObject<'data, Elf64>,
        layout: &Layout<'data, Elf64>,
    ) -> Result {
        if layout.args().should_strip_all() {
            return Ok(());
        }

        for (index, symbol) in object.parsed.object.symbols.enumerate() {
            if symbol.st_bind() != elf::STB_LOCAL {
                continue;
            }

            let id = object.symbol_id_range.input_to_id(index);
            let flags = layout.flags_for_symbol(id);

            if crate::layout::SymbolCopyInfo::new(
                &object.parsed.object,
                index,
                symbol,
                id,
                &layout.symbol_db,
                flags,
                &self.sections,
            )
            .is_none()
            {
                continue;
            }

            let value = defined_symbol_value::<Elf64>(
                &object.parsed.object,
                index,
                &self.section_resolutions,
            )?;

            self.resolutions[index.0] = Some(Resolution::new(value, flags | ValueFlags::DIRECT));
        }

        Ok(())
    }

    fn prepare_relocations(
        &mut self,
        object: &File<'data, Class64>,
        input: InputRef<'data>,
        symbol_id_range: SymbolIdRange,
        layout: &Layout<'data, Elf64>,
        removed: &HashSet<SymbolId>,
    ) -> Result {
        for (index, section) in object.enumerate_sections() {
            let size = match self.sections[index.0] {
                SectionSlot::Loaded(loaded) => loaded.size,
                SectionSlot::FrameData(_) => section.sh_size(LittleEndian),
                _ => continue,
            };

            RetainedRelocations::new(
                object,
                index,
                &self.sections,
                &self.section_resolutions,
                &self.relocations,
            )?
                .for_each(|relocation| {
                    let raw = relocation.raw_type();

                    if raw == elf::R_X86_64_NONE {
                        return Ok(RelocationModifier::Normal);
                    }

                    let symbol_index = relocation.symbol().context("Relocation has no symbol")?;
                    let symbol = object.symbol(symbol_index)?;
                    let definition = layout
                        .symbol_db
                        .definition(symbol_id_range.input_to_id(symbol_index));

                    ensure!(
                        !removed.contains(&definition),
                        "Cannot remove `{}`: referenced by section `{}` in {input}",
                        String::from_utf8_lossy(object.symbol_name(symbol)?),
                        object.section_display_name(index),
                    );

                    let (resolution, flags) = self.resolve_relocation_target(
                        object,
                        input,
                        layout,
                        symbol_index,
                        definition,
                    )?;

                    let mut classified =
                        crate::elf::classify_symbol_relocation::<Class64, ElfX86_64, _>(
                            object,
                            &relocation,
                            section,
                            layout.args(),
                            layout.symbol_db.output_kind,
                            flags,
                        )?;

                    crate::elf::relocation_requirements::<Class64, ElfX86_64, _, _>(
                        layout.args(),
                        layout.symbol_db.output_kind,
                        section,
                        false,
                        &mut classified,
                        || {
                            String::from_utf8_lossy(object.symbol_name(symbol).unwrap_or_default())
                                .into_owned()
                        },
                        || {
                            format!(
                                "Symbol `{}` (index {}) in {input}",
                                String::from_utf8_lossy(
                                    object.symbol_name(symbol).unwrap_or_default()
                                ),
                                symbol_index.0,
                            )
                        },
                        |requirement| validate_relocation_requirement(layout, raw, requirement),
                    )?;

                    if let Some(needed) = required_new_table_entries(
                        object,
                        symbol,
                        layout,
                        resolution,
                        flags,
                        classified.flags_to_add,
                    )? {
                        self.table_entry_requests.push((definition, needed));
                    }

                    ensure!(relocation.offset() <= size, "Relocation outside section");

                    Ok(classified.next_modifier)
                })?;
        }

        Ok(())
    }

    fn resolve_relocation_target(
        &mut self,
        object: &File<'data, Class64>,
        input: InputRef<'data>,
        layout: &Layout<'data, Elf64>,
        symbol_index: SymbolIndex,
        definition: SymbolId,
    ) -> Result<(Resolution<Elf64>, ValueFlags)> {
        let symbol = object.symbol(symbol_index)?;

        let reference_flags =
            layout
                .symbol_db
                .replacement_symbol_flags(object, input.lib_name(), symbol);

        let (resolution, mut flags) = if symbol.st_bind() == elf::STB_LOCAL {
            let value =
                defined_symbol_value::<Elf64>(object, symbol_index, &self.section_resolutions)?;
            let resolution = Resolution::new(value, reference_flags | ValueFlags::DIRECT);
            self.resolutions[symbol_index.0] = Some(resolution);
            (resolution, reference_flags)
        } else {
            let name = object.symbol_name(symbol)?;

            let resolution = retained_symbol_resolution(layout, definition).with_context(|| {
                format!(
                    "No retained resolution for `{}`",
                    String::from_utf8_lossy(name)
                )
            })?;

            let flags = layout.flags_for_symbol(definition);

            ensure!(
                !flags.is_dynamic() || !reference_flags.contains(ValueFlags::NON_INTERPOSABLE),
                "Non-interposable references to dynamic symbol `{}` are not supported",
                String::from_utf8_lossy(name)
            );

            (resolution, flags)
        };

        flags.merge(reference_flags);
        Ok((resolution, flags))
    }
}

fn validate_relocation_requirement(
    layout: &Layout<Elf64>,
    raw: elf::RelocationType,
    requirement: RelocationRequirement,
) -> Result {
    match requirement {
        // DF_STATIC_TLS is only emitted for shared objects.
        RelocationRequirement::StaticTls => Ok(()),
        RelocationRequirement::DynamicRelocation | RelocationRequirement::RelativeRelocation
            if layout.symbol_db.output_kind.needs_dynsym() =>
        {
            Ok(())
        }

        RelocationRequirement::Tlsld
            if layout.prelude().format_specific.tlsld_got_entry.is_some() =>
        {
            Ok(())
        }

        _ => bail!(
            "Relocation {} requires output changes beyond the replacement section",
            linker_utils::elf::x86_64_rel_type_to_string(raw)
        ),
    }
}

fn required_new_table_entries(
    object: &File<Class64>,
    symbol: &Sym,
    layout: &Layout<Elf64>,
    resolution: Resolution<Elf64>,
    flags: ValueFlags,
    flags_to_add: ValueFlags,
) -> Result<Option<ValueFlags>> {
    // A direct value or size needs no additional allocation. GOT_FOR_PLT_ENTRY only
    // requires a second slot when the symbol has a canonical PLT entry.
    let mut needed = flags_to_add - (ValueFlags::DIRECT | ValueFlags::SYMBOL_SIZE);

    if !resolution.flags.needs_canonical_plt() {
        needed.remove(ValueFlags::GOT_FOR_PLT_ENTRY);
    }

    let missing = needed - resolution.flags;
    let got_kind = crate::elf::got_relocation_kind(
        flags | needed,
        layout.symbol_db.output_kind,
        false,
        layout.args(),
    );

    if !missing.is_empty()
        && (missing - (ValueFlags::GOT | ValueFlags::PLT)).is_empty()
        && symbol.st_bind() != elf::STB_LOCAL
        && !resolution.flags.needs_tls_got()
        && !resolution.flags.needs_canonical_plt()
        && !layout.args().should_emit_got_plt_syms()
        && matches!(
            got_kind,
            crate::elf::GotRelocationKind::None
                | crate::elf::GotRelocationKind::Relative
                | crate::elf::GotRelocationKind::DynamicSymbol
        )
    {
        Ok(Some(needed))
    } else {
        ensure!(
            missing.is_empty(),
            "Missing retained allocation ({missing}) for `{}`",
            String::from_utf8_lossy(object.symbol_name(symbol)?)
        );

        Ok(None)
    }
}

fn retained_symbol_resolution(
    layout: &Layout<Elf64>,
    definition: SymbolId,
) -> Option<Resolution<Elf64>> {
    if layout.symbol_db.is_undefined(definition) {
        return None;
    }

    layout
        .merged_symbol_resolution(definition)
        .filter(|resolution| !resolution.flags.is_ifunc())
}

struct PreparedReplacement<'data, I: InputFileData> {
    input_index: usize,
    input: &'data crate::input_data::InputFile<I>,
    parsed: ParsedInputObject<'data, Elf64>,
    prepared: PreparedObject<'data>,
}

impl<'data, I: InputFileData> PreparedReplacement<'data, I> {
    fn register_symbols(
        self,
        linked: &mut LinkedOutput<'data, Elf64>,
        references: &NameReferences,
    ) -> Result<RegisteredReplacement<'data>> {
        let Self {
            input_index,
            input,
            parsed,
            prepared,
        } = self;

        linked.input_file_data.push(input.storage().unwrap());
        let object = crate::incremental::register_replacement_symbols(linked, parsed);

        prepared.register_new_globals(object, linked.layout_mut(), references)?;

        Ok(RegisteredReplacement {
            input_index,
            object,
            prepared,
        })
    }
}

struct RegisteredReplacement<'data> {
    input_index: usize,
    object: &'data SequencedInputObject<'data, Elf64>,
    prepared: PreparedObject<'data>,
}

impl<'data> RegisteredReplacement<'data> {
    fn resolve_globals(&self, layout: &mut Layout<'data, Elf64>) -> Result {
        let object = self.object;

        crate::incremental::rebind_global_definitions(object, layout)?;

        for &(index, global) in &self.prepared.new_globals {
            let id = object.symbol_id_range.input_to_id(index);
            let resolution = Resolution::new(global.address, layout.flags_for_symbol(id));
            layout.symbol_resolutions.replace(id, Some(resolution));
        }

        Ok(())
    }

    fn register(self, linked: &mut LinkedOutput<'data, Elf64>) -> Result<ObjectWrite> {
        let Self {
            object,
            mut prepared,
            ..
        } = self;

        let layout = linked.layout_mut();
        let file_id = object.file_id;

        prepared.resolve_locals_for_symtab(object, layout)?;

        layout.symbol_db.section_part_ids.extend(prepared.parts);

        for (index, resolution) in prepared.resolutions.into_iter().enumerate() {
            if resolution.is_some() {
                layout
                    .symbol_resolutions
                    .replace(object.symbol_id_range.offset_to_id(index), resolution);
            }
        }

        // The symbol-free epilogue stays last, outside the symbol database's groups.
        assert_eq!(file_id.group(), layout.group_layouts.len() - 1);

        layout.group_layouts.insert(
            file_id.group(),
            GroupLayout {
                files: vec![FileLayout::Object(ObjectLayout {
                    input: object.parsed.input,
                    file_id,
                    object: &object.parsed.object,
                    section_groups: prepared.section_groups,
                    sections: prepared.sections,
                    relocations: prepared.relocations,
                    section_resolutions: prepared.section_resolutions,
                    symbol_id_range: object.symbol_id_range,
                    section_id_range: object.section_id_range,
                    sframe_ranges: Vec::new(),
                    section_relax_deltas: Default::default(),
                    thunk_block_id: Default::default(),
                    owns_thunk_block: false,
                    erratum_sections: HashMap::new(),
                })],
                dynstr_start_offset: 0,
                strtab_start_offset: 0,
                symtab_local_start_index: 0,
                symtab_global_start_index: 0,
                mem_sizes: Default::default(),
                file_sizes: Default::default(),
                format_specific: crate::elf::GroupLayoutExt {
                    eh_frame_start_address: 0,
                },
            },
        );

        Ok(ObjectWrite {
            file_id,
            destinations: prepared.destinations,
        })
    }
}

fn write_generated_updates(
    layout: &Layout<Elf64>,
    update: &GlobalUpdate,
    output_bytes: &mut [u8],
    runtime_relocations: &mut RuntimeRelocations,
) -> Result {
    let id = update.symbol_id;
    validate_generated_symbol_change(layout, id)?;

    if !update.address_changed {
        return Ok(());
    }

    validate_init_fini_change(layout, id)?;

    if let Some(entry) = layout.prelude().entry_symbol_id
        && layout.symbol_db.definition(entry) == id
    {
        let offset = std::mem::offset_of!(elf::FileHeader64<LittleEndian>, e_entry);

        output_bytes
            .get_mut(offset..offset + 8)
            .context("Entry address is outside the output")?
            .copy_from_slice(&update.address.to_le_bytes());
    }

    write_got_update(layout, id, output_bytes, runtime_relocations)
}

fn write_got_update(
    layout: &Layout<Elf64>,
    id: SymbolId,
    output_bytes: &mut [u8],
    runtime_relocations: &mut RuntimeRelocations,
) -> Result {
    let Some(resolution) = layout.merged_symbol_resolution(id) else {
        return Ok(());
    };

    let Some(address) = resolution.format_specific.got_address else {
        return Ok(());
    };

    ensure!(
        !resolution.flags.needs_tls_got()
            && matches!(
                crate::elf::got_relocation_kind(
                    resolution.flags,
                    layout.symbol_db.output_kind,
                    false,
                    layout.args()
                ),
                crate::elf::GotRelocationKind::None
                    | crate::elf::GotRelocationKind::Relative
                    | crate::elf::GotRelocationKind::DynamicSymbol
            ),
        "Unsupported incremental GOT entry for `{}`",
        layout.symbol_db.symbol_name_for_display(id)
    );

    let mut got = [0; 8];
    let mut plt = [0; 16];
    let mut relocations = Vec::new();

    crate::elf_writer::write_fixed_got::<Class64, ElfX86_64>(
        layout,
        &resolution,
        &mut got,
        &mut plt,
        &mut relocations,
    )?;

    for relocation in relocations {
        runtime_relocations.insert(relocation)?;
    }

    write_table_entry(layout, part_id::GOT, address.get(), &got, output_bytes)?;

    if let Some(address) = resolution.format_specific.plt_address {
        write_table_entry(layout, part_id::PLT_GOT, address.get(), &plt, output_bytes)?;
    }

    Ok(())
}

fn write_table_entry(
    layout: &Layout<Elf64>,
    part: PartId,
    address: u64,
    bytes: &[u8],
    output_bytes: &mut [u8],
) -> Result {
    let output = layout.section_part_layouts.get(part);

    let offset = usize::try_from(
        address
            .checked_sub(output.mem_offset)
            .context("Invalid retained table address")?,
    )?;

    ensure!(
        offset <= output.file_size && bytes.len() <= output.file_size - offset,
        "Retained table entry exceeds its output allocation"
    );

    let offset = output.file_offset + offset;

    output_bytes
        .get_mut(offset..offset + bytes.len())
        .context("Table entry is outside output")?
        .copy_from_slice(bytes);

    Ok(())
}

impl<'data> ReferenceIndex<'data> {
    fn new(layout: &Layout<'data, Elf64>) -> Result<Self> {
        verbose_timing_phase!("Index incremental references");

        let mut references = Self::collect(layout, ObjectReferences::new)?;

        references.names.add_dynamic_undefined_references(layout)?;

        Ok(references)
    }
}

impl<'data> ObjectReferences<'data> {
    fn new(object: &ObjectLayout<'data, Elf64>, layout: &Layout<Elf64>) -> Result<Self> {
        Self::collect(object, layout, |index, symbols| {
            RetainedRelocations::new(
                object.object,
                index,
                &object.sections,
                &object.section_resolutions,
                &object.relocations,
            )?
            .for_each(|relocation| {
                if relocation.raw_type() != elf::R_X86_64_NONE
                    && let Some(symbol) = relocation.symbol()
                {
                    symbols.insert(symbol);
                }

                Ok(RelocationModifier::Normal)
            })
        })
    }
}

struct RetainedRelocations<'data> {
    relocations: RelocationList<'data, Class64>,
    frame_ranges: Option<Vec<Range<u64>>>,
}

impl<'data> RetainedRelocations<'data> {
    fn new(
        object: &File<'data, Class64>,
        index: SectionIndex,
        sections: &[SectionSlot],
        resolutions: &[SectionResolution],
        relocations: &object::read::elf::RelocationSections,
    ) -> Result<Self> {
        let frame_ranges = if matches!(sections[index.0], SectionSlot::FrameData(_)) {
            Some(crate::elf_writer::retained_frame_ranges::<
                Class64,
                crate::elf_x86_64::ElfX86_64,
            >(
                object, sections, resolutions, index, relocations
            )?)
        } else {
            None
        };

        Ok(Self {
            relocations: object.relocations(index, relocations)?,
            frame_ranges,
        })
    }

    fn for_each(
        self,
        mut process: impl FnMut(ElfCrel<Class64>) -> Result<RelocationModifier>,
    ) -> Result {
        self.relocations
            .for_each::<crate::elf_x86_64::ElfX86_64>(&[], |relocation| {
                if let Some(ranges) = &self.frame_ranges {
                    let position = ranges.partition_point(|range| range.end <= relocation.offset());

                    if !ranges
                        .get(position)
                        .is_some_and(|range| range.contains(&relocation.offset()))
                    {
                        return Ok(RelocationModifier::Normal);
                    }
                }

                process(relocation)
            })
    }
}

impl<'data> NameReferences<'data> {
    fn add_dynamic_undefined_references(&mut self, layout: &Layout<'data, Elf64>) -> Result {
        for file in layout.group_layouts.iter().flat_map(|group| &group.files) {
            let FileLayout::Dynamic(object) = file else {
                continue;
            };

            let versions = object.object.verneed_table()?;

            for (index, symbol) in object.object.symbols.enumerate() {
                if symbol.st_bind() != elf::STB_LOCAL && symbol.is_undefined(LittleEndian) {
                    self.add_name(PreHashedSymbolName::from_raw(&Elf64::raw_symbol_name(
                        object.object.symbol_name(symbol)?,
                        &versions,
                        index,
                    )));
                }
            }
        }

        Ok(())
    }

    fn references_definition(&self, name: &crate::elf::RawSymbolName) -> bool {
        let key = PreHashedSymbolName::from_raw(name);

        self.contains(key)
            || (name.is_default
                && name.version_name.is_some()
                && self.contains(PreHashedSymbolName::Unversioned(
                    UnversionedSymbolName::prehashed(name.name),
                )))
    }
}

fn reserve(
    options: Options,
    output_sections: &OutputSections<Elf64>,
    sizes: &mut OutputSectionPartMap<u64>,
) -> Result<Vec<(PartId, Range<u64>)>> {
    crate::incremental::reserve(output_sections, sizes, |part, size| {
        if !section_supports_reserve(part.output_section_id::<Elf64>()) {
            return Ok(None);
        }

        let mut capacity = options.extra_capacity(size)?;

        if part == part_id::EH_FRAME && capacity != 0 {
            capacity = capacity
                .max(16)
                .checked_next_multiple_of(4)
                .context("Incremental frame reserve overflow")?;
        }

        if part == part_id::EH_FRAME_HDR {
            capacity = capacity
                .checked_next_multiple_of(size_of::<crate::elf::EhFrameHdrEntry>() as u64)
                .context("Incremental frame header reserve overflow")?;
        }

        let capacity = if matches!(part, part_id::RELA_DYN_RELATIVE | part_id::RELA_DYN_GENERAL) {
            capacity
                .checked_next_multiple_of(size_of::<Rela>() as u64)
                .context("Incremental relocation reserve overflow")?
        } else {
            capacity
        };

        Ok(Some(capacity))
    })
}

fn section_supports_reserve(section: OutputSectionId) -> bool {
    matches!(
        section,
        output_section_id::TEXT
            | output_section_id::RODATA
            | output_section_id::DATA
            | output_section_id::BSS
            | output_section_id::GOT
            | output_section_id::PLT_GOT
            | output_section_id::RELA_DYN_RELATIVE
            | output_section_id::RELA_DYN_GENERAL
            | output_section_id::EH_FRAME
            | output_section_id::EH_FRAME_HDR
    )
}

type SectionAllocator<'a> = crate::incremental::SectionAllocator<'a, SectionAttributes>;

type FreeList = crate::incremental::FreeList<SectionAttributes>;
type Allocation = crate::incremental::Allocation<SectionAttributes>;

#[derive(Clone, Copy, PartialEq, Eq)]
struct SectionAttributes {
    flags: elf::SectionFlags,
    section_type: elf::SectionType,
}

impl SectionAttributes {
    fn from_header(section: &crate::elf::SectionHeader<Class64>) -> Self {
        Self {
            flags: elf::SectionFlags(
                section.sh_flags(LittleEndian).0
                    & !(elf::SHF_GROUP | elf::SHF_MERGE | elf::SHF_STRINGS).0,
            ),
            section_type: section.sh_type(LittleEndian),
        }
    }
}

impl FreeList {
    fn from_reserved(layout: &Layout<Elf64>, reserved: Vec<(PartId, Range<u64>)>) -> Result<Self> {
        let mut free = Self::default();

        for (part, range) in reserved {
            let output = layout.section_part_layouts.get(part);
            let section = part.output_section_id::<Elf64>();
            let nobits = section == crate::elf::output_section_id::BSS;

            free.release(
                part,
                Allocation {
                    address: output.mem_offset + range.start,
                    file_offset: if nobits {
                        None
                    } else {
                        Some(output.file_offset + usize::try_from(range.start)?)
                    },
                    capacity: usize::try_from(range.end - range.start)?,
                    attributes: SectionAttributes {
                        flags: layout.output_sections.section_flags(section),
                        section_type: if nobits {
                            elf::SHT_NOBITS
                        } else {
                            elf::SHT_PROGBITS
                        },
                    },
                },
            );
        }

        Ok(free)
    }
}

fn object_allocations(
    object: &ObjectLayout<Elf64>,
    layout: &Layout<Elf64>,
) -> Result<Vec<(PartId, Allocation)>> {
    let mut allocations = Vec::new();

    for (index, section) in object.object.enumerate_sections() {
        if !section.sh_flags(LittleEndian).contains(elf::SHF_ALLOC)
            || object.section_groups.is_discarded(index)
            || matches!(object.sections[index.0], SectionSlot::FrameData(_))
        {
            continue;
        }

        let address = object.section_resolutions[index.0].address();

        if section.sh_size(LittleEndian) == 0 && address.is_none() {
            continue;
        }

        allocations.push(section_allocation(object, index, section, layout)?);
    }

    Ok(allocations)
}

fn section_allocation(
    object: &ObjectLayout<Elf64>,
    index: SectionIndex,
    section: &elf::SectionHeader64<LittleEndian>,
    layout: &Layout<Elf64>,
) -> Result<(PartId, Allocation)> {
    crate::incremental::section_allocation(
        object,
        index,
        SectionAttributes::from_header(section),
        section.sh_type(LittleEndian) != elf::SHT_NOBITS,
        layout,
    )
}

type Rela = elf::Rela64<LittleEndian>;

#[derive(Default)]
struct RuntimeRelocations {
    offset: usize,
    slots: Vec<Rela>,
    by_address: BTreeMap<u64, usize>,
    free: BTreeSet<usize>,
    dirty: Vec<usize>,
}

impl RuntimeRelocations {
    fn new(layout: &Layout<Elf64>, output: &[u8]) -> Result<Self> {
        verbose_timing_phase!("Capture incremental runtime relocations");
        let region = layout
            .merged_section_layouts
            .get(output_section_id::RELA_DYN_RELATIVE);

        let slots = slice_from_all_bytes::<Rela>(
            &output[region.file_offset..region.file_offset + region.file_size],
        )
        .to_vec();

        let mut addresses = Vec::with_capacity(slots.len());
        let mut free = Vec::new();

        for (index, relocation) in slots.iter().enumerate() {
            if relocation.r_type(LittleEndian, false) == elf::R_X86_64_NONE {
                free.push(index);
            } else {
                addresses.push((relocation.r_offset(LittleEndian), index));
            }
        }

        let num_addresses = addresses.len();
        let by_address: BTreeMap<_, _> = addresses.into_iter().collect();

        ensure!(
            by_address.len() == num_addresses,
            "Multiple runtime relocations at one address are not supported"
        );

        Ok(Self {
            offset: region.file_offset,
            slots,
            by_address,
            free: free.into_iter().collect(),
            ..Default::default()
        })
    }

    fn release_for_update(
        &mut self,
        layout: &Layout<Elf64>,
        clear_ranges: &[Allocation],
        writes: &[ObjectWrite],
    ) {
        for allocation in clear_ranges {
            self.release(allocation.address..allocation.address + allocation.capacity as u64);
        }

        for write in writes {
            let FileLayout::Object(object) = layout.file_layout(write.file_id) else {
                unreachable!();
            };

            for (index, range) in &write.destinations {
                if matches!(object.sections[index.0], SectionSlot::FrameData(_)) {
                    continue;
                }

                let address = object.section_resolutions[index.0].address().unwrap();
                self.release(address..address + range.len() as u64);
            }
        }
    }

    fn release(&mut self, addresses: Range<u64>) {
        let removed = self
            .by_address
            .range(addresses)
            .map(|(&address, &index)| (address, index))
            .collect_vec();

        for (address, index) in removed {
            self.by_address.remove(&address);
            self.slots[index] = Rela::empty();
            self.free.insert(index);
            self.dirty.push(index);
        }
    }

    fn insert(&mut self, relocation: Rela) -> Result {
        let address = relocation.r_offset(LittleEndian);

        let index = if let Some(&index) = self.by_address.get(&address) {
            index
        } else {
            let index = self
                .free
                .pop_first()
                .context("Incremental runtime relocation capacity exhausted")?;

            self.by_address.insert(address, index);
            index
        };

        self.slots[index] = relocation;
        self.dirty.push(index);
        Ok(())
    }

    fn write(&mut self, output: &mut [u8]) -> Result {
        let end = self.offset + self.slots.len() * size_of::<Rela>();

        let slots = slice_from_all_bytes_mut::<Rela>(
            output
                .get_mut(self.offset..end)
                .context("Runtime relocation table is outside output")?,
        );

        self.dirty.sort_unstable();
        self.dirty.dedup();

        for index in self.dirty.drain(..) {
            slots[index] = self.slots[index];
        }

        Ok(())
    }
}

type Sym = elf::Sym64<LittleEndian>;

struct IncrementalSymbolTable {
    section_headers: Range<usize>,
    symtab: TableSectionRegion,
    strtab: TableSectionRegion,
    shndx: Option<TableSectionRegion>,
    symbols: Vec<SymbolSlot>,
    num_locals: usize,
    objects: HashMap<FileId, ObjectSymbolAllocation>,
    strings_len: usize,
    free_strings: RangeAllocator,
    dirty_slots: Vec<usize>,
    string_writes: Vec<(usize, Vec<u8>)>,
}

#[derive(Clone, Copy, Default)]
struct SymbolSlot {
    symbol: Sym,
    section_index: u32,
    owner: Option<SymbolSlotOwner>,
}

#[derive(Clone, Copy)]
struct SymbolSlotOwner {
    file: FileId,
    ordinal: usize,
}

#[derive(Default)]
struct ObjectSymbolAllocation {
    locals: Vec<usize>,
    globals: Vec<usize>,
    strings: Range<usize>,
}

struct TableSectionRegion {
    header: usize,
    offset: usize,
    capacity: usize,
}

impl IncrementalSymbolTable {
    fn new(layout: &Layout<Elf64>, output: &[u8], initial: InitialSymbolTable) -> Self {
        timing_phase!("Capture incremental symbol table");
        let header_layout = layout.section_part_layouts.get(part_id::SECTION_HEADERS);
        let section_headers = header_layout.file_offset..header_layout.file_end();

        let headers = slice_from_all_bytes::<elf::SectionHeader64<LittleEndian>>(
            &output[section_headers.clone()],
        );

        let region = |section| {
            let header = layout.output_sections.output_index_of_section(section)? as usize;

            Some(TableSectionRegion {
                header,
                offset: headers[header].sh_offset(LittleEndian) as usize,
                capacity: layout.merged_section_layouts.get(section).file_size,
            })
        };

        let symtab = region(output_section_id::SYMTAB_LOCAL).unwrap();
        let strtab = region(output_section_id::STRTAB).unwrap();
        let shndx = region(output_section_id::SYMTAB_SHNDX_LOCAL);

        let symbols = slice_from_all_bytes::<Sym>(
            &output[symtab.offset
                ..symtab.offset + headers[symtab.header].sh_size(LittleEndian) as usize],
        );

        let extended_section_indices = shndx.as_ref().map(|shndx| {
            slice_from_all_bytes::<object::U32<LittleEndian>>(
                &output[shndx.offset..shndx.offset + symbols.len() * 4],
            )
        });

        let mut symbols = symbols
            .iter()
            .enumerate()
            .map(|(index, &symbol)| SymbolSlot {
                symbol,
                section_index: extended_section_indices
                    .map_or(0, |indices| indices[index].get(LittleEndian)),
                owner: None,
            })
            .collect::<Vec<_>>();
        let mut objects = HashMap::new();

        for object in initial.objects.into_inner().unwrap() {
            for slots in [&object.locals, &object.globals] {
                for (ordinal, slot) in slots.clone().enumerate() {
                    symbols[slot].owner = Some(SymbolSlotOwner {
                        file: object.file,
                        ordinal,
                    });
                }
            }

            objects.insert(
                object.file,
                ObjectSymbolAllocation {
                    locals: object.locals.collect(),
                    globals: object.globals.collect(),
                    strings: object.strings,
                },
            );
        }

        let strings_len = headers[strtab.header].sh_size(LittleEndian) as usize;

        let mut table = Self {
            num_locals: headers[symtab.header].sh_info(LittleEndian) as usize,
            section_headers,
            symtab,
            strtab,
            shndx,
            symbols,
            objects,
            strings_len,
            free_strings: RangeAllocator::default(),
            dirty_slots: Vec::new(),
            string_writes: Vec::new(),
        };

        table
            .free_strings
            .release(strings_len..table.strtab.capacity);
        table
    }

    fn update(&mut self, layout: &Layout<Elf64>, replacements: &[(FileId, FileId)]) -> Result {
        timing_phase!("Patch incremental symbol table");

        for (original, _) in replacements {
            self.free_strings
                .release(self.objects[original].strings.clone());
        }

        for &(original, replacement) in replacements {
            let FileLayout::Object(object) = layout.file_layout(replacement) else {
                unreachable!()
            };

            let mut data = EncodedObjectSymbols::from_object(object, layout, self.shndx.is_some())?;
            let preferred = self.objects[&original].strings.start;
            let strings = self.allocate_strings(data.strings.len(), preferred)?;
            data.rebase_string_offsets(strings.start);
            self.string_writes.push((strings.start, data.strings));

            self.objects.get_mut(&original).unwrap().strings = strings;
            let locals = data.locals.into_iter().zip(data.local_shndx);
            self.replace_symbols(original, true, locals);
            let globals = data.globals.into_iter().zip(data.global_shndx);
            self.replace_symbols(original, false, globals);
        }

        let sym_size = self.symbols.len() * size_of::<Sym>();

        ensure!(
            sym_size <= self.symtab.capacity,
            "Incremental .symtab capacity exhausted: {sym_size} bytes required, {} bytes reserved",
            self.symtab.capacity
        );

        Ok(())
    }

    fn replace_symbols(
        &mut self,
        file: FileId,
        local: bool,
        symbols: impl ExactSizeIterator<Item = (Sym, u32)>,
    ) {
        while self.slots(file, local).len() > symbols.len() {
            self.remove_symbol_slot(file, local);
        }

        for (ordinal, (symbol, index)) in symbols.enumerate() {
            let slot = if let Some(&slot) = self.slots(file, local).get(ordinal) {
                slot
            } else {
                self.allocate_symbol_slot(file, local)
            };

            self.symbols[slot] = SymbolSlot {
                symbol,
                section_index: index,
                owner: Some(SymbolSlotOwner { file, ordinal }),
            };
            self.dirty_slots.push(slot);
        }
    }

    fn remove_symbol_slot(&mut self, file: FileId, local: bool) {
        let slot = self.slots_mut(file, local).pop().unwrap();

        if local {
            self.move_symbol(self.num_locals - 1, slot);
            self.num_locals -= 1;
            self.move_symbol(self.symbols.len() - 1, self.num_locals);
        } else {
            self.move_symbol(self.symbols.len() - 1, slot);
        }

        self.symbols.pop();
    }

    fn allocate_symbol_slot(&mut self, file: FileId, local: bool) -> usize {
        let end = self.symbols.len();
        self.symbols.push(SymbolSlot::default());

        let slot = if local {
            self.move_symbol(self.num_locals, end);
            self.num_locals += 1;
            self.num_locals - 1
        } else {
            end
        };

        self.slots_mut(file, local).push(slot);
        slot
    }

    fn slots(&self, file: FileId, local: bool) -> &[usize] {
        let contribution = &self.objects[&file];

        if local {
            &contribution.locals
        } else {
            &contribution.globals
        }
    }

    fn slots_mut(&mut self, file: FileId, local: bool) -> &mut Vec<usize> {
        let contribution = self.objects.get_mut(&file).unwrap();

        if local {
            &mut contribution.locals
        } else {
            &mut contribution.globals
        }
    }

    fn move_symbol(&mut self, source: usize, dest: usize) {
        if source == dest {
            return;
        }

        let symbol = self.symbols[source];
        self.symbols[dest] = symbol;

        if let Some(owner) = symbol.owner {
            self.slots_mut(owner.file, symbol.symbol.st_bind() == elf::STB_LOCAL)[owner.ordinal] =
                dest;
        }

        self.dirty_slots.push(dest);
    }

    fn allocate_strings(&mut self, size: usize, preferred: usize) -> Result<Range<usize>> {
        let range = self
            .free_strings
            .allocate(size, preferred)
            .with_context(|| {
                format!(
                    "Incremental .strtab capacity exhausted: no free range for {size} bytes \
                     ({} bytes reserved)",
                    self.strtab.capacity
                )
            })?;

        if size != 0 {
            self.strings_len = self.strings_len.max(range.end);
        }

        Ok(range)
    }

    fn write(&mut self, output: &mut [u8]) -> Result {
        timing_phase!("Write incremental symbol table");

        self.write_section_headers(output)?;

        for &slot in &self.dirty_slots {
            // A batch can temporarily grow the table beyond its final size.
            let Some(symbol) = self.symbols.get(slot) else {
                continue;
            };

            let start = self.symtab.offset + slot * size_of::<Sym>();
            output[start..start + size_of::<Sym>()]
                .copy_from_slice(object::bytes_of(&symbol.symbol));

            if let Some(shndx) = &self.shndx {
                let start = shndx.offset + slot * 4;
                output[start..start + 4].copy_from_slice(&symbol.section_index.to_le_bytes());
            }
        }

        for (start, strings) in &self.string_writes {
            let start = self.strtab.offset + start;
            output[start..start + strings.len()].copy_from_slice(strings);
        }

        self.dirty_slots.clear();
        self.string_writes.clear();
        Ok(())
    }

    fn write_section_headers(&self, output: &mut [u8]) -> Result {
        let headers = slice_from_all_bytes_mut::<elf::SectionHeader64<LittleEndian>>(
            output
                .get_mut(self.section_headers.clone())
                .context("Section headers are outside the output")?,
        );

        let header = &mut headers[self.symtab.header];
        header.set_size((self.symbols.len() * size_of::<Sym>()) as u64)?;
        header.set_info(u32::try_from(self.num_locals)?);
        headers[self.strtab.header].set_size(self.strings_len as u64)?;

        if let Some(shndx) = &self.shndx {
            headers[shndx.header].set_size((self.symbols.len() * size_of::<u32>()) as u64)?;
        }

        Ok(())
    }
}

#[derive(Debug, Default)]
pub(crate) struct InitialSymbolTable {
    pub(crate) objects: Mutex<Vec<InitialObjectSymbolAllocation>>,
}

#[derive(Debug)]
pub(crate) struct InitialObjectSymbolAllocation {
    pub(crate) file: FileId,
    pub(crate) locals: Range<usize>,
    pub(crate) globals: Range<usize>,
    pub(crate) strings: Range<usize>,
}

impl InitialSymbolTable {
    fn reserve(sizes: &mut OutputSectionPartMap<u64>, options: Options) -> Result {
        let capacity = |size: u64| -> Result<u64> {
            let extra = options
                .extra_capacity(size)
                .context("Incremental symbol reserve overflow")?;

            size.checked_add(extra)
                .context("Incremental symbol reserve overflow")
        };

        let symbols = sizes.get(part_id::SYMTAB_LOCAL) + sizes.get(part_id::SYMTAB_GLOBAL);

        let extra = capacity(symbols)?
            .checked_next_multiple_of(size_of::<Sym>() as u64)
            .context("Incremental symbol reserve overflow")?
            - symbols;

        sizes.increment(part_id::SYMTAB_GLOBAL, extra);

        if sizes.get(part_id::SYMTAB_SHNDX_LOCAL) != 0 {
            sizes.increment(
                part_id::SYMTAB_SHNDX_GLOBAL,
                extra / size_of::<Sym>() as u64 * 4,
            );
        }

        let strings = capacity(sizes.get(part_id::STRTAB))?;

        ensure!(
            u32::try_from(strings).is_ok(),
            "Incremental symbol strings exceed 4 GiB"
        );

        *sizes.get_mut(part_id::STRTAB) = strings;
        Ok(())
    }
}

pub(crate) fn used_section_size<C: ElfClass>(
    layout: &Layout<crate::elf::Elf<C>>,
    section: OutputSectionId,
) -> Option<u64> {
    let used = |part| {
        layout
            .group_layouts
            .iter()
            .map(|group| group.file_sizes.get(part) as u64)
            .sum::<u64>()
    };

    match section {
        output_section_id::SYMTAB_LOCAL => {
            Some(used(part_id::SYMTAB_LOCAL) + used(part_id::SYMTAB_GLOBAL))
        }

        output_section_id::SYMTAB_SHNDX_LOCAL => {
            Some(used(part_id::SYMTAB_SHNDX_LOCAL) + used(part_id::SYMTAB_SHNDX_GLOBAL))
        }

        output_section_id::STRTAB => Some(used(part_id::STRTAB)),
        _ => None,
    }
}

struct EncodedObjectSymbols {
    locals: Vec<Sym>,
    globals: Vec<Sym>,
    local_shndx: Vec<u32>,
    global_shndx: Vec<u32>,
    strings: Vec<u8>,
}

impl EncodedObjectSymbols {
    fn new(locals: usize, globals: usize, strings: usize) -> Self {
        Self {
            locals: vec![Sym::default(); locals],
            globals: vec![Sym::default(); globals],
            local_shndx: vec![0; locals],
            global_shndx: vec![0; globals],
            strings: vec![0; strings],
        }
    }

    fn rebase_string_offsets(&mut self, base: usize) {
        for symbol in self.locals.iter_mut().chain(&mut self.globals) {
            symbol
                .st_name
                .set(LittleEndian, symbol.st_name.get(LittleEndian) + base as u32);
        }
    }

    fn writer<'a>(
        &'a mut self,
        layout: &'a Layout<Elf64>,
        has_shndx: bool,
    ) -> SymbolTableWriter<'a, 'a, Class64> {
        SymbolTableWriter {
            local_entries: &mut self.locals,
            global_entries: &mut self.globals,
            output_sections: &layout.output_sections,
            strtab_writer: StrTabWriter {
                next_offset: 0,
                out: &mut self.strings,
            },
            is_dynamic: false,
            symtab_shndx_local_entries: has_shndx.then_some(self.local_shndx.as_mut_slice()),
            symtab_shndx_global_entries: has_shndx.then_some(self.global_shndx.as_mut_slice()),
        }
    }

    fn from_object<'data>(
        object: &ObjectLayout<'data, Elf64>,
        layout: &Layout<'data, Elf64>,
        has_shndx: bool,
    ) -> Result<Self> {
        let SymbolTableSizes {
            locals,
            globals,
            strings,
        } = symbol_table_sizes(object, layout)?;

        ensure!(
            u32::try_from(strings).is_ok(),
            "Incremental symbol strings exceed 4 GiB"
        );

        let mut data = Self::new(locals, globals, strings);
        let mut writer = data.writer(layout, has_shndx);

        crate::elf_writer::write_symbols(object, &mut writer, layout, |index, _| {
            (
                replacement_symbol_id(object, index, layout),
                layout.flags_for_symbol(object.symbol_id_range.input_to_id(index)),
            )
        })?;

        let used_locals = locals - writer.local_entries.len();
        let used_globals = globals - writer.global_entries.len();
        let used_strings = strings - writer.strtab_writer.out.len();
        data.locals.truncate(used_locals);
        data.globals.truncate(used_globals);
        data.local_shndx.truncate(used_locals);
        data.global_shndx.truncate(used_globals);
        data.strings.truncate(used_strings);
        Ok(data)
    }
}

fn symbol_table_sizes<'data>(
    object: &ObjectLayout<'data, Elf64>,
    layout: &Layout<'data, Elf64>,
) -> Result<SymbolTableSizes> {
    let mut sizes = SymbolTableSizes::default();

    for (index, sym) in object.object.symbols.enumerate() {
        let id = replacement_symbol_id(object, index, layout);
        let flags = layout.flags_for_symbol(object.symbol_id_range.input_to_id(index));

        if let Some(info) = SymbolCopyInfo::new(
            object.object,
            index,
            sym,
            id,
            &layout.symbol_db,
            flags,
            &object.sections,
        ) {
            sizes.add_symbol(info.name, flags.is_symtab_local(sym));
        }

        if layout.args().should_emit_got_plt_syms()
            && layout.symbol_db.is_canonical(id)
            && let Some(res) = layout.local_symbol_resolution(id)
            && res.flags.needs_got()
        {
            sizes.add_got_plt_symbols(
                layout.symbol_db.symbol_name(id)?.to_string().len(),
                res.flags.needs_plt(),
            );
        }
    }

    Ok(sizes)
}

const MINIMUM_CIE_SIZE: usize = 16;

#[derive(Debug, Default)]
pub(crate) struct InitialFrames {
    pub(crate) frames: Mutex<Vec<InitialFrame>>,
}

#[derive(Debug)]
pub(crate) struct InitialFrame {
    pub(crate) file: FileId,
    pub(crate) section: SectionIndex,
    pub(crate) address: u64,
    pub(crate) size: usize,
    pub(crate) entries: Vec<EhFrameHdrEntry>,
}

struct FrameAllocation {
    range: Range<usize>,
    entries: Vec<EhFrameHdrEntry>,
}

struct Frames {
    allocations: HashMap<(FileId, SectionIndex), FrameAllocation>,
    free: RangeAllocator,
    allocation_changed: bool,
    removed_entries: Vec<EhFrameHdrEntry>,
    file_offset: usize,
    address: u64,
}

fn eh_frame_used_size<C: ElfClass>(layout: &Layout<crate::elf::Elf<C>>) -> usize {
    layout
        .group_layouts
        .iter()
        .map(|group| group.file_sizes.get(part_id::EH_FRAME))
        .sum()
}

pub(crate) fn initialize_eh_frame_padding<C: ElfClass>(
    layout: &Layout<crate::elf::Elf<C>>,
    output: &mut [u8],
) -> Result {
    let used = eh_frame_used_size(layout);

    if output.len() > used {
        ensure!(used >= 4, "Missing incremental .eh_frame terminator");
        let end = output.len() - 4;
        write_frame_placeholder(&mut output[used - 4..end])?;
        output[end..].fill(0);
    }

    Ok(())
}

impl Frames {
    fn new(layout: &Layout<Elf64>, initial: InitialFrames) -> Result<Self> {
        let section = layout.section_layouts.get(output_section_id::EH_FRAME);
        let mut allocations = HashMap::new();

        for frame in initial.frames.into_inner().unwrap() {
            let start = usize::try_from(frame.address - section.mem_offset)?;
            ensure!(
                frame.size == 0 || frame.size >= MINIMUM_CIE_SIZE,
                "Incremental .eh_frame allocation is too small"
            );
            allocations.insert(
                (frame.file, frame.section),
                FrameAllocation {
                    range: start..start + frame.size,
                    entries: frame.entries,
                },
            );
        }

        let mut free = RangeAllocator::default();
        let used = eh_frame_used_size(layout);

        if section.file_size > used {
            free.release(used - 4..section.file_size - 4);
        }

        Ok(Self {
            allocations,
            free,
            allocation_changed: false,
            removed_entries: Vec::new(),
            file_offset: section.file_offset,
            address: section.mem_offset,
        })
    }

    fn release(&mut self, object: &ObjectLayout<Elf64>, runtime: &mut RuntimeRelocations) {
        for (index, slot) in object.sections.iter().enumerate() {
            if !matches!(slot, SectionSlot::FrameData(_)) {
                continue;
            }

            if let Some(allocation) = self
                .allocations
                .remove(&(object.file_id, SectionIndex(index)))
            {
                self.allocation_changed = true;
                self.removed_entries.extend(allocation.entries);
                runtime.release(
                    self.address + allocation.range.start as u64
                        ..self.address + allocation.range.end as u64,
                );
                self.free.release(allocation.range);
            }
        }
    }

    fn allocate(&mut self, object: &ObjectLayout<Elf64>, write: &mut ObjectWrite) -> Result {
        for (index, slot) in object.sections.iter().enumerate() {
            if !matches!(slot, SectionSlot::FrameData(_)) {
                continue;
            }

            let index = SectionIndex(index);
            let size =
                crate::elf_writer::retained_frame_ranges::<Class64, crate::elf_x86_64::ElfX86_64>(
                    object.object,
                    &object.sections,
                    &object.section_resolutions,
                    index,
                    &object.relocations,
                )?
                .iter()
                .map(|range| (range.end - range.start) as usize)
                .sum::<usize>();

            if size == 0 {
                continue;
            }

            let size = size
                .max(MINIMUM_CIE_SIZE)
                .checked_next_multiple_of(4)
                .context(".eh_frame allocation overflow")?;
            let range = self
                .free
                .allocate_with_minimum_remainder(size, 0, MINIMUM_CIE_SIZE)
                .with_context(|| {
                    format!(
                        "Incremental .eh_frame capacity exhausted for {}",
                        object.input
                    )
                })?;
            self.allocation_changed = true;
            write.destinations.push((
                index,
                self.file_offset + range.start..self.file_offset + range.end,
            ));
            self.allocations.insert(
                (object.file_id, index),
                FrameAllocation {
                    range,
                    entries: Vec::new(),
                },
            );
        }

        Ok(())
    }

    fn destination(&self, file: FileId, section: SectionIndex) -> Result<Range<usize>> {
        let allocation = self
            .allocations
            .get(&(file, section))
            .context("Missing incremental .eh_frame allocation")?;
        Ok(self.file_offset + allocation.range.start..self.file_offset + allocation.range.end)
    }

    fn write(
        &mut self,
        layout: &Layout<Elf64>,
        writes: &[ObjectWrite],
        output: &mut [u8],
        symbol_sizes: &HashMap<SymbolId, u64>,
        runtime: &mut RuntimeRelocations,
    ) -> Result {
        timing_phase!("Write incremental .eh_frame");

        if self.allocation_changed {
            for range in self.free.ranges() {
                write_frame_placeholder(
                    &mut output[self.file_offset + range.start..self.file_offset + range.end],
                )?;
            }
        }

        let mut added_entries = Vec::new();
        let mut relocations = Vec::new();

        for write in writes {
            let FileLayout::Object(object) = layout.file_layout(write.file_id) else {
                unreachable!();
            };

            for (index, range) in &write.destinations {
                if !matches!(object.sections[index.0], SectionSlot::FrameData(_)) {
                    continue;
                }

                let allocation = self
                    .allocations
                    .get_mut(&(write.file_id, *index))
                    .context("Missing incremental .eh_frame allocation")?;
                let address = self.address + allocation.range.start as u64;
                runtime.release(address..address + range.len() as u64);
                let entries = crate::elf_writer::write_fixed_eh_frame(
                    object,
                    layout,
                    *index,
                    address,
                    &mut output[range.clone()],
                    symbol_sizes,
                    &mut relocations,
                )?;

                if entries != allocation.entries {
                    self.removed_entries.append(&mut allocation.entries);
                    added_entries.extend_from_slice(&entries);
                    allocation.entries = entries;
                }
            }
        }

        for relocation in relocations {
            runtime.insert(relocation)?;
        }

        if !added_entries.is_empty() || !self.removed_entries.is_empty() {
            self.write_header(layout, output, &mut added_entries)?;
            self.removed_entries.clear();
        }

        self.allocation_changed = false;

        Ok(())
    }

    fn write_header(
        &self,
        layout: &Layout<Elf64>,
        output: &mut [u8],
        added: &mut [EhFrameHdrEntry],
    ) -> Result {
        timing_phase!("Write incremental .eh_frame_hdr");
        let section = layout.section_layouts.get(output_section_id::EH_FRAME_HDR);

        if section.file_size == 0 {
            return Ok(());
        }

        let bytes = &mut output[section.file_offset..section.file_offset + section.file_size];
        let (header, table) = bytes.split_at_mut(size_of::<EhFrameHdr>());
        let header = EhFrameHdr::mut_from_bytes(header).unwrap();
        let old_count = header.entry_count as usize;

        let new_count = old_count
            .checked_sub(self.removed_entries.len())
            .context("Too many incremental FDE removals")?
            .checked_add(added.len())
            .context("Too many incremental FDEs")?;

        let count = u32::try_from(new_count).context("Too many incremental FDEs")?;
        let capacity = table.len() / size_of::<EhFrameHdrEntry>();

        ensure!(
            new_count <= capacity,
            "Incremental .eh_frame_hdr capacity exhausted"
        );

        let entries = <[EhFrameHdrEntry]>::mut_from_bytes(
            &mut table[..capacity * size_of::<EhFrameHdrEntry>()],
        )
        .unwrap();

        let kept = remove_frame_header_entries(&mut entries[..old_count], &self.removed_entries)?;
        merge_frame_header_entries(&mut entries[..new_count], kept, added);

        header.entry_count = count;

        if new_count < old_count {
            table[new_count * size_of::<EhFrameHdrEntry>()
                ..old_count * size_of::<EhFrameHdrEntry>()]
                .fill(0);
        }

        Ok(())
    }
}

fn remove_frame_header_entries(
    entries: &mut [EhFrameHdrEntry],
    removed_entries: &[EhFrameHdrEntry],
) -> Result<usize> {
    let mut removed = Vec::with_capacity(removed_entries.len());

    for entry in removed_entries {
        let start = entries.partition_point(|e| e.frame_ptr < entry.frame_ptr);
        let offset = entries[start..]
            .iter()
            .take_while(|e| e.frame_ptr == entry.frame_ptr)
            .position(|e| e.frame_info_ptr == entry.frame_info_ptr)
            .context("Missing incremental FDE header entry")?;
        removed.push(start + offset);
    }

    removed.sort_unstable();
    let mut read = 0;
    let mut kept = 0;

    for index in removed {
        entries.copy_within(read..index, kept);
        kept += index - read;
        read = index + 1;
    }

    entries.copy_within(read.., kept);
    kept += entries.len() - read;

    Ok(kept)
}

fn merge_frame_header_entries(
    entries: &mut [EhFrameHdrEntry],
    mut kept: usize,
    added: &mut [EhFrameHdrEntry],
) {
    added.sort_unstable_by_key(|entry| entry.frame_ptr);
    let mut end = entries.len();

    for entry in added.iter().rev() {
        if kept > 0 && entries[kept - 1].frame_ptr > entry.frame_ptr {
            let start = entries[..kept].partition_point(|e| e.frame_ptr <= entry.frame_ptr);
            let length = kept - start;
            entries.copy_within(start..kept, end - length);
            end -= length;
            kept = start;
        }

        end -= 1;
        entries[end] = *entry;
    }
}

fn write_frame_placeholder(output: &mut [u8]) -> Result {
    if output.is_empty() {
        return Ok(());
    }

    ensure!(
        output.len() >= MINIMUM_CIE_SIZE,
        "Incremental .eh_frame gap is too small for a CIE"
    );
    let length =
        u32::try_from(output.len() - 4).context("Incremental .eh_frame gap is too large")?;
    output.fill(0);
    output[..4].copy_from_slice(&length.to_le_bytes());
    output[8..13].copy_from_slice(&[1, 0, 1, 0x78, 16]);
    Ok(())
}

pub(crate) fn pad_frame_data(
    output: &mut [u8],
    used: usize,
    last_record: Option<Range<usize>>,
) -> Result {
    let remaining = output.len() - used;

    if remaining == 0 {
        return Ok(());
    }

    if remaining >= MINIMUM_CIE_SIZE {
        return write_frame_placeholder(&mut output[used..]);
    }

    let record = last_record
        .filter(|record| record.end == used)
        .context("Cannot pad incremental .eh_frame allocation")?;
    let length = u32::try_from(output.len() - record.start - size_of::<u32>())?;
    output[record.start..record.start + size_of::<u32>()].copy_from_slice(&length.to_le_bytes());
    output[used..].fill(0);

    Ok(())
}
