#![cfg_attr(not(feature = "lto"), allow(dead_code))]

use crate::FileSystem;
use crate::args::elf::ElfArgs;
#[cfg(feature = "llvm-lto")]
use crate::args::wasm::WasmArgs;
use crate::elf;
use crate::elf::Elf;
use crate::elf::ElfClass;
use crate::error::Context as _;
use crate::error::Result;
use crate::file_kind::FileKind;
use crate::grouping::Group;
use crate::grouping::SequencedInput;
use crate::input_data::FileId;
use crate::input_data::FileLoader;
use crate::input_data::InputRef;
use crate::layout_rules::LayoutRulesBuilder;
use crate::linker_plugins::LinkerPlugin;
use crate::linker_plugins::LoadedPlugin;
use crate::output_section_id::OutputSections;
use crate::platform::Args as _;
use crate::platform::ObjectFile as _;
use crate::platform::Platform;
use crate::platform::Symbol as _;
use crate::resolution::ResolutionResources;
use crate::resolution::ResolvedFile;
use crate::resolution::ResolvedGroup;
use crate::resolution::Resolver;
use crate::resolution::SymbolAttributes;
use crate::symbol::UnversionedSymbolName;
use crate::symbol_db::SymbolDb;
use crate::symbol_db::SymbolId;
use crate::symbol_db::SymbolIdRange;
use crate::value_flags::FlagsForSymbol;
use crate::value_flags::PerSymbolFlags;
use crate::value_flags::ValueFlags;
use crate::verbose_timing_phase;
#[cfg(feature = "llvm-lto")]
use crate::wasm::Wasm;
use bumpalo_herd::Herd;
use colosseum::sync::Arena;
use crossbeam_utils::atomic::AtomicCell;
use rayon::Scope;
use rayon::iter::IntoParallelRefIterator as _;
use rayon::iter::ParallelIterator as _;

pub(crate) enum LtoBackend<'data> {
    Plugin(LinkerPlugin<'data>),
    #[cfg(feature = "llvm-lto")]
    Llvm(crate::llvm_lto::LlvmLto<'data>),
}

impl<'data> LtoBackend<'data> {
    pub(crate) fn from_args<C: ElfClass>(
        args: &'data ElfArgs,
        arena: &'data Arena<LoadedPlugin>,
        herd: &'data Herd,
    ) -> Result<Option<Self>> {
        if args.plugin_path.is_some() {
            return Ok(LinkerPlugin::from_args::<C>(args, arena, herd)?.map(Self::Plugin));
        }

        #[cfg(feature = "llvm-lto")]
        return Ok(Some(Self::Llvm(crate::llvm_lto::LlvmLto::for_elf(
            args, herd,
        )?)));

        #[cfg(not(feature = "llvm-lto"))]
        Ok(None)
    }

    #[cfg(feature = "llvm-lto")]
    pub(crate) fn for_wasm(args: &WasmArgs, herd: &'data Herd) -> Result<Self> {
        Ok(Self::Llvm(crate::llvm_lto::LlvmLto::for_wasm(args, herd)?))
    }

    pub(crate) fn uses_embedded_ir(&self) -> bool {
        match self {
            Self::Plugin(_) => true,
            #[cfg(feature = "llvm-lto")]
            Self::Llvm(_) => false,
        }
    }

    pub(crate) fn process_input(
        &mut self,
        input: InputRef<'data>,
        file: Option<&std::fs::File>,
        kind: FileKind,
    ) -> Result<Option<Box<LtoInputInfo<'data>>>> {
        match self {
            Self::Plugin(plugin) => plugin.process_input(
                input,
                file.context("Linker plugins require a native filesystem input")?,
                kind,
            ),
            #[cfg(feature = "llvm-lto")]
            Self::Llvm(llvm) => llvm.process_input(input, kind).map(Some),
        }
    }

    pub(crate) fn is_initialised(&self) -> bool {
        match self {
            Self::Plugin(plugin) => plugin.is_initialised(),
            #[cfg(feature = "llvm-lto")]
            Self::Llvm(llvm) => llvm.is_initialised(),
        }
    }

    pub(crate) fn all_symbols_read<F: FileSystem, C: ElfClass>(
        &mut self,
        symbol_db: &mut SymbolDb<'data, Elf<C>>,
        resolver: &mut Resolver<'data, Elf<C>>,
        file_loader: &mut FileLoader<'data, F>,
        per_symbol_flags: &mut PerSymbolFlags,
        output_sections: &mut OutputSections<'data, Elf<C>>,
        layout_rules_builder: &mut LayoutRulesBuilder<'data>,
    ) -> Result {
        match self {
            Self::Plugin(plugin) => plugin.all_symbols_read(
                symbol_db,
                resolver,
                file_loader,
                per_symbol_flags,
                output_sections,
                layout_rules_builder,
            ),
            #[cfg(feature = "llvm-lto")]
            Self::Llvm(llvm) => llvm.all_symbols_read(
                symbol_db,
                resolver,
                file_loader,
                per_symbol_flags,
                output_sections,
                layout_rules_builder,
                prepare_symbols_for_lto,
            ),
        }
    }

    #[cfg(feature = "llvm-lto")]
    pub(crate) fn all_symbols_read_wasm<F: FileSystem>(
        &mut self,
        symbol_db: &mut SymbolDb<'data, Wasm>,
        resolver: &mut Resolver<'data, Wasm>,
        file_loader: &FileLoader<'data, F>,
        per_symbol_flags: &mut PerSymbolFlags,
        output_sections: &mut OutputSections<'data, Wasm>,
        layout_rules_builder: &mut LayoutRulesBuilder<'data>,
    ) -> Result {
        let Self::Llvm(llvm) = self else {
            unreachable!("Wasm only creates the LLVM backend");
        };

        llvm.all_symbols_read(
            symbol_db,
            resolver,
            file_loader,
            per_symbol_flags,
            output_sections,
            layout_rules_builder,
            prepare_wasm_symbols_for_lto,
        )
    }
}

