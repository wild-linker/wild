//! Reads global symbols for each input file and builds a map from symbol names to IDs together with
//! information about where each symbol can be obtained.

use crate::InputLinkerScript;
use crate::OutputKind;
use crate::alignment::Alignment;
use crate::bail;
use crate::error;
use crate::error::Context as _;
use crate::error::Error;
use crate::error::Result;
use crate::export_list::ExportList;
use crate::grouping;
use crate::grouping::Group;
use crate::grouping::SequencedInput;
use crate::grouping::SequencedInputObject;
use crate::grouping::SequencedLinkerScript;
use crate::hash::PassThroughHashMap;
use crate::hash::PreHashed;
use crate::hash::hash_bytes;
use crate::input_data::AuxiliaryFiles;
use crate::input_data::FileId;
use crate::input_data::LoadedInputs;
use crate::input_data::PRELUDE_FILE_ID;
use crate::layout_rules::LayoutRulesBuilder;
use crate::output_section_id::OutputSectionId;
use crate::output_section_id::OutputSections;
use crate::output_section_map::OutputSectionMap;
use crate::parsing;
use crate::parsing::InternalSymDefInfo;
use crate::parsing::Prelude;
use crate::parsing::Redirect;
use crate::parsing::SymbolLoc;
use crate::parsing::SymbolPlacement;
use crate::parsing::SyntheticSymbols;
use crate::part_id::PartId;
use crate::platform;
use crate::platform::Args;
use crate::platform::DynamicTagValues as _;
use crate::platform::ObjectFile;
use crate::platform::Platform;
use crate::platform::RawSymbolName as _;
use crate::platform::Symbol;
use crate::resolution::ResolvedFile;
use crate::resolution::ResolvedGroup;
use crate::resolution::ResolvedSyntheticSymbols;
use crate::sharding::ShardKey;
use crate::symbol::PreHashedSymbolName;
use crate::symbol::UnversionedSymbolName;
use crate::symbol::VersionedSymbolName;
use crate::timing_phase;
use crate::value_flags::AtomicPerSymbolFlags;
use crate::value_flags::FlagsForSymbol;
use crate::value_flags::PerSymbolFlags;
use crate::value_flags::RawFlags;
use crate::value_flags::ValueFlags;
use crate::verbose_timing_phase;
use crate::version_script::RustVersionScript;
use crate::version_script::VersionScript;
use crossbeam_queue::SegQueue;
use hashbrown::HashMap;
use hashbrown::HashSet;
use hashbrown::hash_map;
use itertools::Itertools;
use rayon::iter::IndexedParallelIterator as _;
use rayon::iter::IntoParallelRefIterator;
use rayon::iter::IntoParallelRefMutIterator as _;
use rayon::iter::ParallelIterator;
use std::fmt::Display;
use std::mem::take;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;
use symbolic_demangle::demangle;

#[derive(Debug)]
pub struct SymbolDb<'data, P: Platform> {
    pub(crate) args: &'data P::Args,

    pub(crate) groups: Vec<Group<'data, P>>,

    buckets: Vec<SymbolBucket<'data>>,

    /// Which file each symbol ID belongs to.
    symbol_file_ids: Vec<FileId>,

    /// Mapping from symbol IDs to the canonical definition of that symbol. For global symbols that
    /// were selected as the definition and for all locals, this will point to itself. e.g. the
    /// value at index 5 will be the symbol ID 5.
    symbol_definitions: Vec<SymbolId>,

    /// The names of symbols that mark the start / stop of sections. These are indexed by the
    /// offset into the SyntheticSymbols' symbol IDs.
    start_stop_symbol_names: Vec<UnversionedSymbolName<'data>>,

    pub(crate) version_script: VersionScript<'data>,
    pub(crate) export_list: Option<ExportList<'data>>,

    pub(crate) incremental: bool,

    /// When present, only these names are retained by name-based symbol stripping.
    retain_symbols: Option<HashSet<&'data [u8]>>,

    /// The name of the entry symbol if overridden by a linker script.
    entry: Option<&'data [u8]>,

    pub(crate) output_kind: OutputKind,
    /// For common symbols whose declarations disagree on alignment, the strictest alignment among
    /// them, if it's stricter than that of the selected declaration. Keyed by the selected
    /// declaration.
    pub(crate) common_alignments: HashMap<SymbolId, Alignment>,
    pub(crate) herd: &'data bumpalo_herd::Herd,

    /// The next input section ID to assign. Updated by `create_groups` so that subsequent calls
    /// (e.g. for LTO output objects) continue from where the previous call left off.
    pub(crate) next_input_section_id: crate::input_section_id::InputSectionId,

    /// Output part IDs for all input sections across all files, indexed by `InputSectionId`.
    /// Populated after section resolution and `assign_section_ids`. Note that for non-loaded
    /// sections, this will indicate the part that the section would have been placed in had it
    /// been loaded.
    pub(crate) section_part_ids: Vec<PartId>,
}

/// Borrows from a SymbolDb, but allows temporary atomic access to some of the tables. These tables
/// are returned to the original SymbolDb when the AtomicSymbolDb is dropped. If the AtomicSymbolDb
/// gets leaked, then the tables in the original SymbolDb will remain empty. Provides some, but not
/// all of the APIs provided by SymbolDb.
struct AtomicSymbolDb<'data, 'db, P: Platform> {
    db: &'db mut SymbolDb<'data, P>,
    definitions: Vec<AtomicSymbolId>,
}

#[derive(Debug)]
struct SymbolBucket<'data> {
    /// Initial lookup candidates. See `symbol_definitions` for the selected definitions.
    name_to_id: PassThroughHashMap<UnversionedSymbolName<'data>, SymbolId>,

    versioned_name_to_id: PassThroughHashMap<VersionedSymbolName<'data>, SymbolId>,

    /// Other definitions keyed by the first candidate for each name.
    alternative_definitions: HashMap<SymbolId, Vec<SymbolId>>,

    /// Alternative definitions, but only for versioned symbols. This might be more efficient with
    /// a proper multi-map that doesn't need a separate Vec for each value, however we don't
    /// expect many entries here.
    alternative_versioned_definitions: HashMap<SymbolId, Vec<SymbolId>>,

    /// A loaded DSO can still satisfy other DSOs after a regular definition wins.
    /// Keep the original lookup ID and namespace, since foo and foo@@V can share an ID.
    shadowed_dynamic_definitions: HashSet<(SymbolId, bool)>,
}

/// A global symbol that hasn't been put into our database yet.
#[derive(Clone, Copy)]
struct PendingSymbol<'data> {
    symbol_id: SymbolId,
    name: PreHashed<UnversionedSymbolName<'data>>,
}

#[derive(Clone, Copy)]
struct PendingVersionedSymbol<'data> {
    symbol_id: SymbolId,
    name: PreHashed<VersionedSymbolName<'data>>,
}

/// An ID for a symbol. All symbols from all input files are allocated a unique symbol ID. The
/// symbol ID 0 is reserved for the undefined symbol.
#[derive(Clone, Copy, derive_more::Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[debug("sym-{_0}")]
pub(crate) struct SymbolId(u32);

struct AtomicSymbolId(AtomicU32);

/// A range of symbol IDs that are defined by the same input file.
///
/// This exists to translate between 3 different ways of identifying a symbol:
/// - A `SymbolId` is a globally unique identifier for a symbol.
/// - An `object::SymbolIndex` is an index into the ELF symbol table of the input file.
/// - A `usize` offset is an index into our own data structures for the file.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SymbolIdRange {
    start_symbol_id: SymbolId,
    num_symbols: usize,
}

pub(crate) struct SymbolNameDisplay<'data> {
    name: Option<UnversionedSymbolName<'data>>,
    demangle: bool,
}

impl SymbolIdRange {
    pub(crate) fn prelude(num_symbols: usize) -> SymbolIdRange {
        SymbolIdRange {
            start_symbol_id: SymbolId::undefined(),
            num_symbols,
        }
    }

    pub(crate) fn input(start_symbol_id: SymbolId, num_symbols: usize) -> SymbolIdRange {
        SymbolIdRange {
            start_symbol_id,
            num_symbols,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.num_symbols
    }

    pub(crate) fn start(&self) -> SymbolId {
        self.start_symbol_id
    }

    pub(crate) fn as_usize(&self) -> std::ops::Range<usize> {
        self.start_symbol_id.as_usize()..self.start_symbol_id.as_usize() + self.num_symbols
    }

    pub(crate) fn offset_to_id(&self, offset: usize) -> SymbolId {
        debug_assert!(offset < self.num_symbols);
        self.start_symbol_id.add_usize(offset)
    }

    pub(crate) fn id_to_offset(&self, symbol_id: SymbolId) -> usize {
        let offset = (symbol_id.0 - self.start_symbol_id.0) as usize;
        debug_assert!(
            offset < self.num_symbols,
            "{symbol_id} not within {}..{}",
            self.start_symbol_id.0,
            self.start_symbol_id.0 as usize + self.num_symbols
        );
        offset
    }

    pub(crate) fn offset_to_input(&self, offset: usize) -> object::SymbolIndex {
        debug_assert!(offset < self.num_symbols);
        object::SymbolIndex(offset)
    }

    pub(crate) fn input_to_offset(&self, symbol_index: object::SymbolIndex) -> usize {
        let offset = symbol_index.0;
        debug_assert!(offset < self.num_symbols);
        offset
    }

    pub(crate) fn input_to_id(&self, symbol_index: object::SymbolIndex) -> SymbolId {
        self.offset_to_id(self.input_to_offset(symbol_index))
    }

    pub(crate) fn id_to_input(&self, symbol_id: SymbolId) -> object::SymbolIndex {
        self.offset_to_input(self.id_to_offset(symbol_id))
    }

    /// Returns a range that covers from the start of `a` to the end of `b`.
    pub(crate) fn covering(a: SymbolIdRange, b: SymbolIdRange) -> SymbolIdRange {
        SymbolIdRange {
            start_symbol_id: a.start_symbol_id,
            num_symbols: b.start_symbol_id.as_usize() + b.len() - a.start_symbol_id.as_usize(),
        }
    }

    pub(crate) fn empty() -> SymbolIdRange {
        Self::input(SymbolId::from_usize(0), 0)
    }

    pub(crate) fn contains(&self, id: SymbolId) -> bool {
        self.start() <= id && id < self.start().add_usize(self.len())
    }
}

impl IntoIterator for SymbolIdRange {
    type Item = SymbolId;

    type IntoIter = SymbolIdRangeIterator;

    fn into_iter(self) -> Self::IntoIter {
        SymbolIdRangeIterator {
            remaining: self.len(),
            next: self.start_symbol_id,
        }
    }
}

pub(crate) struct SymbolIdRangeIterator {
    remaining: usize,
    next: SymbolId,
}

impl Iterator for SymbolIdRangeIterator {
    type Item = SymbolId;

    fn next(&mut self) -> Option<Self::Item> {
        self.remaining = self.remaining.checked_sub(1)?;
        let value = self.next;
        self.next = value.next();
        Some(value)
    }
}

struct SymbolLoadOutputs<'data> {
    /// Pending non-versioned symbols, grouped by hash bucket.
    pending_symbols_by_bucket: Vec<PendingSymbolHashBucket<'data>>,
}

#[derive(Default, Clone)]
struct PendingSymbolHashBucket<'data> {
    symbols: Vec<PendingSymbol<'data>>,

    versioned_symbols: Vec<PendingVersionedSymbol<'data>>,
}

impl<'data, P: Platform> SymbolDb<'data, P> {
    /// If the version script is optimized fur rust, we downgraded all symbols to local visibility.
    /// This promotes symbols marked for global visibility in a Rust version script back to global.
    /// Also adds the non-interposable flag to all local symbols.
    pub(crate) fn handle_rust_version_script(
        &self,
        rust_vscript: &RustVersionScript<'data>,
        per_symbol_flags: &mut PerSymbolFlags,
    ) {
        verbose_timing_phase!("Upgrade locals for export");
        let atomic_per_symbol_flags = per_symbol_flags.borrow_atomic();

        rust_vscript.global.par_iter().for_each(|symbol| {
            let prehashed = UnversionedSymbolName::prehashed(symbol);
            if let Some(symbol_id) = self.get_unversioned(&prehashed) {
                atomic_per_symbol_flags
                    .get_atomic(self.definition(symbol_id))
                    .remove(ValueFlags::DOWNGRADE_TO_LOCAL);
            }
        });

        // Don't forget to add the non-interposable flag the local symbols.
        // We couldn't do this earlier as we didn't know which symbols would remain
        // local.
        per_symbol_flags
            .flags_mut()
            .par_iter_mut()
            .for_each(|flags| {
                let flags_val = flags.get();
                if flags_val.is_downgraded_to_local() {
                    *flags = (flags_val | ValueFlags::NON_INTERPOSABLE).raw();
                }
            });
    }

    pub(crate) fn new(
        args: &'data P::Args,
        output_kind: OutputKind,
        auxiliary: &AuxiliaryFiles<'data>,
        herd: &'data bumpalo_herd::Herd,
    ) -> Result<Self> {
        let version_script = auxiliary
            .version_script_data
            .map(VersionScript::parse)
            .transpose()?
            .unwrap_or_default();

        let mut export_list: Option<ExportList<'data>> = None;
        for (path, data) in &auxiliary.export_list_data {
            let parsed = P::parse_export_list(*data)
                .with_context(|| format!("Failed to parse export list `{}`", path.display()))?;
            export_list.get_or_insert_default().merge(parsed);
        }

        let retain_symbols = parse_retain_symbols_file(auxiliary);

        let num_buckets = num_symbol_hash_buckets(args);
        let mut buckets = Vec::new();
        buckets.resize_with(num_buckets, || SymbolBucket {
            name_to_id: Default::default(),
            versioned_name_to_id: Default::default(),
            alternative_definitions: HashMap::new(),
            alternative_versioned_definitions: HashMap::new(),
            shadowed_dynamic_definitions: HashSet::new(),
        });

        let mut symbol_db = SymbolDb {
            args,
            buckets,
            symbol_file_ids: Vec::new(),
            symbol_definitions: Vec::new(),
            groups: Vec::new(),
            start_stop_symbol_names: Default::default(),
            version_script,
            export_list,
            retain_symbols,
            incremental: false,
            entry: None,
            output_kind,
            common_alignments: HashMap::new(),
            herd,
            section_part_ids: Vec::new(),
            next_input_section_id: crate::input_section_id::InputSectionId::from_usize(0),
        };

        for symbol in args.force_export_symbol_names() {
            symbol_db
                .export_list
                .get_or_insert_default()
                .add_symbol(symbol, true)?;
        }

        Ok(symbol_db)
    }

    pub(crate) fn should_strip_symbol_named(&self, name: &[u8]) -> bool {
        self.retain_symbols
            .as_ref()
            .is_some_and(|retain| !retain.contains(name))
    }

    pub(crate) fn add_inputs(
        &mut self,
        per_symbol_flags: &mut PerSymbolFlags,
        output_sections: &mut OutputSections<'data, P>,
        layout_rules_builder: &mut LayoutRulesBuilder<'data>,
        loaded: LoadedInputs<'data, P>,
    ) -> Result {
        timing_phase!("Load inputs into symbol DB");

        let parsed_objects = loaded.objects.into_iter().try_collect()?;

        let (processed_linker_scripts, has_section_table) = parsing::process_linker_scripts(
            &loaded.linker_scripts,
            output_sections,
            layout_rules_builder,
            self.args,
        )?;

        self.add_version_script_from_linker_scripts(&loaded.linker_scripts)?;

        let pre_existing_groups = self.groups.len();

        if self.groups.is_empty() {
            self.groups
                .push(Group::Prelude(crate::parsing::Prelude::new(
                    self.args,
                    self.output_kind,
                    !has_section_table,
                    &processed_linker_scripts,
                )?));
        }

        grouping::create_groups(
            self,
            parsed_objects,
            loaded.stub_libraries,
            processed_linker_scripts,
        );

        self.create_lto_input_groups(loaded.lto_objects)?;

        let new_groups = &self.groups[pre_existing_groups..];

        let num_symbols = new_groups.iter().map(|group| group.num_symbols()).sum();

        self.symbol_definitions.reserve(num_symbols);
        per_symbol_flags.reserve(num_symbols);
        self.symbol_file_ids.reserve(num_symbols);

        let mut writers = SymbolVecWriters::new(
            &mut self.symbol_definitions,
            &mut per_symbol_flags.flags,
            &mut self.symbol_file_ids,
        );

        let mut per_group_shards = new_groups
            .iter()
            .map(|group| writers.new_shard(group))
            .collect_vec();

        let per_group_outputs = read_symbols(
            &self.version_script,
            &mut per_group_shards,
            self.args,
            self.export_list.as_ref(),
            self.output_kind,
        )?;

        populate_symbol_db(&mut self.buckets, &per_group_outputs);

        {
            verbose_timing_phase!("Return shards");

            for shard in per_group_shards {
                writers.return_shard(shard);
            }
        }

        P::validate_input_symbols(self)?;

        rayon::join(
            || {
                // This can take a while, so do it in parallel with other work.
                verbose_timing_phase!("Drop per-group outputs");
                drop(per_group_outputs);
            },
            || {
                verbose_timing_phase!("Apply linker scripts");

                for script in &loaded.linker_scripts {
                    self.apply_linker_script(script);
                }
            },
        );

        Ok(())
    }

    #[cfg(feature = "lto")]
    fn create_lto_input_groups(
        &mut self,
        lto_objects: Vec<Result<Box<crate::lto::LtoInputInfo<'data>>>>,
    ) -> Result {
        if lto_objects.is_empty() {
            return Ok(());
        }

        verbose_timing_phase!("Create LTO input groups");

        let lto_objects = lto_objects.into_iter().collect::<Result<Vec<_>>>()?;

        for group_objects in &lto_objects
            .into_iter()
            .chunks(crate::input_data::MAX_FILES_PER_GROUP as usize)
        {
            let mut next_symbol_id = self.next_symbol_id();
            let group_index = self.next_group_index();

            self.groups.push(Group::LtoInputs(
                group_objects
                    .into_iter()
                    .enumerate()
                    .map(|(file_index, o)| {
                        let symbol_id_range = SymbolIdRange::input(next_symbol_id, o.num_symbols());
                        let input_obj = o.into_input_object(
                            FileId::new(group_index, file_index as u32),
                            symbol_id_range,
                        );
                        next_symbol_id = next_symbol_id.add_usize(symbol_id_range.len());
                        input_obj
                    })
                    .collect(),
            ));
        }

        Ok(())
    }