pub(crate) struct SymbolPropertiesDisplay<'data>(&'data LtoSymbol<'data>);
#[derive(Debug)]
pub(crate) struct LtoInput<'data> {
    pub(crate) file_id: FileId,
    pub(crate) symbol_id_range: SymbolIdRange,
    pub(crate) section_id_range: crate::input_section_id::SectionIdRange,
    pub(crate) input_ref: InputRef<'data>,
    pub(crate) symbols: Vec<LtoSymbol<'data>>,
    /// Set to false once symbols from this object should be ignored. This is done once LTO has
    /// been performed.
    pub(crate) enabled: bool,
    #[cfg(feature = "llvm-lto")]
    pub(crate) backend_index: usize,
}

#[derive(Debug)]
pub(crate) struct LtoInputInfo<'data> {
    pub(crate) input_ref: InputRef<'data>,
    pub(crate) symbols: Vec<LtoSymbol<'data>>,
    pub(crate) handle: Option<&'data AtomicCell<Option<FileId>>>,
    #[cfg(feature = "llvm-lto")]
    pub(crate) backend_index: usize,
}

impl<'data> LtoInputInfo<'data> {
    pub(crate) fn num_symbols(&self) -> usize {
        self.symbols.len()
    }

    pub(crate) fn into_input_object(
        self,
        file_id: FileId,
        symbol_id_range: SymbolIdRange,
    ) -> LtoInput<'data> {
        if let Some(handle) = self.handle {
            handle.store(Some(file_id));
        }

        LtoInput {
            file_id,
            symbol_id_range,
            section_id_range: crate::input_section_id::SectionIdRange::empty(),
            input_ref: self.input_ref,
            symbols: self.symbols,
            enabled: true,
            #[cfg(feature = "llvm-lto")]
            backend_index: self.backend_index,
        }
    }
}