    #[cfg(not(feature = "lto"))]
    #[allow(
        clippy::unused_self,
        clippy::needless_pass_by_value,
        clippy::needless_pass_by_ref_mut
    )]
    fn create_lto_input_groups(
        &mut self,
        lto_objects: Vec<Result<Box<crate::lto::LtoInputInfo<'data>>>>,
    ) -> Result {
        if !lto_objects.is_empty() {
            return Err(linker_plugin_disabled_error());
        }
        Ok(())
    }

    /// Adds a new synthetic symbol. `syn` must have been the most recently added group.
    pub(crate) fn add_synthetic_symbol(
        &mut self,
        per_symbol_flags: &mut PerSymbolFlags,
        symbol_name: PreHashed<UnversionedSymbolName<'data>>,
        syn: &ResolvedSyntheticSymbols<'data, P>,
    ) -> SymbolId {
        debug_assert_eq!(syn.file_id.group() + 1, self.groups.len());

        let symbol_id = SymbolId::from_usize(self.symbol_definitions.len());

        debug_assert_eq!(
            symbol_id.0,
            syn.start_symbol_id.0 + syn.symbol_definitions.len() as u32
        );

        let num_buckets = self.buckets.len();
        self.buckets[symbol_name.hash() as usize % num_buckets].add_symbol(&PendingSymbol {
            symbol_id,
            name: symbol_name,
        });

        self.symbol_definitions.push(symbol_id);
        self.start_stop_symbol_names.push(*symbol_name);
        let Group::SyntheticSymbols(s) = &mut self.groups[syn.file_id.group()] else {
            panic!("Tried to add synthetic symbol to non-synthetic-symbol group");
        };
        s.symbol_id_range.num_symbols += 1;
        self.symbol_file_ids.push(syn.file_id);

        per_symbol_flags.push(ValueFlags::NON_INTERPOSABLE);

        symbol_id
    }

    /// Applies overrides for symbols wrapped via the --wrap= argument. Note that like GNU ld, our
    /// wrapping mechanism only affects resolution of undefined symbols. Defined symbols will be
    /// unaffected. This means that references to a symbol from within the compilation unit that
    /// defines it will not go via the wrapper. This is in contrast to LLD where wrapping also
    /// affects references to symbols in compilation units where those symbols are defined. Our main
    /// reason for this choice of behaviour is that it's much simpler to implement.
    pub(crate) fn apply_wrapped_symbol_overrides(&mut self) {
        let wrap = self.args.symbol_names_to_wrap();
        if wrap.is_empty() {
            return;
        }

        verbose_timing_phase!("Apply wrapped symbol overrides");

        let allocator = self.herd.get();

        for name in wrap {
            let name_bytes = allocator.alloc_slice_copy(name.as_bytes());
            let real_name = allocator.alloc_slice_copy(format!("__real_{name}").as_bytes());

            // When this function is called a second time (after LTO), the name table already has
            // "foo" mapped to __wrap_foo's symbol ID from the first call. To get the ORIGINAL foo
            // symbol ID, we first check if __real_foo already has a mapping (set by the first
            // call), and fall back to looking up "foo" only on the first call.
            let orig_id = self
                .get_unversioned(&UnversionedSymbolName::prehashed(real_name))
                .or_else(|| self.get_unversioned(&UnversionedSymbolName::prehashed(name_bytes)));

            let wrap_name = format!("__wrap_{name}");
            if let Some(wrap_id) =
                self.get_unversioned(&UnversionedSymbolName::prehashed(wrap_name.as_bytes()))
            {
                self.override_name(UnversionedSymbolName::prehashed(name_bytes), wrap_id);
            }

            if let Some(orig_id) = orig_id {
                self.override_name(UnversionedSymbolName::prehashed(real_name), orig_id);
            }
        }
    }

    pub(crate) fn has_restrictive_export_list(&self) -> bool {
        self.export_list.is_some() && P::EXPORT_LIST_RESTRICTS_DEFAULT_EXPORTS
    }

    pub(crate) fn required_export_symbols(&self) -> impl Iterator<Item = &[u8]> {
        self.export_list
            .iter()
            .flat_map(|export_list| export_list.required_symbols())
    }

    /// Restores name-table entries for wrapped symbols to their original (pre-wrap) definitions.
    pub(crate) fn restore_wrapped_symbol_names(&mut self) {
        let wrap = self.args.symbol_names_to_wrap();
        if wrap.is_empty() {
            return;
        }

        let allocator = self.herd.get();

        for name in wrap {
            let name_bytes = allocator.alloc_slice_copy(name.as_bytes());
            let real_name = allocator.alloc_slice_copy(format!("__real_{name}").as_bytes());

            if let Some(orig_id) =
                self.get_unversioned(&UnversionedSymbolName::prehashed(real_name))
            {
                self.override_name(UnversionedSymbolName::prehashed(name_bytes), orig_id);
            }
        }
    }

    /// Call before archive extraction so a DSO cannot prevent a local helper from loading.
    pub(crate) fn prefer_non_dynamic(&mut self, name: &'data [u8]) {
        let key = UnversionedSymbolName::prehashed(name);
        let index = key.hash() as usize % self.buckets.len();
        let bucket = &self.buckets[index];
        if let Some(&first) = bucket.name_to_id.get(&key)
            && self.file(self.file_id_for_symbol(first)).is_dynamic()
            && let Some(local) = bucket.get_non_dynamic(first, self)
            && let Some(mut alternatives) =
                self.buckets[index].alternative_definitions.remove(&first)
        {
            // LTO adds new definitions under the ID in `name_to_id`.
            let bucket = &mut self.buckets[index];
            alternatives.retain(|&id| id != local);
            alternatives.insert(0, first);
            bucket.alternative_definitions.insert(local, alternatives);
            bucket.name_to_id.insert(key, local);
        }
    }

    /// Overrides `name` to point to `symbol_id`. Returns the old symbol ID for `name`.
    fn override_name(
        &mut self,
        name: PreHashed<UnversionedSymbolName<'data>>,
        symbol_id: SymbolId,
    ) -> Option<SymbolId> {
        let num_buckets = self.buckets.len();
        self.buckets[name.hash() as usize % num_buckets]
            .name_to_id
            .insert(name, symbol_id)
    }

    pub(crate) fn linker_scripts(&self) -> impl Iterator<Item = &SequencedLinkerScript<'data, P>> {
        self.groups
            .iter()
            .filter_map(|group| match group {
                Group::LinkerScripts(scripts) => Some(scripts),
                _ => None,
            })
            .flatten()
    }

    /// A script assignment can replace an object's value without changing its
    /// canonical symbol ID. Apply assignments in script order before scanning relocations.
    pub(crate) fn apply_linker_script_overrides(&self, per_symbol_flags: &mut PerSymbolFlags) {
        // Most scripts only introduce new symbols. Avoid building the alias
        // set when every script definition is already canonical.
        if self.linker_scripts().all(|script| {
            script
                .symbol_id_range
                .into_iter()
                .all(|id| self.is_canonical(id))
        }) {
            return;
        }

        let mut prior_absolute = HashSet::new();
        for script in self.linker_scripts() {
            for (def, id) in script.parsed.symbol_defs.iter().zip(script.symbol_id_range) {
                let SymbolPlacement::Redirect(redirect) = &def.placement else {
                    continue;
                };
                let canonical = self.definition(id);
                if def.name.is_empty() || (redirect.is_provide() && canonical != id) {
                    continue;
                }

                let absolute = crate::expression_eval::known_absolute(
                    &redirect.expression,
                    &redirect.loc,
                    self,
                    &prior_absolute,
                );
                if absolute == Some(true) {
                    prior_absolute.insert(def.name);
                } else {
                    prior_absolute.remove(def.name);
                }

                if canonical == id {
                    continue;
                }
                let file = self.file(self.file_id_for_symbol(canonical));
                if !matches!(file, SequencedInput::Object(obj) if !obj.is_dynamic()) {
                    continue;
                }

                // Both known kinds use the ordinary object relocation paths.
                // Only an undecided assignment needs a deferred relocation.
                let slot = &mut per_symbol_flags.flags_mut()[canonical.as_usize()];
                let mut flags = slot.get();
                flags.set(ValueFlags::ABSOLUTE, absolute == Some(true));
                flags.set(ValueFlags::LINKER_SCRIPT, absolute.is_none());
                *slot = flags.raw();
            }
        }
    }

    /// Reads the symbol visibility from the original object.
    pub(crate) fn input_symbol_visibility(&self, symbol_id: SymbolId) -> Visibility {
        let file_id = self.file_id_for_symbol(symbol_id);
        debug_assert!(self.file(file_id).symbol_id_range().contains(symbol_id));
        match &self.groups[file_id.group()] {
            Group::Prelude(_) => Visibility::Default,
            Group::Objects(parsed_input_objects) => {
                let obj = &parsed_input_objects[file_id.file()];
                let local_index = symbol_id.to_input(obj.symbol_id_range);

                let Ok(obj_symbol) = obj.parsed.object.symbol(local_index) else {
                    return Visibility::Default;
                };

                obj_symbol.visibility()
            }
            Group::StubLibraries(_) => Visibility::Default,
            Group::LinkerScripts(scripts) => {
                let script = &scripts[file_id.file()];
                let local_index = symbol_id.to_input(script.symbol_id_range);
                if script
                    .parsed
                    .symbol_defs
                    .get(local_index.0)
                    .is_some_and(|def| {
                        def.symbol.is_hidden()
                            && !matches!(
                                &def.placement,
                                crate::parsing::SymbolPlacement::Redirect(redirect)
                                    if redirect.is_provide()
                            )
                    })
                {
                    Visibility::Hidden
                } else {
                    Visibility::Default
                }
            }
            Group::SyntheticSymbols(_) => Visibility::Default,
            Group::LtoInputs(lto_objects) => {
                lto_objects[file_id.file()].symbol_visibility(symbol_id)
            }
        }
    }

    /// Returns the common-symbol details of the input symbol `symbol_id`, if it's a common symbol.
    pub(crate) fn input_common_symbol(
        &self,
        symbol_id: SymbolId,
    ) -> Option<platform::CommonSymbol> {
        let file_id = self.file_id_for_symbol(symbol_id);
        let Group::Objects(parsed_input_objects) = &self.groups[file_id.group()] else {
            return None;
        };
        let obj = &parsed_input_objects[file_id.file()];
        let local_index = symbol_id.to_input(obj.symbol_id_range);
        obj.parsed.object.symbol(local_index).ok()?.as_common()
    }

    /// Returns `common`, the selected declaration of `symbol_id`, with the strictest alignment
    /// among all of the symbol's common declarations, if that's stricter than its own.
    pub(crate) fn merged_common_symbol(
        &self,
        symbol_id: SymbolId,
        common: platform::CommonSymbol,
    ) -> platform::CommonSymbol {
        let Some(&alignment) = self.common_alignments.get(&symbol_id) else {
            return common;
        };
        platform::CommonSymbol {
            size: alignment.align_up(common.size),
            part_id: common
                .part_id
                .output_section_id::<P>()
                .regular_part_id::<P>(alignment),
            alignment,
        }
    }

    /// Returns a struct that can be used to print debug information about the specified symbol.
    pub(crate) fn symbol_debug<'a>(
        &'a self,
        per_symbol_flags: &'a dyn FlagsForSymbol,
        symbol_id: SymbolId,
    ) -> SymbolDebug<'a, 'data, P> {
        SymbolDebug {
            db: self,
            symbol_id,
            per_symbol_flags,
        }
    }

    pub(crate) fn symbol_name_for_display(&self, symbol_id: SymbolId) -> SymbolNameDisplay<'data> {
        SymbolNameDisplay {
            name: self.symbol_name(symbol_id).ok(),
            demangle: self.args.common().demangle,
        }
    }

    pub(crate) fn symbol_name(&self, symbol_id: SymbolId) -> Result<UnversionedSymbolName<'data>> {
        let file_id = self.file_id_for_symbol(symbol_id);
        match &self.groups[file_id.group()] {
            Group::Prelude(prelude) => Ok(prelude.symbol_name(symbol_id)),
            Group::Objects(parsed_input_objects) => {
                parsed_input_objects[file_id.file()].symbol_name(symbol_id)
            }
            Group::StubLibraries(stubs) => Ok(stubs[file_id.file()].symbol_name(symbol_id)),
            Group::LinkerScripts(scripts) => Ok(scripts[file_id.file()].symbol_name(symbol_id)),
            Group::SyntheticSymbols(syn) => {
                Ok(self.start_stop_symbol_names[syn.symbol_id_range.id_to_offset(symbol_id)])
            }
            Group::LtoInputs(lto_objects) => Ok(lto_objects[file_id.file()].symbol_name(symbol_id)),
        }
    }

    /// Returns the prelude definition for `symbol_id` when it belongs to the prelude.
    pub(crate) fn prelude_symbol_def(
        &self,
        symbol_id: SymbolId,
    ) -> Option<&InternalSymDefInfo<'data, P>> {
        let file_id = self.file_id_for_symbol(symbol_id);
        if file_id != PRELUDE_FILE_ID {
            return None;
        }
        match &self.groups[file_id.group()] {
            Group::Prelude(prelude) => Some(prelude.symbol_def(symbol_id)),
            _ => None,
        }
    }

    /// Get the version of a symbol. Only intended for diagnostic purposes.
    pub(crate) fn symbol_version_debug(&self, symbol_id: SymbolId) -> Option<String> {
        let file_id = self.file_id_for_symbol(symbol_id);
        match &self.groups[file_id.group()] {
            Group::Objects(parsed_input_objects) => {
                parsed_input_objects[file_id.file()].symbol_version_debug(symbol_id)
            }
            _ => None,
        }
    }

    pub(crate) fn flags_for_symbol(
        &self,
        per_symbol_flags: &PerSymbolFlags,
        symbol_id: SymbolId,
    ) -> ValueFlags {
        let mut flags = per_symbol_flags.flags_for_symbol(self.definition(symbol_id));
        flags.merge(per_symbol_flags.flags_for_symbol(symbol_id));
        flags
    }

    pub(crate) fn num_symbols(&self) -> usize {
        self.symbol_definitions.len()
    }

    pub(crate) fn num_regular_objects(&self) -> usize {
        self.groups
            .iter()
            .map(|group| match group {
                Group::Objects(objects) => objects.len(),
                _ => 0,
            })
            .sum()
    }

    pub(crate) fn num_lto_objects(&self) -> usize {
        self.groups
            .iter()
            .map(|group| match group {
                #[cfg(feature = "lto")]
                Group::LtoInputs(objects) => objects.len(),
                _ => 0,
            })
            .sum()
    }

    /// If we have a symbol that when demangled produces `target_name`, then return the mangled
    /// name. Note, this scans every symbol, so should only be used for debugging / diagnostic
    /// purposes.
    pub(crate) fn find_mangled_name(&self, target_name: &str) -> Option<String> {
        for i in 1..self.num_symbols() {
            let symbol_id = SymbolId(i as u32);
            let Ok(name) = self.symbol_name(symbol_id) else {
                continue;
            };

            let Ok(name) = std::str::from_utf8(name.bytes()) else {
                continue;
            };

            if demangle(name) == target_name {
                return Some(name.to_owned());
            }
        }

        None
    }

    /// Returns our mapping from symbol IDs to the IDs that define them. Definitions should be
    /// restored later by calling `restore_definitions`. While the definitions are taken, any method
    /// that requires definitions will fail.
    pub(crate) fn take_definitions(&mut self) -> Vec<SymbolId> {
        take(&mut self.symbol_definitions)
    }

    pub(crate) fn restore_definitions(&mut self, definitions: Vec<SymbolId>) {
        self.symbol_definitions = definitions;
    }

    fn borrow_atomic<'db>(&'db mut self) -> AtomicSymbolDb<'data, 'db, P> {
        let definitions = self
            .take_definitions()
            .into_iter()
            .map(|id| id.as_atomic())
            .collect();

        AtomicSymbolDb {
            db: self,
            definitions,
        }
    }

    pub(crate) fn file_id_for_symbol(&self, symbol_id: SymbolId) -> FileId {
        self.symbol_file_ids[symbol_id.as_usize()]
    }

    pub(crate) fn has_shadowed_dynamic_definition(&self, name: &PreHashedSymbolName) -> bool {
        let bucket = &self.buckets[name.hash() as usize % self.buckets.len()];
        let versioned = matches!(name, PreHashedSymbolName::Versioned(_));
        self.get(name, true).is_some_and(|id| {
            bucket
                .shadowed_dynamic_definitions
                .contains(&(id, versioned))
        })
    }

    pub(crate) fn release_alternatives(&mut self) {
        self.buckets.par_iter_mut().for_each(|bucket| {
            bucket.alternative_definitions = Default::default();
            bucket.alternative_versioned_definitions = Default::default();
        });
    }

    /// Returns whether the supplied symbol ID is the canonical ID. A symbol won't be canonical, if
    /// it resolves to a different symbol. The symbol may still be undefined.
    pub(crate) fn is_canonical(&self, symbol_id: SymbolId) -> bool {
        let resolution = self.symbol_definitions[symbol_id.as_usize()];
        resolution == symbol_id
    }

    pub(crate) fn definition(&self, symbol_id: SymbolId) -> SymbolId {
        // We need to do two steps when finding the definition for a symbol, since the definition
        // may have changed since we did the original name lookup. It would be possible to avoid
        // this, by resolving all definitions before we resolve references, except then, due to
        // archive semantics, we'd need to do two passes to resolve symbols, one to determine which
        // archive members to load, then a second to determine which symbols to use.
        let step1 = self.symbol_definitions[symbol_id.as_usize()];
        self.symbol_definitions[step1.as_usize()]
    }

    pub(crate) fn replace_definition(&mut self, symbol_id: SymbolId, new_definition: SymbolId) {
        self.symbol_definitions[symbol_id.as_usize()] = new_definition;
    }

    pub(crate) fn file<'db>(&'db self, file_id: FileId) -> SequencedInput<'db, 'data, P> {
        match &self.groups[file_id.group()] {
            Group::Prelude(prelude) => SequencedInput::Prelude(prelude),
            Group::Objects(parsed_input_objects) => {
                SequencedInput::Object(&parsed_input_objects[file_id.file()])
            }
            Group::StubLibraries(stubs) => SequencedInput::StubLibrary(&stubs[file_id.file()]),
            Group::LinkerScripts(scripts) => SequencedInput::LinkerScript(&scripts[file_id.file()]),
            Group::SyntheticSymbols(syn) => SequencedInput::SyntheticSymbols(syn),
            Group::LtoInputs(lto_objects) => SequencedInput::LtoInput(&lto_objects[file_id.file()]),
        }
    }

    pub(crate) fn output_section_id(&self, symbol_id: SymbolId) -> Option<OutputSectionId> {
        let file_id = self.file_id_for_symbol(symbol_id);
        match self.file(file_id) {
            SequencedInput::Object(obj) => {
                let local_index = symbol_id.to_input(obj.symbol_id_range);
                let sym = obj.parsed.object.symbol(local_index).ok()?;
                let sec_idx = obj.parsed.object.symbol_section(sym, local_index).ok()??;
                let part_id = self
                    .section_part_ids
                    .get(obj.section_id_range.start().as_usize() + sec_idx.0)?;
                Some(part_id.output_section_id::<P>())
            }
            SequencedInput::LinkerScript(script) => {
                let local_index = symbol_id.to_input(script.symbol_id_range);
                let def_info = script.parsed.symbol_defs.get(local_index.0)?;
                if let crate::parsing::SymbolPlacement::Redirect(redirect) = &def_info.placement {
                    redirect.loc.relative_section_id()
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    pub(crate) fn is_mapping_symbol(&self, symbol_id: SymbolId) -> bool {
        let Ok(name) = self.symbol_name(symbol_id) else {
            // We don't want to bother the caller with an error here. If there's a problem getting
            // the name, it will be reported elsewhere.
            return false;
        };
        is_mapping_symbol_name(name.bytes())
    }

    pub(crate) fn get_unversioned(
        &self,
        prehashed: &PreHashed<UnversionedSymbolName>,
    ) -> Option<SymbolId> {
        let num_buckets = self.buckets.len();
        self.buckets[prehashed.hash() as usize % num_buckets]
            .name_to_id
            .get(prehashed)
            .copied()
    }

    #[inline(always)]
    pub(crate) fn get(&self, key: &PreHashedSymbolName, allow_dynamic: bool) -> Option<SymbolId> {
        let num_buckets = self.buckets.len();

        match key {
            PreHashedSymbolName::Unversioned(key) => {
                let bucket = &self.buckets[key.hash() as usize % num_buckets];
                let symbol_id = bucket.name_to_id.get(key).copied()?;

                if !allow_dynamic && self.file(self.file_id_for_symbol(symbol_id)).is_dynamic() {
                    return bucket.get_non_dynamic(symbol_id, self);
                }

                Some(symbol_id)
            }
            PreHashedSymbolName::Versioned(key) => {
                let bucket = &self.buckets[key.hash() as usize % num_buckets];
                let symbol_id = bucket.versioned_name_to_id.get(key).copied()?;

                if !allow_dynamic && self.file(self.file_id_for_symbol(symbol_id)).is_dynamic() {
                    return bucket.get_non_dynamic(symbol_id, self);
                }

                Some(symbol_id)
            }
        }
    }

    pub(crate) fn all_unversioned_symbols(
        &self,
    ) -> impl Iterator<Item = (&PreHashed<UnversionedSymbolName<'data>>, &SymbolId)> {
        self.buckets.iter().flat_map(|b| b.name_to_id.iter())
    }

    #[inline(always)]
    pub(crate) fn resolved_symbol_strength(
        &self,
        symbol_id: SymbolId,
        resolved: &[ResolvedGroup<'data, P>],
    ) -> SymbolStrength {
        let file_id = self.file_id_for_symbol(symbol_id);
        match &resolved[file_id.group()].files[file_id.file()] {
            ResolvedFile::Object(obj) => {
                let index = obj.common.symbol_id_range.id_to_input(symbol_id);
                let Ok(symbol) = obj.common.object.symbol(index) else {
                    return SymbolStrength::Undefined;
                };
                if obj
                    .common
                    .object
                    .symbol_section(symbol, index)
                    .ok()
                    .flatten()
                    .is_some_and(|section| obj.section_groups.is_discarded(section))
                {
                    SymbolStrength::Undefined
                } else {
                    SymbolStrength::of(symbol)
                }
            }
            ResolvedFile::Dynamic(obj) => obj.common.input_symbol_strength(symbol_id),
            ResolvedFile::StubLibrary(stub) => stub.input_symbol_strength(symbol_id),
            #[cfg(feature = "lto")]
            ResolvedFile::LtoInput(resolved_obj) => {
                use crate::lto::SymbolKind;

                let SequencedInput::LtoInput(obj) = self.file(resolved_obj.file_id) else {
                    unreachable!();
                };
                if !obj.enabled {
                    return SymbolStrength::Undefined;
                }
                let local_index = symbol_id.to_input(obj.symbol_id_range);
                if resolved_obj
                    .comdat_discarded
                    .get(local_index.0)
                    .copied()
                    .unwrap_or(false)
                {
                    return SymbolStrength::Undefined;
                }
                let obj_symbol = &obj.symbols[local_index.0];
                match obj_symbol.kind {
                    Some(SymbolKind::Def) => SymbolStrength::Strong,
                    Some(SymbolKind::WeakDef) => SymbolStrength::Weak,
                    Some(SymbolKind::Common) => SymbolStrength::Common(obj_symbol.size),
                    _ => SymbolStrength::Undefined,
                }
            }
            _ => SymbolStrength::Undefined,
        }
    }

    /// Returns whether the def of `symbol_id` is a thread-local one. Only symbols from
    /// regular objects are considered.
    #[inline(always)]
    fn resolved_symbol_is_tls(
        &self,
        symbol_id: SymbolId,
        resolved: &[ResolvedGroup<'data, P>],
    ) -> Option<bool> {
        let file_id = self.file_id_for_symbol(symbol_id);
        let ResolvedFile::Object(obj) = &resolved[file_id.group()].files[file_id.file()] else {
            return None;
        };
        let index = obj.common.symbol_id_range.id_to_input(symbol_id);
        let symbol = obj.common.object.symbol(index).ok()?;
        Some(symbol.is_tls())
    }

    pub(crate) fn entry_point(&self) -> crate::platform::EntryPoint<'_> {
        self.args.entry_point(self.entry)
    }

    pub(crate) fn entry_symbol_name(&self) -> Option<&[u8]> {
        match self.entry_point() {
            crate::platform::EntryPoint::Symbol(name) => Some(name),
            crate::platform::EntryPoint::None | crate::platform::EntryPoint::Address(_) => None,
        }
    }

    fn apply_linker_script(&mut self, script: &InputLinkerScript<'data>) {
        for cmd in &script.script.commands {
            if let crate::linker_script::Command::Entry(symbol_name) = cmd {
                self.entry = Some(*symbol_name);
            }
        }
    }

    pub(crate) fn next_symbol_id(&self) -> SymbolId {
        self.groups.last().map_or(SymbolId::undefined(), |group| {
            let range = group.symbol_id_range();
            range.start().add_usize(range.len())
        })
    }

    pub(crate) fn new_synthetic_symbols_group(
        &mut self,
        start_stop_sections: Option<
            OutputSectionMap<Vec<crate::resolution::StartStopCandidate<P>>>,
        >,
    ) -> ResolvedSyntheticSymbols<'data, P> {
        let file_id = FileId::new(self.groups.len() as u32, 0);
        let start_symbol_id = self.next_symbol_id();

        self.groups.push(Group::SyntheticSymbols(SyntheticSymbols {
            file_id,
            symbol_id_range: SymbolIdRange::input(start_symbol_id, 0),
        }));

        ResolvedSyntheticSymbols {
            file_id,
            start_symbol_id,
            symbol_definitions: Vec::new(),
            start_stop_sections,
        }
    }

    fn add_version_script_from_linker_scripts(
        &mut self,
        linker_scripts: &[InputLinkerScript<'data>],
    ) -> Result {
        for script in linker_scripts {
            // Check if the linker script contains a VERSION command
            if let Some(version_content) = script.script.get_version_script_content() {
                if !self.version_script.is_empty() {
                    bail!("Multiple version scripts provided");
                }

                self.version_script = VersionScript::parse(crate::input_data::ScriptData {
                    raw: version_content,
                })?;
            }
        }

        Ok(())
    }

    pub(crate) fn groups_reserve(&mut self, additional: usize) {
        self.groups.reserve(additional);
    }

    pub(crate) fn next_group_index(&self) -> u32 {
        self.groups.len() as u32
    }

    pub(crate) fn add_group(&mut self, group: Group<'data, P>) {
        self.groups.push(group);
    }

    /// Inserts a definition only if none of its lookup names are already retained.
    pub(crate) fn insert_new_symbol(
        &mut self,
        name: &P::RawSymbolName<'data>,
        symbol_id: SymbolId,
    ) -> Result {
        let unversioned = UnversionedSymbolName::prehashed(name.name());

        let versioned = name
            .version_name()
            .map(|version| VersionedSymbolName::prehashed(unversioned, version));

        let bucket_index = unversioned.hash() as usize % self.buckets.len();
        let bucket = &mut self.buckets[bucket_index];

        if (name.is_default() && bucket.name_to_id.contains_key(&unversioned))
            || versioned.is_some_and(|key| bucket.versioned_name_to_id.contains_key(&key))
        {
            bail!("New global `{name}` conflicts with a retained symbol");
        }

        if name.is_default() {
            bucket.name_to_id.insert(unversioned, symbol_id);
        }

        if let Some(versioned) = versioned {
            bucket.versioned_name_to_id.insert(versioned, symbol_id);
        }

        Ok(())
    }

    /// Removes a definition's lookup names without selecting alternatives.
    pub(crate) fn remove_symbol_names(
        &mut self,
        name: &P::RawSymbolName<'data>,
        symbol_id: SymbolId,
    ) {
        let unversioned = UnversionedSymbolName::prehashed(name.name());

        let versioned = name
            .version_name()
            .map(|version| VersionedSymbolName::prehashed(unversioned, version));

        let remove_unversioned = name.is_default()
            && self
                .get_unversioned(&unversioned)
                .is_some_and(|id| self.definition(id) == symbol_id);

        let remove_versioned = versioned.is_some_and(|key| {
            self.get(&PreHashedSymbolName::Versioned(key), true)
                .is_some_and(|id| self.definition(id) == symbol_id)
        });

        let bucket_index = unversioned.hash() as usize % self.buckets.len();
        let bucket = &mut self.buckets[bucket_index];

        if remove_unversioned {
            bucket.name_to_id.remove(&unversioned);
        }

        if remove_versioned {
            bucket.versioned_name_to_id.remove(&versioned.unwrap());
        }
    }

    /// Registers an object version without inserting competing definitions into the name table.
    pub(crate) fn add_replacement_object(
        &mut self,
        parsed: crate::parsing::ParsedInputObject<'data, P>,
        per_symbol_flags: &mut PerSymbolFlags,
    ) -> &'data SequencedInputObject<'data, P> {
        let symbol_id_range = SymbolIdRange::input(self.next_symbol_id(), parsed.num_symbols());
        let file_id = FileId::new(self.next_group_index(), 0);

        let section_id_range = crate::input_section_id::SectionIdRange::input(
            self.next_input_section_id,
            parsed.object.num_sections(),
        );

        self.next_input_section_id = self.next_input_section_id.add_usize(section_id_range.len());

        for (index, symbol) in parsed.object.enumerate_symbols() {
            let id = symbol_id_range.input_to_id(index);
            self.symbol_definitions.push(id);
            self.symbol_file_ids.push(file_id);

            per_symbol_flags.push(self.replacement_symbol_flags(
                &parsed.object,
                parsed.input.lib_name(),
                symbol,
            ));
        }

        let allocator = self.herd.get();

        let objects = allocator.alloc_slice_fill_iter([SequencedInputObject {
            parsed: allocator.alloc(parsed),
            symbol_id_range,
            section_id_range,
            file_id,
        }]);

        self.groups.push(Group::Objects(objects));
        &objects[0]
    }

    pub(crate) fn replacement_symbol_flags(
        &self,
        object: &P::File<'data>,
        lib_name: &'data [u8],
        symbol: &P::SymtabEntry,
    ) -> ValueFlags {
        regular_object_symbol_flags::<P>(
            object,
            symbol,
            self.args,
            self.output_kind,
            self.export_list.as_ref(),
            lib_name,
            false,
        )
    }

    pub(crate) fn disable_lto_inputs(&mut self) {
        for group in &mut self.groups {
            if let Group::LtoInputs(objects) = group {
                for obj in objects {
                    obj.enabled = false;
                }
            }
        }
    }

    pub(crate) fn is_undefined(&self, symbol_id: SymbolId) -> bool {
        let file_id = self.file_id_for_symbol(symbol_id);
        match &self.groups[file_id.group()] {
            Group::Objects(objects) => {
                let file = &objects[file_id.file()];

                let local_index = file.symbol_id_range.id_to_input(symbol_id);
                file.parsed
                    .object
                    .symbol(local_index)
                    .is_ok_and(|sym| sym.is_undefined())
            }
            // For symbols originating from linker scripts, prelude etc, we currently assume they're
            // all definitions.
            _ => false,
        }
    }

    pub(crate) fn warning(&self, message: impl Into<String>) {
        self.args.warning(message);
    }

    pub(crate) fn part_id_for_symbol(&self, symbol_id: SymbolId) -> PartId {
        let file_id = self.file_id_for_symbol(symbol_id);
        let file = self.file(file_id);
        if file.is_dynamic() {
            return crate::part_id::UNMAPPED;
        }
        let Some(input_section_id) = file.input_section_id_for_symbol(symbol_id) else {
            return crate::part_id::UNMAPPED;
        };
        self.section_part_ids[input_section_id.as_usize()]
    }
}

fn parse_retain_symbols_file<'data>(aux: &AuxiliaryFiles<'data>) -> Option<HashSet<&'data [u8]>> {
    aux.retain_symbols_data.map(|contents| {
        contents
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::as_bytes)
            .collect()
    })
}

pub(crate) fn linker_plugin_disabled_error() -> Error {
    error!("Wild was compiled without linker-plugin support, but LTO inputs were detected")
}

struct SymbolVecWriters<'out> {
    symbol_definitions_writer: sharded_vec_writer::VecWriter<'out, SymbolId>,
    per_symbol_flags_writer: sharded_vec_writer::VecWriter<'out, RawFlags>,
    symbol_file_ids_writer: sharded_vec_writer::VecWriter<'out, FileId>,
}

impl<'out> SymbolVecWriters<'out> {
    fn new(
        symbol_definitions: &'out mut Vec<SymbolId>,
        per_symbol_flags: &'out mut Vec<RawFlags>,
        symbol_file_ids: &'out mut Vec<FileId>,
    ) -> Self {
        Self {
            symbol_definitions_writer: sharded_vec_writer::VecWriter::new(symbol_definitions),
            per_symbol_flags_writer: sharded_vec_writer::VecWriter::new(per_symbol_flags),
            symbol_file_ids_writer: sharded_vec_writer::VecWriter::new(symbol_file_ids),
        }
    }

    fn new_shard<'group, 'data, P: Platform>(
        &mut self,
        group: &'group Group<'data, P>,
    ) -> SymbolWriterShard<'out, 'group, 'data, P> {
        let num_symbols = group.num_symbols();
        SymbolWriterShard {
            group,
            next: group.start_symbol_id(),
            resolutions: self.symbol_definitions_writer.take_shard(num_symbols),
            flags: self.per_symbol_flags_writer.take_shard(num_symbols),
            file_ids: self.symbol_file_ids_writer.take_shard(num_symbols),
        }
    }

    fn return_shard<'data, P: Platform>(&mut self, shard: SymbolWriterShard<'_, '_, 'data, P>) {
        self.symbol_definitions_writer
            .return_shard(shard.resolutions);
        self.per_symbol_flags_writer.return_shard(shard.flags);
        self.symbol_file_ids_writer.return_shard(shard.file_ids);
    }
}