impl<'data> LtoInput<'data> {
    pub(crate) fn symbol_name(
        &self,
        symbol_id: crate::symbol_db::SymbolId,
    ) -> UnversionedSymbolName<'data> {
        let local_index = self.symbol_id_range.id_to_offset(symbol_id);
        self.symbols[local_index].name
    }

    pub(crate) fn symbol_visibility(
        &self,
        symbol_id: crate::symbol_db::SymbolId,
    ) -> crate::symbol_db::Visibility {
        let local_index = self.symbol_id_range.id_to_offset(symbol_id);
        crate::elf::convert_elf_visibility(object::elf::SymbolVisibility(
            self.symbols[local_index].visibility,
        ))
    }

    pub(crate) fn symbols_iter(&self) -> impl Iterator<Item = (SymbolId, &LtoSymbol<'data>)> {
        self.symbol_id_range.into_iter().zip(self.symbols.iter())
    }

    pub(crate) fn symbol_properties_display(
        &'_ self,
        symbol_id: SymbolId,
    ) -> SymbolPropertiesDisplay<'_> {
        SymbolPropertiesDisplay(&self.symbols[self.symbol_id_range.id_to_offset(symbol_id)])
    }

    pub(crate) fn is_optional(&self) -> bool {
        self.input_ref.has_archive_semantics() && !self.input_ref.file.modifiers.whole_archive
    }
}

#[derive(Debug)]
pub(crate) struct LtoSymbol<'data> {
    pub(crate) name: UnversionedSymbolName<'data>,
    pub(crate) version: Option<&'data [u8]>,
    pub(crate) comdat_key: Option<crate::hash::PreHashed<&'data [u8]>>,
    pub(crate) visibility: u8,
    pub(crate) kind: Option<SymbolKind>,
    pub(crate) size: u64,
}

impl LtoSymbol<'_> {
    pub(crate) fn is_definition(&self) -> bool {
        self.kind.is_some_and(|kind| kind.is_definition())
    }
}

impl std::fmt::Display for SymbolPropertiesDisplay<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LTO ")?;
        if let Some(kind) = self.0.kind {
            write!(f, "{kind:?}")?;
        } else {
            write!(f, "UNKNOWN")?;
        }
        Ok(())
    }
}

impl std::fmt::Display for LtoInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LTO input `{}`", self.input_ref)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SymbolKind {
    Def = 0,
    WeakDef = 1,
    Undef = 2,
    WeakUndef = 3,
    Common = 4,
}

impl SymbolKind {
    pub(crate) fn is_definition(self) -> bool {
        matches!(
            self,
            SymbolKind::Def | SymbolKind::WeakDef | SymbolKind::Common
        )
    }
}

pub(crate) fn resolve_lto_symbols<'data, 'scope, C: ElfClass>(
    obj: &crate::lto::LtoInput<'data>,
    resources: &'scope ResolutionResources<'data, 'scope, Elf<C>>,
    definitions_out: &mut [SymbolId],
    scope: &Scope<'scope>,
) -> Result {
    resolve_undefined_lto_symbols(obj, resources, definitions_out, scope, |symbol| {
        let mut name_info = Elf::<C>::parse_raw_symbol_name(symbol.name.bytes());
        if let Some(version) = symbol.version {
            name_info.version_name = Some(version);
        }
        name_info
    })
}