impl<'data> SymbolBucket<'data> {
    fn add_symbol(&mut self, pending: &PendingSymbol<'data>) {
        match self.name_to_id.entry(pending.name) {
            hash_map::Entry::Occupied(entry) => {
                let first_symbol_id = *entry.get();
                self.add_extra_symbol_definition(first_symbol_id, pending.symbol_id);
            }
            hash_map::Entry::Vacant(entry) => {
                entry.insert(pending.symbol_id);
            }
        }
    }

    fn add_versioned_symbol(&mut self, pending: &PendingVersionedSymbol<'data>) {
        match self.versioned_name_to_id.entry(pending.name) {
            hash_map::Entry::Occupied(entry) => {
                let first_symbol_id = *entry.get();
                self.alternative_versioned_definitions
                    .entry(first_symbol_id)
                    .or_default()
                    .push(pending.symbol_id);
            }
            hash_map::Entry::Vacant(entry) => {
                entry.insert(pending.symbol_id);
            }
        }
    }

    fn add_extra_symbol_definition(&mut self, first_symbol_id: SymbolId, new_symbol_id: SymbolId) {
        self.alternative_definitions
            .entry(first_symbol_id)
            .or_default()
            .push(new_symbol_id);
    }

    /// Returns the selected non-dynamic alternative to the supplied symbol, if any.
    /// Among non-dynamic alternatives, selects the best one based on symbol binding:
    /// strong > GNU-unique > common (largest) > weak for ELF. Mach-O prefers weak over common.
    fn get_non_dynamic<P: Platform>(
        &self,
        symbol_id: SymbolId,
        symbol_db: &SymbolDb<'data, P>,
    ) -> Option<SymbolId> {
        let alternatives = self.alternative_definitions.get(&symbol_id)?;
        let mut selector = SymbolPrioritySelector::new();
        for &alt in alternatives {
            let file_id = symbol_db.file_id_for_symbol(alt);
            let file = symbol_db.file(file_id);
            if file.is_dynamic() {
                continue;
            }
            selector.consider(alt, file.input_symbol_strength(alt));
        }
        selector.best::<P>()
    }
}

/// For each symbol that has multiple definitions, some of which may be weak, some strong, some
/// GNU-unique, some "common" symbols and some in archive entries that weren't loaded, resolve which
/// version of the symbol we're using. ELF priority is strong, then GNU-unique, then the largest
/// common, then weak. Mach-O prefers weak over common.
pub(crate) fn resolve_alternative_symbol_definitions<'data, P: Platform>(
    symbol_db: &mut SymbolDb<'data, P>,
    per_symbol_flags: &mut PerSymbolFlags,
    resolved: &[ResolvedGroup<'data, P>],
) -> Result {
    timing_phase!("Resolve alternative symbol definitions");

    let mut buckets = take(&mut symbol_db.buckets);
    let retain_alternatives = symbol_db.num_lto_objects() > 0;
    let atomic_symbol_db = symbol_db.borrow_atomic();
    let atomic_per_symbol_flags = per_symbol_flags.borrow_atomic();
    let error_queue = SegQueue::new();
    let common_alignments = SegQueue::new();

    let transitive = OnceLock::new();
    buckets.par_iter_mut().for_each(|bucket| {
        verbose_timing_phase!("Resolve alternative for bucket");
        bucket.shadowed_dynamic_definitions.clear();

        process_alternatives(
            bucket,
            &error_queue,
            &common_alignments,
            &atomic_symbol_db,
            &atomic_per_symbol_flags,
            resolved,
            &transitive,
            false,
        );

        process_alternatives(
            bucket,
            &error_queue,
            &common_alignments,
            &atomic_symbol_db,
            &atomic_per_symbol_flags,
            resolved,
            &transitive,
            true,
        );
        if !retain_alternatives {
            bucket.alternative_definitions.clear();
            bucket.alternative_versioned_definitions.clear();
        }
    });

    drop(atomic_symbol_db);

    let mut duplicate_errors = error_queue.into_iter().collect_vec();
    duplicate_errors.sort_by_key(|e| e.to_string());

    if !duplicate_errors.is_empty() {
        let error_details = duplicate_errors
            .iter()
            .map(|e| e.to_string())
            .collect_vec()
            .join("\n");

        bail!("Duplicate symbols detected: {error_details}");
    }

    symbol_db.buckets = buckets;
    symbol_db.common_alignments = common_alignments.into_iter().collect();

    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Visibility {
    Default,
    Protected,
    Hidden,
}

/// Follow dependencies from the DSOs retained by the link. This is only needed
/// when an otherwise unused DSO defines a symbol shadowed by a regular object.
fn transitive_dependencies<'data, P: Platform>(
    groups: &[Group<'data, P>],
    resolved: &[ResolvedGroup<'data, P>],
) -> HashSet<FileId> {
    let mut inputs = HashMap::new();
    let mut pending = Vec::new();
    for group in groups {
        let Group::Objects(objects) = group else {
            continue;
        };
        for input in *objects {
            let object = &input.parsed.object;
            let Some(tags) = object.dynamic_tag_values() else {
                continue;
            };
            let name = tags.lib_name(&input.parsed.input);
            let id = input.file_id;
            if matches!(
                resolved[id.group()].files[id.file()],
                ResolvedFile::Dynamic(_)
            ) {
                pending.extend(object.needed_libraries().flatten());
                // A loaded DSO takes precedence over another input with the same name.
                inputs.insert(name, None);
            } else {
                inputs.entry(name).or_insert(Some(input));
            }
        }
    }

    let mut needed = HashSet::new();
    while let Some(name) = pending.pop() {
        // Removing the input also breaks dependency cycles.
        if let Some(Some(input)) = inputs.remove(name) {
            needed.insert(input.file_id);
            pending.extend(input.parsed.object.needed_libraries().flatten());
        }
    }
    needed
}

fn process_alternatives<'data, P: Platform>(
    bucket: &mut SymbolBucket<'data>,
    error_queue: &SegQueue<Error>,
    common_alignments: &SegQueue<(SymbolId, Alignment)>,
    symbol_db: &AtomicSymbolDb<'data, '_, P>,
    per_symbol_flags: &AtomicPerSymbolFlags,
    resolved: &[ResolvedGroup<'data, P>],
    transitive: &OnceLock<HashSet<FileId>>,
    versioned: bool,
) {
    let alternative_definitions = if versioned {
        &bucket.alternative_versioned_definitions
    } else {
        &bucket.alternative_definitions
    };
    for (&first, alternatives) in alternative_definitions {
        // Compute the most restrictive visibility of any of the alternative definitions. This is
        // the visibility we'll use for our selected symbol. This seems like odd behaviour, but it
        // matches what GNU ld appears to do and some programs will fail to link if we don't do
        // this.
        let visibility = alternatives
            .iter()
            .fold(symbol_db.input_symbol_visibility(first), |vis, id| {
                vis.max(symbol_db.input_symbol_visibility(*id))
            });

        let candidates = std::iter::once(first)
            .chain(alternatives.iter().copied())
            .map(|id| {
                if versioned {
                    let definition = symbol_db.definitions[id.as_usize()].load();
                    if !per_symbol_flags.flags_for_symbol(definition).is_dynamic() {
                        return definition;
                    }
                }
                id
            });
        match select_symbol(symbol_db, per_symbol_flags, first, candidates, resolved) {
            Ok(selected) => {
                let check_dsos = symbol_db.db.output_kind.is_executable()
                    && !per_symbol_flags.flags_for_symbol(selected).is_dynamic();
                for id in std::iter::once(first).chain(alternatives.iter().copied()) {
                    symbol_db.update_definition(id, selected);
                    if !check_dsos || !per_symbol_flags.flags_for_symbol(id).is_dynamic() {
                        continue;
                    }
                    // --as-needed can omit a direct dependency that another DSO still needs.
                    let file = symbol_db.file_id_for_symbol(id);
                    if matches!(
                        resolved[file.group()].files[file.file()],
                        ResolvedFile::Dynamic(_)
                    ) || transitive
                        .get_or_init(|| transitive_dependencies(&symbol_db.db.groups, resolved))
                        .contains(&file)
                    {
                        bucket
                            .shadowed_dynamic_definitions
                            .insert((first, versioned));
                        // A default version can also be the sole definition of foo@V,
                        // in which case there is no separate list of versioned alternatives.
                        if !versioned {
                            bucket.shadowed_dynamic_definitions.insert((id, true));
                        }
                    }
                }
                // Like GNU ld and lld, a common symbol must satisfy the alignment of all its common
                // declarations, which needn't be the largest one we selected.
                if let Some(selected_common) = symbol_db.db.input_common_symbol(selected) {
                    let max_alignment = std::iter::once(first)
                        .chain(alternatives.iter().copied())
                        // Only common declarations that are part of the link count. For example, an
                        // archive member that isn't loaded doesn't constrain the symbol.
                        .filter(|&id| {
                            matches!(
                                symbol_db.resolved_symbol_strength(id, resolved),
                                SymbolStrength::Common(_)
                            )
                        })
                        .filter_map(|id| symbol_db.db.input_common_symbol(id))
                        .map(|common| common.alignment)
                        .max()
                        .unwrap_or(selected_common.alignment);
                    if max_alignment > selected_common.alignment {
                        common_alignments.push((selected, max_alignment));
                    }
                }

                if visibility != Visibility::Default {
                    let is_partial_link = symbol_db.db.output_kind.is_partial_link();
                    handle_non_default_visibility(
                        per_symbol_flags,
                        first,
                        visibility,
                        is_partial_link,
                    );

                    for &alt in alternatives {
                        handle_non_default_visibility(
                            per_symbol_flags,
                            alt,
                            visibility,
                            is_partial_link,
                        );
                    }
                }
            }
            Err(err) => {
                error_queue.push(err);
            }
        }
    }
}

/// Update value flags for `symbol_id` given that we've now changed its visibility to something
/// other than default. Used during alternative resolution (parallel, atomic flags).
fn handle_non_default_visibility(
    per_symbol_flags: &AtomicPerSymbolFlags,
    symbol_id: SymbolId,
    visibility: Visibility,
    is_partial_link: bool,
) {
    let flags = per_symbol_flags.get_atomic(symbol_id);
    match visibility {
        Visibility::Hidden if is_partial_link => {
            // A partial link's output is an input to a later link, so the symbol must stay global
            // for that link to resolve references to it. Record that it's hidden instead.
            flags.or_assign(ValueFlags::HIDDEN);
        }
        Visibility::Hidden => {
            // Hidden merged visibility must localize the symbol so it cannot leak into dynsym.
            // However, symbols from shared libraries must not be downgraded since that would remove
            // them from the dynamic symbol table and prevent runtime resolution.
            if !flags.get().contains(ValueFlags::DYNAMIC) {
                flags.or_assign(ValueFlags::NON_INTERPOSABLE | ValueFlags::DOWNGRADE_TO_LOCAL);
            }
        }
        Visibility::Protected => {
            if !flags.get().contains(ValueFlags::DYNAMIC) {
                flags.or_assign(ValueFlags::NON_INTERPOSABLE);
            }
        }
        Visibility::Default => {}
    }
}

/// Applies visibility flags from a hidden/protected undefined reference to its definition.
/// Called during canonicalisation when we find the definition for an undefined symbol.
pub(crate) fn apply_visibility_to_definition(
    per_symbol_flags: &mut PerSymbolFlags,
    definition_id: SymbolId,
    visibility: Visibility,
    is_partial_link: bool,
) {
    match visibility {
        Visibility::Hidden if is_partial_link => {
            // As in handle_non_default_visibility: keep the symbol global, but record that it's
            // hidden.
            per_symbol_flags.set_flag(definition_id, ValueFlags::HIDDEN);
        }
        Visibility::Hidden => {
            per_symbol_flags.set_flag(
                definition_id,
                ValueFlags::NON_INTERPOSABLE | ValueFlags::DOWNGRADE_TO_LOCAL,
            );
        }
        Visibility::Protected => {
            if !per_symbol_flags
                .flags_for_symbol(definition_id)
                .contains(ValueFlags::DYNAMIC)
            {
                per_symbol_flags.set_flag(definition_id, ValueFlags::NON_INTERPOSABLE);
            }
        }
        Visibility::Default => {}
    }
}

/// Selects which version of the symbol to use. For more information on symbol priority, see
/// https://maskray.me/blog/2021-06-20-linker-symbol-resolution
#[inline(always)]
fn select_symbol<'data, P: Platform>(
    symbol_db: &AtomicSymbolDb<'data, '_, P>,
    per_symbol_flags: &AtomicPerSymbolFlags,
    first_id: SymbolId,
    mut candidates: impl Iterator<Item = SymbolId> + Clone,
    resolved: &[ResolvedGroup<'data, P>],
) -> Result<SymbolId> {
    let mut selector = SymbolPrioritySelector::new();
    let mut first_tls_definition = None;
    let mut first_non_tls_definition = None;

    for id in candidates.clone() {
        let flags = per_symbol_flags.flags_for_symbol(id);

        // Dynamic symbols, even strong ones, don't override non-dynamic weak symbols, so in this
        // first pass, we ignore dynamic symbols.
        if flags.is_dynamic() {
            continue;
        }

        let strength = symbol_db.resolved_symbol_strength(id, resolved);

        // Check for duplicate strong definitions.
        if matches!(strength, SymbolStrength::Strong)
            && let Some(existing) = selector.first_strong
            && !symbol_db.db.args.allow_multiple_definitions()
        {
            if existing == id {
                continue;
            }

            bail!(
                "{}, defined in {} and {}",
                symbol_db.symbol_name_for_display(first_id),
                symbol_db.file(symbol_db.file_id_for_symbol(existing)),
                symbol_db.file(symbol_db.file_id_for_symbol(id)),
            );
        }

        // A symbol can't be both thread-local and not, so definitions that disagree can't be
        // merged. err rather than silently picking one, which would leave some code accessing the
        // per-thread instance and other code accessing the initialisation image as if it were an
        // ordinary variable.
        if strength != SymbolStrength::Undefined {
            match symbol_db.db.resolved_symbol_is_tls(id, resolved) {
                Some(true) => {
                    first_tls_definition.get_or_insert(id);
                }
                Some(false) => {
                    first_non_tls_definition.get_or_insert(id);
                }
                None => {}
            }
        }

        selector.consider(id, strength);
    }

    if let (Some(tls), Some(non_tls)) = (first_tls_definition, first_non_tls_definition) {
        bail!(
            "{}, TLS definition in {} mismatches non-TLS definition in {}",
            symbol_db.symbol_name_for_display(first_id),
            symbol_db.file(symbol_db.file_id_for_symbol(tls)),
            symbol_db.file(symbol_db.file_id_for_symbol(non_tls)),
        );
    }

    if let Some(best) = selector.best::<P>() {
        return Ok(best);
    }

    // Any remaining definition is in a shared object. Pick the first one without checking for
    // duplicate strong definitions, since multiple shared objects may define the same symbol.
    for alt in candidates.clone() {
        let strength = symbol_db.resolved_symbol_strength(alt, resolved);
        if strength != SymbolStrength::Undefined {
            return Ok(alt);
        }
    }

    // No surviving definition remains. Prefer a loaded native object so that a live reference to
    // a discarded COMDAT definition can be diagnosed using its original symbol and section,
    // rather than resolving to an unloaded archive member or an LTO input.
    Ok(candidates
        .find(|id| {
            matches!(
                &resolved[symbol_db.file_id_for_symbol(*id).group()].files
                    [symbol_db.file_id_for_symbol(*id).file()],
                ResolvedFile::Object(_)
            )
        })
        .unwrap_or(first_id))
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(crate) enum SymbolStrength {
    /// The object containing this symbol wasn't loaded, so the definition can be ignored.
    Undefined,

    /// The object weakly defines the symbol.
    Weak,

    /// The object uses STB_GNU_UNIQUE binding.
    GnuUnique,

    /// The object strongly defines the symbol.
    Strong,

    /// The symbol is a "common" symbol with the specified size. The definition with the largest
    /// size will be selected.
    Common(u64),
}

impl SymbolStrength {
    /// Computes the binding strength of a symbol from its attributes.
    pub(crate) fn of(symbol: &impl Symbol) -> Self {
        if symbol.is_weak() {
            SymbolStrength::Weak
        } else if symbol.is_common() {
            SymbolStrength::Common(symbol.size())
        } else if symbol.is_gnu_unique() {
            SymbolStrength::GnuUnique
        } else {
            SymbolStrength::Strong
        }
    }
}

/// Accumulates symbol candidates and selects the best one based on binding priority.
/// ELF: strong > GNU-unique > common (largest) > weak.
/// Mach-O: strong > weak > common.
pub(crate) struct SymbolPrioritySelector {
    pub(crate) first_strong: Option<SymbolId>,
    first_gnu_unique: Option<SymbolId>,
    max_common: Option<(u64, SymbolId)>,
    first_weak: Option<SymbolId>,
}

impl SymbolPrioritySelector {
    pub(crate) fn new() -> Self {
        Self {
            first_strong: None,
            first_gnu_unique: None,
            max_common: None,
            first_weak: None,
        }
    }

    /// Consider a candidate symbol with the given strength.
    pub(crate) fn consider(&mut self, id: SymbolId, strength: SymbolStrength) {
        match strength {
            SymbolStrength::Strong => {
                if self.first_strong.is_none() {
                    self.first_strong = Some(id);
                }
            }
            SymbolStrength::GnuUnique => {
                if self.first_gnu_unique.is_none() {
                    self.first_gnu_unique = Some(id);
                }
            }
            SymbolStrength::Weak => {
                if self.first_weak.is_none() {
                    self.first_weak = Some(id);
                }
            }
            SymbolStrength::Common(size) => match self.max_common {
                Some((prev_size, _)) if size <= prev_size => {}
                _ => self.max_common = Some((size, id)),
            },
            SymbolStrength::Undefined => {}
        }
    }

    /// Returns the best symbol based on priority.
    pub(crate) fn best<P: Platform>(self) -> Option<SymbolId> {
        let common = self.max_common.map(|(_, id)| id);
        if P::WEAK_SYMBOLS_OVERRIDE_COMMON {
            self.first_strong.or(self.first_weak).or(common)
        } else {
            self.first_strong
                .or(self.first_gnu_unique)
                .or(common)
                .or(self.first_weak)
        }
    }
}

/// Returns whether the supplied symbol name is for a [mapping
/// symbol](https://github.com/ARM-software/abi-aa/blob/main/aaelf64/aaelf64.rst#mapping-symbols).
pub(crate) fn is_mapping_symbol_name(name: &[u8]) -> bool {
    name.starts_with(b"$x") || name.starts_with(b"$d") || name == b"L0\x01"
}

fn read_symbols<'data, P: Platform>(
    version_script: &VersionScript,
    shards: &mut [SymbolWriterShard<'_, '_, 'data, P>],
    args: &P::Args,
    export_list: Option<&ExportList<'data>>,
    output_kind: OutputKind,
) -> Result<Vec<SymbolLoadOutputs<'data>>> {
    timing_phase!("Read symbols");

    let num_buckets = num_symbol_hash_buckets(args);

    shards
        .par_iter_mut()
        .map(|shard| {
            read_symbols_for_group(
                shard,
                version_script,
                export_list,
                num_buckets,
                args,
                output_kind,
            )
        })
        .collect::<Result<Vec<SymbolLoadOutputs>>>()
}

fn read_symbols_for_group<'data, P: Platform>(
    shard: &mut SymbolWriterShard<'_, '_, 'data, P>,
    version_script: &VersionScript,
    export_list: Option<&ExportList<'data>>,
    num_buckets: usize,
    args: &P::Args,
    output_kind: OutputKind,
) -> Result<SymbolLoadOutputs<'data>> {
    verbose_timing_phase!(
        "Read group symbols",
        group_id = shard.group.group_id(),
        num_symbols = shard.group.num_symbols()
    );

    let mut outputs = SymbolLoadOutputs {
        pending_symbols_by_bucket: vec![PendingSymbolHashBucket::default(); num_buckets],
    };

    match shard.group {
        Group::Prelude(prelude) => {
            prelude.load_symbols(shard, &mut outputs);
        }
        Group::Objects(parsed_input_objects) => {
            for obj in *parsed_input_objects {
                load_symbols_from_file(
                    obj,
                    version_script,
                    shard,
                    &mut outputs,
                    args,
                    export_list,
                    output_kind,
                )
                .with_context(|| format!("Failed to load symbols from `{}`", obj.parsed.input))?;
            }
        }
        Group::StubLibraries(stubs) => {
            for stub in stubs {
                load_stub_library_symbols(stub, shard, &mut outputs);
            }
        }
        Group::LinkerScripts(scripts) => {
            for script in scripts {
                load_linker_script_symbols(script, shard, &mut outputs, output_kind);
            }
        }
        Group::SyntheticSymbols(_) => {
            // Custom section start/stop symbols are generated after archive handling.
        }
        Group::LtoInputs(lto_objects) => {
            for obj in lto_objects {
                load_lto_symbols(shard, &mut outputs, obj);
            }
        }
    }

    Ok(outputs)
}