pub(crate) fn resolve_undefined_lto_symbols<'data, 'scope, P: Platform>(
    obj: &crate::lto::LtoInput<'data>,
    resources: &'scope ResolutionResources<'data, 'scope, P>,
    definitions_out: &mut [SymbolId],
    scope: &Scope<'scope>,
    raw_name: impl Fn(&LtoSymbol<'data>) -> P::RawSymbolName<'data>,
) -> Result {
    obj.symbols
        .iter()
        .enumerate()
        .zip(definitions_out)
        .try_for_each(
            |((local_symbol_index, local_symbol), definition)| -> Result {
                if !local_symbol.is_definition() {
                    let symbol_attributes = SymbolAttributes {
                        name_info: raw_name(local_symbol),
                        is_local: false,
                        default_visibility: local_symbol.visibility == object::elf::STV_DEFAULT.0,
                        is_weak: local_symbol.kind == Some(crate::lto::SymbolKind::WeakUndef),
                    };

                    crate::resolution::resolve_symbol(
                        obj.symbol_id_range.offset_to_id(local_symbol_index),
                        &symbol_attributes,
                        definition,
                        resources,
                        false,
                        obj.file_id,
                        scope,
                        true,
                    )?;
                }

                Ok(())
            },
        )
}

#[cfg(feature = "llvm-lto")]
pub(crate) fn resolve_roots<'data, 'names, P: Platform>(
    symbol_db: &mut SymbolDb<'data, P>,
    resolver: &mut Resolver<'data, P>,
    flags: &mut PerSymbolFlags,
    names: impl IntoIterator<Item = &'names [u8]>,
) -> Result {
    let mut roots = Vec::new();

    for name in names {
        if let Some(id) = symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name)) {
            let selected = symbol_db.definition(id);

            if !selected.is_undefined()
                && matches!(
                    symbol_db.file(symbol_db.file_id_for_symbol(selected)),
                    SequencedInput::LtoInput(_)
                )
            {
                roots.push(selected);
            }
        }
    }

    if !roots.is_empty() {
        roots.sort_unstable();
        roots.dedup();

        resolver.resolve_symbols_and_select_archive_entries(symbol_db, flags, &roots)?;

        crate::symbol_db::resolve_alternative_symbol_definitions(
            symbol_db,
            flags,
            &resolver.resolved_groups,
        )?;
    }

    Ok(())
}

pub(crate) fn prepare_symbols_for_lto<C: ElfClass>(
    symbol_db: &mut SymbolDb<Elf<C>>,
    per_symbol_flags: &mut PerSymbolFlags,
    resolved_groups: &[ResolvedGroup<Elf<C>>],
) {
    hide_excluded_symbols(symbol_db, resolved_groups);

    mark_native_symbols_as_non_ir_ref(symbol_db, per_symbol_flags, resolved_groups);

    // Mark wrapped symbol names and their __wrap_/__real_ variants as referenced by non-IR
    // code. This ensures the plugin keeps them in the LTO output rather than
    // internalising/removing them.
    mark_wrap_symbols_as_non_ir_ref(symbol_db, per_symbol_flags);

    // Likewise for the functions named by -init and -fini, which only DT_INIT and DT_FINI
    // refer to.
    mark_init_fini_symbols_as_non_ir_ref(symbol_db, per_symbol_flags);

    mark_forced_symbols_as_non_ir_ref(symbol_db, per_symbol_flags);

    mark_lto_symbols_for_dynamic_export(symbol_db, per_symbol_flags, resolved_groups);
}

fn hide_excluded_symbols<C: ElfClass>(
    symbol_db: &mut SymbolDb<Elf<C>>,
    resolved_groups: &[ResolvedGroup<Elf<C>>],
) {
    let mut excluded = Vec::new();

    for group in resolved_groups {
        for file in &group.files {
            let ResolvedFile::LtoInput(file) = file else {
                continue;
            };

            let SequencedInput::LtoInput(object) = symbol_db.file(file.file_id) else {
                unreachable!();
            };

            if object.input_ref.has_archive_semantics()
                && !symbol_db
                    .args
                    .should_export_dynamic(object.input_ref.lib_name())
            {
                excluded.extend(object.symbols_iter().filter_map(|(id, symbol)| {
                    (symbol.is_definition() && symbol_db.is_canonical(id)).then_some(id)
                }));
            }
        }
    }

    // Generated objects have no archive identity. Merge hidden visibility from the
    // selected LTO definitions into their generated replacements instead.
    for id in excluded {
        let file_id = symbol_db.file_id_for_symbol(id);
        let Group::LtoInputs(objects) = &mut symbol_db.groups[file_id.group()] else {
            unreachable!();
        };

        let object = &mut objects[file_id.file()];
        let index = object.symbol_id_range.id_to_offset(id);
        object.symbols[index].visibility = object::elf::STV_HIDDEN.0;
    }
}