fn load_stub_library_symbols<'data, P: Platform>(
    stub: &crate::grouping::SequencedStubLibrary<'data>,
    symbols_out: &mut SymbolWriterShard<'_, '_, 'data, P>,
    outputs: &mut SymbolLoadOutputs<'data>,
) {
    for (offset, symbol_name) in stub
        .defined_symbols
        .symbols
        .iter()
        .chain(stub.defined_symbols.weak_symbols.iter())
        .enumerate()
    {
        let symbol_id = stub.symbol_id_range.offset_to_id(offset);
        outputs.add_non_versioned(PendingSymbol::new(symbol_id, symbol_name.as_bytes()));
        symbols_out.set_next(ValueFlags::DYNAMIC, symbol_id, stub.file_id);
    }
}

fn load_lto_symbols<'data, P: Platform>(
    symbols_out: &mut SymbolWriterShard<'_, '_, 'data, P>,
    outputs: &mut SymbolLoadOutputs<'data>,
    obj: &crate::lto::LtoInput<'data>,
) {
    for (symbol_id, sym) in obj.symbols_iter() {
        if sym.is_definition() {
            if let Some(version) = sym.version {
                outputs.add_versioned(PendingVersionedSymbol::from_prehashed(
                    symbol_id,
                    UnversionedSymbolName::prehashed(sym.name.bytes()),
                    version,
                ));
            } else {
                outputs.add_non_versioned(PendingSymbol::new(symbol_id, sym.name.bytes()));
            }
            symbols_out.set_next(ValueFlags::empty(), symbol_id, obj.file_id);
        } else {
            symbols_out.set_next(ValueFlags::empty(), SymbolId::undefined(), obj.file_id);
        }
    }
}

fn populate_symbol_db<'data>(
    buckets: &mut [SymbolBucket<'data>],
    per_group_outputs: &[SymbolLoadOutputs<'data>],
) {
    timing_phase!("Populate symbol map");

    buckets.par_iter_mut().enumerate().for_each(|(b, bucket)| {
        verbose_timing_phase!("Process symbol bucket");

        // The following approximation should be an upper bound on the number of global
        // names we'll have. There will likely be at least a few global symbols with the
        // same name, in which case the actual number will be slightly smaller.
        let approx_num_symbols = per_group_outputs
            .iter()
            .map(|s| s.pending_symbols_by_bucket[b].symbols.len())
            .sum();
        bucket.name_to_id.reserve(approx_num_symbols);

        for outputs in per_group_outputs {
            let pending = &outputs.pending_symbols_by_bucket[b];

            for symbol in &pending.symbols {
                bucket.add_symbol(symbol);
            }

            for symbol in &pending.versioned_symbols {
                bucket.add_versioned_symbol(symbol);
            }
        }
    });
}

fn load_linker_script_symbols<'data, P: Platform>(
    script: &SequencedLinkerScript<'data, P>,
    symbols_out: &mut SymbolWriterShard<'_, '_, 'data, P>,
    outputs: &mut SymbolLoadOutputs<'data>,
    output_kind: OutputKind,
) {
    for (offset, definition) in script.parsed.symbol_defs.iter().enumerate() {
        let symbol_id = script.symbol_id_range.offset_to_id(offset);

        if !definition.name.is_empty() {
            outputs.add_non_versioned(PendingSymbol::from_prehashed(
                symbol_id,
                PreHashed::new(
                    UnversionedSymbolName::new(definition.name),
                    hash_bytes(definition.name),
                ),
            ));
        }

        let mut flags = if output_kind.is_shared_object() {
            ValueFlags::empty()
        } else {
            ValueFlags::NON_INTERPOSABLE
        };

        flags |= ValueFlags::LINKER_SCRIPT;

        // PROVIDE_HIDDEN symbols have hidden visibility, which means they should be
        // non-interposable and not exported to dynamic symbol table.
        if definition.symbol.is_hidden() {
            flags |= ValueFlags::DOWNGRADE_TO_LOCAL | ValueFlags::NON_INTERPOSABLE;
        }
        symbols_out.set_next(flags, symbol_id, script.file_id);
    }
}

fn load_symbols_from_file<'data, P: Platform>(
    s: &SequencedInputObject<'data, P>,
    version_script: &VersionScript,
    symbols_out: &mut SymbolWriterShard<'_, '_, 'data, P>,
    outputs: &mut SymbolLoadOutputs<'data>,
    args: &P::Args,
    export_list: Option<&ExportList<'data>>,
    output_kind: OutputKind,
) -> Result {
    if s.is_dynamic() {
        DynamicObjectSymbolLoader::new(&s.parsed.object)?.load_symbols(
            s.file_id,
            symbols_out,
            outputs,
        )
    } else {
        RegularObjectSymbolLoader {
            object: &s.parsed.object,
            args,
            version_script,
            archive_semantics: s.parsed.input.has_archive_semantics(),
            lib_name: s.parsed.input.lib_name(),
            export_list,
            output_kind,
        }
        .load_symbols(s.file_id, symbols_out, outputs)
    }
}

struct SymbolWriterShard<'out, 'group, 'data, P: Platform> {
    group: &'group Group<'data, P>,
    resolutions: sharded_vec_writer::Shard<'out, SymbolId>,
    flags: sharded_vec_writer::Shard<'out, RawFlags>,
    file_ids: sharded_vec_writer::Shard<'out, FileId>,
    next: SymbolId,
}

impl<'out, 'group, 'data, P: Platform> SymbolWriterShard<'out, 'group, 'data, P> {
    fn set_next(&mut self, flags: ValueFlags, resolution: SymbolId, file_id: FileId) {
        self.flags.push(flags.raw());
        self.resolutions.push(resolution);
        self.file_ids.push(file_id);
        self.next = SymbolId::from_usize(self.next.as_usize() + 1);
    }
}

trait SymbolLoader<'data, P: Platform> {
    fn load_symbols(
        &self,
        file_id: FileId,
        symbols_out: &mut SymbolWriterShard<'_, '_, 'data, P>,
        outputs: &mut SymbolLoadOutputs<'data>,
    ) -> Result {
        let base_symbol_id = symbols_out.next;

        for symbol in self.object().symbols_iter() {
            let symbol_id = symbols_out.next;
            let mut flags = self.compute_value_flags(symbol);
            let local_index = symbol_id.offset_from(base_symbol_id);

            if symbol.is_undefined() || self.should_ignore_symbol(symbol) {
                symbols_out.set_next(flags, SymbolId::undefined(), file_id);
                continue;
            }

            let resolution = symbol_id;

            if symbol.is_local() {
                symbols_out.set_next(flags, resolution, file_id);
                continue;
            }

            let info = self.get_symbol_name_and_version(symbol, local_index)?;

            let name = UnversionedSymbolName::prehashed(info.name());

            if self.should_downgrade_to_local(&name) {
                flags |= ValueFlags::DOWNGRADE_TO_LOCAL;
                // If we're downgrading to a local, then we're writing a shared object. Shared
                // objects should never bypass the GOT for TLS variables. However, if we're
                // downgrading all symbols by default, that'd add the flag to all symbols, so we
                // have to do this later.
                if !self.downgrades_all() && !symbol.is_tls() {
                    flags |= ValueFlags::NON_INTERPOSABLE;
                }
            }

            if info.is_default() {
                let pending = PendingSymbol::from_prehashed(symbol_id, name);
                outputs.add_non_versioned(pending);
            }

            if let Some(version) = info.version_name() {
                let pending = PendingVersionedSymbol::from_prehashed(symbol_id, name, version);
                outputs.add_versioned(pending);
            }

            symbols_out.set_next(flags, resolution, file_id);
        }

        Ok(())
    }

    fn object(&self) -> &P::File<'data>;

    fn compute_value_flags(&self, symbol: &P::SymtabEntry) -> ValueFlags;

    /// Returns whether we should downgrade a symbol with the specified name to be a local.
    fn should_downgrade_to_local(&self, _name: &PreHashed<UnversionedSymbolName>) -> bool {
        false
    }

    /// Returns whether we will downgrade all symbols by default and later upgrade some to global.
    fn downgrades_all(&self) -> bool {
        false
    }

    /// Returns whether the supplied symbol should be ignored.
    fn should_ignore_symbol(&self, _symbol: &P::SymtabEntry) -> bool {
        false
    }

    fn get_symbol_name_and_version(
        &self,
        symbol: &P::SymtabEntry,
        local_index: usize,
    ) -> Result<P::RawSymbolName<'data>>;
}

struct RegularObjectSymbolLoader<'a, 'data, P: Platform> {
    object: &'a P::File<'data>,
    args: &'a P::Args,
    version_script: &'a VersionScript<'a>,
    archive_semantics: bool,
    lib_name: &'data [u8],
    export_list: Option<&'a ExportList<'a>>,
    output_kind: OutputKind,
}

struct DynamicObjectSymbolLoader<'a, 'data, P: Platform> {
    object: &'a P::File<'data>,
    version_names: P::VersionNames<'data>,
}

impl<'a, 'data, P: Platform> DynamicObjectSymbolLoader<'a, 'data, P> {
    fn new(object: &'a P::File<'data>) -> Result<Self> {
        let version_names = object.get_version_names()?;
        Ok(Self {
            object,
            version_names,
        })
    }
}

fn regular_object_symbol_flags<'data, P: Platform>(
    object: &P::File<'data>,
    sym: &P::SymtabEntry,
    args: &P::Args,
    output_kind: OutputKind,
    export_list: Option<&ExportList<'_>>,
    lib_name: &'data [u8],
    archive_semantics: bool,
) -> ValueFlags {
    let is_undefined = sym.is_undefined();

    let non_interposable = P::is_symbol_non_interposable(
        object,
        args,
        sym,
        output_kind,
        export_list,
        lib_name,
        archive_semantics,
        is_undefined,
    );

    let mut flags: ValueFlags = if sym.is_absolute() {
        ValueFlags::ABSOLUTE
    } else if sym.is_ifunc() {
        ValueFlags::IFUNC
    } else if is_undefined {
        // For undefined symbols, we tweak some of the flags later on in
        // `canonicalise_undefined_symbols`. We can't make those decisions now because we don't
        // know whether the symbol will remain undefined.
        ValueFlags::ABSOLUTE
    } else {
        ValueFlags::empty()
    };

    if non_interposable {
        flags |= ValueFlags::NON_INTERPOSABLE;
    }

    flags
}

impl<'data, P: Platform> SymbolLoader<'data, P> for RegularObjectSymbolLoader<'_, 'data, P> {
    fn compute_value_flags(&self, sym: &P::SymtabEntry) -> ValueFlags {
        regular_object_symbol_flags::<P>(
            self.object,
            sym,
            self.args,
            self.output_kind,
            self.export_list,
            self.lib_name,
            self.archive_semantics,
        )
    }

    fn should_downgrade_to_local(&self, name: &PreHashed<UnversionedSymbolName>) -> bool {
        match self.version_script {
            // We first downgrade all symbols when using a Rust version script.
            // We're gonna set the ones that are exported back to global later.
            VersionScript::Rust(_) => true,
            VersionScript::Regular(version_script) => version_script.is_local(name),
        }
    }

    fn downgrades_all(&self) -> bool {
        matches!(self.version_script, VersionScript::Rust(_))
    }

    fn get_symbol_name_and_version(
        &self,
        symbol: &P::SymtabEntry,
        _local_index: usize,
    ) -> Result<P::RawSymbolName<'data>> {
        Ok(<P::RawSymbolName<'data> as platform::RawSymbolName>::parse(
            self.object.symbol_name(symbol)?,
        ))
    }

    fn object(&self) -> &P::File<'data> {
        self.object
    }
}

impl<'data, P: Platform> SymbolLoader<'data, P> for DynamicObjectSymbolLoader<'_, 'data, P> {
    fn compute_value_flags(&self, symbol: &P::SymtabEntry) -> ValueFlags {
        let mut flags = ValueFlags::DYNAMIC;
        if symbol.is_func() || symbol.is_ifunc() {
            flags |= ValueFlags::DYNAMIC_FUNCTION;
        }
        if symbol.is_undefined() {
            flags |= ValueFlags::ABSOLUTE;
        }
        flags
    }