fn mark_native_symbols_as_non_ir_ref<P: Platform>(
    symbol_db: &SymbolDb<P>,
    per_symbol_flags: &mut PerSymbolFlags,
    resolved_groups: &[ResolvedGroup<P>],
) {
    verbose_timing_phase!("Mark native symbols HAS_NON_IR_REF");

    let flags = per_symbol_flags.borrow_atomic();
    resolved_groups.par_iter().for_each(|group| {
        for file in &group.files {
            let ResolvedFile::Object(obj) = file else {
                continue;
            };

            for (symbol_id, symbol) in obj
                .common
                .symbol_id_range
                .into_iter()
                .zip(obj.common.object.symbols_iter())
            {
                // A native definition can reference itself and still be overridden by LTO.
                if !symbol.is_local() {
                    let definition = symbol_db.definition(symbol_id);
                    if !definition.is_undefined() {
                        flags
                            .get_atomic(definition)
                            .fetch_or(ValueFlags::HAS_NON_IR_REF);
                    }
                }
            }
        }
    });
}

fn mark_wrap_symbols_as_non_ir_ref<'data, P: Platform>(
    symbol_db: &SymbolDb<'data, P>,
    per_symbol_flags: &mut PerSymbolFlags,
) {
    for name in symbol_db.args.symbol_names_to_wrap() {
        for lookup_name in [
            name.clone(),
            format!("__wrap_{name}"),
            format!("__real_{name}"),
        ] {
            if let Some(symbol_id) =
                symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(lookup_name.as_bytes()))
            {
                per_symbol_flags.set_flag(symbol_id, ValueFlags::HAS_NON_IR_REF);
            }
        }
    }
}

/// Marks the symbols named by -init and -fini as having non-IR references. Only DT_INIT and
/// DT_FINI refer to them, so without this LTO could internalise or remove them.
fn mark_init_fini_symbols_as_non_ir_ref<'data, C: ElfClass>(
    symbol_db: &SymbolDb<'data, Elf<C>>,
    per_symbol_flags: &mut PerSymbolFlags,
) {
    for name in [&symbol_db.args.init, &symbol_db.args.fini]
        .into_iter()
        .flatten()
    {
        if let Some(symbol_id) =
            symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name.as_bytes()))
        {
            // Mark the selected definition, which isn't necessarily the first symbol with this
            // name, e.g. a weak definition may precede the strong one.
            per_symbol_flags.set_flag(symbol_db.definition(symbol_id), ValueFlags::HAS_NON_IR_REF);
        }
    }
}

fn mark_forced_symbols_as_non_ir_ref<C: ElfClass>(
    symbol_db: &SymbolDb<Elf<C>>,
    per_symbol_flags: &mut PerSymbolFlags,
) {
    for name in symbol_db.args.force_undefined_symbol_names() {
        if let Some(symbol_id) =
            symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name.as_bytes()))
        {
            let definition = symbol_db.definition(symbol_id);

            if !definition.is_undefined() {
                per_symbol_flags.set_flag(definition, ValueFlags::HAS_NON_IR_REF);
            }
        }
    }
}

fn mark_lto_symbols_for_dynamic_export<C: ElfClass>(
    symbol_db: &SymbolDb<Elf<C>>,
    per_symbol_flags: &mut PerSymbolFlags,
    resolved_groups: &[ResolvedGroup<Elf<C>>],
) {
    use crate::grouping::Group;

    for group in resolved_groups {
        for file in &group.files {
            if let ResolvedFile::LtoInput(lto_input) = file {
                let Group::LtoInputs(files) = &symbol_db.groups[lto_input.file_id.group()] else {
                    unreachable!();
                };
                let file = &files[lto_input.file_id.file()];

                let Some(mode) = crate::layout::export_symbols_mode(symbol_db, &file.input_ref)
                else {
                    continue;
                };

                for (symbol_id, symbol) in file.symbols_iter() {
                    if symbol.is_definition()
                        && crate::layout::can_export_global_def(
                            symbol_db,
                            elf::convert_elf_visibility(object::elf::SymbolVisibility(
                                symbol.visibility,
                            )),
                            symbol_id,
                            per_symbol_flags.flags_for_symbol(symbol_id),
                            mode,
                        )
                    {
                        per_symbol_flags.set_flag(symbol_id, ValueFlags::EXPORT_DYNAMIC);
                    }
                }
            }
        }
    }
}