    fn get_symbol_name_and_version(
        &self,
        symbol: &P::SymtabEntry,
        local_index: usize,
    ) -> Result<P::RawSymbolName<'data>> {
        self.object
            .get_symbol_name_and_version(symbol, local_index, &self.version_names)
    }

    fn object(&self) -> &P::File<'data> {
        self.object
    }

    fn should_ignore_symbol(&self, symbol: &P::SymtabEntry) -> bool {
        // Shared objects shouldn't export hidden symbols. If for some reason they do, ignore them.
        symbol.is_hidden()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SymbolDebug<'a, 'data, P: Platform> {
    db: &'a SymbolDb<'data, P>,
    symbol_id: SymbolId,
    per_symbol_flags: &'a dyn FlagsForSymbol,
}

impl<'a, 'data, P: Platform> std::fmt::Display for SymbolDebug<'a, 'data, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let symbol_id = self.symbol_id;
        let definition = self.db.definition(symbol_id);
        let file_id = self.db.file_id_for_symbol(symbol_id);
        let file = self.db.file(file_id);
        let symbol_id_range = file.symbol_id_range();

        if !symbol_id_range.contains(symbol_id) {
            write!(
                f,
                "SymbolId {symbol_id} is owned by {file_id}, but that file has range {}..{}",
                symbol_id_range.start(),
                symbol_id_range.start().add_usize(symbol_id_range.len())
            )?;
            // If ID ranges or file mappings are wrong, then the code later in this method, e.g.
            // `id_to_offset` or `symbol_name` will panic.
            return Ok(());
        }

        let local_index = symbol_id.to_offset(symbol_id_range);
        let symbol_name = self
            .db
            .symbol_name(symbol_id)
            .unwrap_or_else(|_| UnversionedSymbolName::new(b"??"));

        if definition.is_undefined() {
            write!(f, "undefined ")?;
        }

        if symbol_name.bytes().is_empty() {
            match file {
                SequencedInput::Prelude(_) => write!(f, "<unnamed internal symbol>")?,
                SequencedInput::Object(o) => {
                    let symbol_index = symbol_id.to_input(symbol_id_range);
                    if let Some(section_name) = o
                        .parsed
                        .object
                        .symbol(symbol_index)
                        .ok()
                        .and_then(|symbol| {
                            o.parsed
                                .object
                                .symbol_section(symbol, symbol_index)
                                .ok()
                                .flatten()
                        })
                        .map(|section_index| o.parsed.object.section_display_name(section_index))
                    {
                        write!(f, "section `{section_name}`")?;
                    } else {
                        write!(f, "<unnamed symbol>")?;
                    }
                }
                SequencedInput::StubLibrary(s) => {
                    write!(f, "<unnamed Mach-O stub library symbol from `{}`>", s.input)?;
                }
                SequencedInput::LinkerScript(s) => {
                    write!(f, "Symbol from linker script `{}`", s.parsed.input)?;
                }
                SequencedInput::SyntheticSymbols(_) => {
                    write!(f, "<unnamed custom-section symbol>")?;
                }
                SequencedInput::LtoInput(_) => write!(f, "<unnamed symbol from LTO object>")?,
            }
        } else {
            write!(f, "symbol `{}`", self.db.symbol_name_for_display(symbol_id))?;
        }

        write!(
            f,
            " ({symbol_id} local={local_index}) in file #{file_id} ({file})"
        )?;

        if symbol_id != definition && !definition.is_undefined() {
            let definition_file_id = self.db.file_id_for_symbol(definition);
            let definition_file = self.db.file(definition_file_id);
            write!(
                f,
                " defined as {definition} in file #{definition_file_id} ({definition_file})"
            )?;
        }

        let flags = self.per_symbol_flags.flags_for_symbol(symbol_id);
        write!(f, " ({flags})")?;

        Ok(())
    }
}

impl SymbolId {
    pub(crate) fn undefined() -> Self {
        Self(0)
    }

    pub(crate) fn from_usize(value: usize) -> SymbolId {
        Self::new(u32::try_from(value).expect("Symbols overflowed 32 bits"))
    }

    pub(crate) fn as_usize(self) -> usize {
        self.0 as usize
    }

    const fn new(value: u32) -> SymbolId {
        SymbolId(value)
    }

    pub(crate) fn offset_from(self, base: SymbolId) -> usize {
        (self.0 - base.0) as usize
    }

    pub(crate) fn to_offset(self, range: SymbolIdRange) -> usize {
        range.id_to_offset(self)
    }

    pub(crate) fn to_input(self, range: SymbolIdRange) -> object::SymbolIndex {
        range.id_to_input(self)
    }

    pub(crate) fn is_undefined(self) -> bool {
        self.0 == 0
    }

    pub(crate) fn next(self) -> Self {
        Self(self.0 + 1)
    }

    fn as_atomic(self) -> AtomicSymbolId {
        AtomicSymbolId(AtomicU32::new(self.0))
    }
}

impl AtomicSymbolId {
    fn load(&self) -> SymbolId {
        SymbolId(self.0.load(Ordering::Relaxed))
    }

    fn store(&self, selected: SymbolId) {
        self.0.store(selected.0, Ordering::Relaxed);
    }

    fn into_non_atomic(self) -> SymbolId {
        SymbolId(self.0.into_inner())
    }
}

impl TryFrom<usize> for SymbolId {
    type Error = crate::error::Error;

    fn try_from(value: usize) -> std::result::Result<Self, Self::Error> {
        Ok(SymbolId(u32::try_from(value).context("Too many symbols")?))
    }
}

impl<'data, P: Platform> Prelude<'data, P> {
    fn load_symbols(
        &self,
        symbols_out: &mut SymbolWriterShard<'_, '_, 'data, P>,
        outputs: &mut SymbolLoadOutputs<'data>,
    ) {
        for definition in &self.symbol_definitions {
            let symbol_id = symbols_out.next;
            let mut flags = match &definition.placement {
                SymbolPlacement::Undefined | SymbolPlacement::ForceUndefined => {
                    ValueFlags::ABSOLUTE
                }
                SymbolPlacement::SectionStart(_)
                | SymbolPlacement::SectionStartOffset(_, _)
                | SymbolPlacement::SectionEnd(_)
                | SymbolPlacement::TlsEnd(_)
                | SymbolPlacement::SectionGroupEnd(_)
                | SymbolPlacement::LoadBaseAddress => {
                    outputs.add_non_versioned(PendingSymbol::new(symbol_id, definition.name));
                    ValueFlags::NON_INTERPOSABLE
                }
                SymbolPlacement::PlatformSpecific(_) => {
                    outputs.add_non_versioned(PendingSymbol::new(symbol_id, definition.name));
                    ValueFlags::NON_INTERPOSABLE | ValueFlags::ABSOLUTE
                }
                SymbolPlacement::Redirect(redirect) => {
                    outputs.add_non_versioned(PendingSymbol::new(symbol_id, definition.name));
                    if matches!(redirect.loc, SymbolLoc::None) {
                        ValueFlags::NON_INTERPOSABLE | ValueFlags::ABSOLUTE
                    } else {
                        ValueFlags::NON_INTERPOSABLE
                    }
                }
            };
            if definition.symbol.is_hidden() {
                flags |= ValueFlags::DOWNGRADE_TO_LOCAL;
            }
            symbols_out.set_next(flags, symbol_id, PRELUDE_FILE_ID);
        }
    }
}

impl std::fmt::Display for SymbolId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<P: Platform> InternalSymDefInfo<'_, P> {
    pub(crate) fn section_id(&self) -> Option<OutputSectionId> {
        match self.placement {
            SymbolPlacement::Redirect(Redirect { ref loc, .. }) => loc.section_id(),
            SymbolPlacement::Undefined
            | SymbolPlacement::ForceUndefined
            | SymbolPlacement::PlatformSpecific(_) => None,
            SymbolPlacement::SectionStart(i) => Some(i),
            SymbolPlacement::SectionStartOffset(i, _) => Some(i),
            SymbolPlacement::SectionEnd(i) => Some(i),
            SymbolPlacement::TlsEnd(i) => Some(i),
            SymbolPlacement::SectionGroupEnd(i) => Some(i),
            // The other linkers attach to the closest section, but the address is nonetheless
            // outside of the selected section. It's tricky for us to find the closest section
            // at this point in the code, so we pick an arbitrary section.
            SymbolPlacement::LoadBaseAddress => P::TEXT_SECTION_ID,
        }
    }
}

impl<'data> PendingSymbol<'data> {
    fn new(symbol_id: SymbolId, name: &'data [u8]) -> PendingSymbol<'data> {
        Self::from_prehashed(symbol_id, UnversionedSymbolName::prehashed(name))
    }

    fn from_prehashed(
        symbol_id: SymbolId,
        name: PreHashed<UnversionedSymbolName<'data>>,
    ) -> PendingSymbol<'data> {
        PendingSymbol { symbol_id, name }
    }
}

impl<'data> PendingVersionedSymbol<'data> {
    fn from_prehashed(
        symbol_id: SymbolId,
        name: PreHashed<UnversionedSymbolName<'data>>,
        version: &'data [u8],
    ) -> PendingVersionedSymbol<'data> {
        PendingVersionedSymbol {
            symbol_id,
            name: VersionedSymbolName::prehashed(name, version),
        }
    }
}

/// Decides how many buckets we should use for symbol names.
fn num_symbol_hash_buckets(args: &impl platform::Args) -> usize {
    args.common().available_threads.get()
}

impl<'data> SymbolLoadOutputs<'data> {
    fn add_non_versioned(&mut self, pending: PendingSymbol<'data>) {
        let num_buckets = self.pending_symbols_by_bucket.len();

        self.pending_symbols_by_bucket[pending.name.hash() as usize % num_buckets]
            .symbols
            .push(pending);
    }

    fn add_versioned(&mut self, pending: PendingVersionedSymbol<'data>) {
        let num_buckets = self.pending_symbols_by_bucket.len();

        self.pending_symbols_by_bucket[pending.name.hash() as usize % num_buckets]
            .versioned_symbols
            .push(pending);
    }
}

impl<'data, 'db, P: Platform> AtomicSymbolDb<'data, 'db, P> {
    fn input_symbol_visibility(&self, symbol_id: SymbolId) -> Visibility {
        self.db.input_symbol_visibility(symbol_id)
    }

    fn update_definition(&self, to_update: SymbolId, new_definition: SymbolId) {
        self.definitions[to_update.as_usize()].store(new_definition);
    }

    fn resolved_symbol_strength(
        &self,
        symbol_id: SymbolId,
        resolved: &[ResolvedGroup<'data, P>],
    ) -> SymbolStrength {
        self.db.resolved_symbol_strength(symbol_id, resolved)
    }

    fn symbol_name_for_display(&self, symbol_id: SymbolId) -> SymbolNameDisplay<'data> {
        self.db.symbol_name_for_display(symbol_id)
    }

    fn file(&'db self, file_id: FileId) -> SequencedInput<'db, 'data, P> {
        self.db.file(file_id)
    }

    fn file_id_for_symbol(&self, symbol_id: SymbolId) -> FileId {
        self.db.file_id_for_symbol(symbol_id)
    }
}

impl<'data, P: Platform> Drop for AtomicSymbolDb<'data, '_, P> {
    fn drop(&mut self) {
        // Convert our atomic tables back to non-atomic tables and return them to the symbol-db that
        // we took them from. This operation should be basically free, at least in optimised builds.
        self.db.restore_definitions(
            take(&mut self.definitions)
                .into_iter()
                .map(|id| id.into_non_atomic())
                .collect(),
        );
    }
}

impl ShardKey for SymbolId {
    fn zero() -> Self {
        SymbolId(0)
    }

    fn add_usize(self, offset: usize) -> Self {
        SymbolId(
            (self.as_usize() + offset)
                .try_into()
                .expect("Symbol ID overflowed 32 bits"),
        )
    }
}

impl Display for SymbolNameDisplay<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(name) = self.name {
            if let Ok(s) = std::str::from_utf8(name.bytes()) {
                if self.demangle {
                    Display::fmt(&symbolic_demangle::demangle(s), f)
                } else {
                    Display::fmt(s, f)
                }
            } else {
                write!(f, "INVALID UTF-8({:?})", name.bytes())
            }
        } else {
            write!(f, "SYMBOL-READ-ERROR")
        }
    }
}