/// Flags the LTO definitions that a Wasm link uses without any IR referring to them.
#[cfg(feature = "llvm-lto")]
fn prepare_wasm_symbols_for_lto(
    symbol_db: &mut SymbolDb<Wasm>,
    per_symbol_flags: &mut PerSymbolFlags,
    resolved_groups: &[ResolvedGroup<Wasm>],
) {
    mark_native_symbols_as_non_ir_ref(symbol_db, per_symbol_flags, resolved_groups);

    // These are the names given to --export, --export-if-defined and -u.
    for name in symbol_db.args.export_archive_root_names() {
        if let Some(symbol_id) =
            symbol_db.get_unversioned(&UnversionedSymbolName::prehashed(name.as_bytes()))
        {
            let definition = symbol_db.definition(symbol_id);

            if !definition.is_undefined() {
                per_symbol_flags.set_flag(definition, ValueFlags::HAS_NON_IR_REF);
            }
        }
    }

    if !symbol_db.args.should_export_all_dynamic_symbols() {
        return;
    }

    for group in resolved_groups {
        for file in &group.files {
            let ResolvedFile::LtoInput(file) = file else {
                continue;
            };

            let SequencedInput::LtoInput(object) = symbol_db.file(file.file_id) else {
                unreachable!();
            };

            for (symbol_id, symbol) in object.symbols_iter() {
                if symbol.is_definition()
                    && (symbol_db.args.export_all || symbol.visibility != object::elf::STV_HIDDEN.0)
                {
                    per_symbol_flags.set_flag(symbol_id, ValueFlags::HAS_NON_IR_REF);
                }
            }
        }
    }
}

pub(crate) fn has_loaded_lto_input<P: Platform>(resolved_groups: &[ResolvedGroup<P>]) -> bool {
    resolved_groups.iter().any(|group| {
        group
            .files
            .iter()
            .any(|file| matches!(file, ResolvedFile::LtoInput(_)))
    })
}

pub(crate) fn ingest_generated_inputs<'data, P: Platform>(
    plugin_loaded: crate::input_data::LoadedInputs<'data, P>,
    symbol_db: &mut SymbolDb<'data, P>,
    resolver: &mut crate::resolution::Resolver<'data, P>,
    per_symbol_flags: &mut PerSymbolFlags,
    output_sections: &mut crate::output_section_id::OutputSections<'data, P>,
    layout_rules_builder: &mut crate::layout_rules::LayoutRulesBuilder<'data>,
) -> Result {
    // Temporarily restore original (pre-wrap) name mappings so that definitions of wrapped
    // names in the LTO output are registered as alternatives of the original symbols rather
    // than of `__wrap_*`.
    symbol_db.restore_wrapped_symbol_names();

    resolver.begin_lto_output(symbol_db.groups.len());
    symbol_db.add_inputs(
        per_symbol_flags,
        output_sections,
        layout_rules_builder,
        plugin_loaded,
    )?;

    // Re-apply --wrap overrides so that wrapped names now map to definitions from the LTO
    // output rather than the LTO input objects.
    symbol_db.apply_wrapped_symbol_overrides();

    resolver.resolve_symbols_and_select_archive_entries(symbol_db, per_symbol_flags, &[])?;

    symbol_db.disable_lto_inputs();

    crate::symbol_db::resolve_alternative_symbol_definitions(
        symbol_db,
        per_symbol_flags,
        &resolver.resolved_groups,
    )?;

    Ok(())
}
