use crate::Diff;
use crate::DiffValues;
use crate::Report;
use crate::Result;
use crate::header_diff::DiffMode;
use crate::header_diff::FieldValues;
use crate::header_diff::diff_fields_generic;
use anyhow::Context as _;
use itertools::Itertools as _;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::Path;
use wasmparser::CompositeInnerType;
use wasmparser::CustomSectionReader;
use wasmparser::Encoding;
use wasmparser::ExternalKind;
use wasmparser::FuncType;
use wasmparser::GlobalType;
use wasmparser::KnownCustom;
use wasmparser::MemoryType;
use wasmparser::Name;
use wasmparser::Parser;
use wasmparser::Payload;
use wasmparser::TableType;
use wasmparser::TypeRef;

const WASM_MAGIC: &[u8; 4] = b"\0asm";

pub(crate) fn is_wasm(bytes: &[u8]) -> bool {
    bytes.starts_with(WASM_MAGIC)
}

pub(crate) struct WasmBinary<'data> {
    file_name: Option<OsString>,
    module: Result<WasmModule<'data>>,
}

struct WasmModule<'data> {
    version: u16,
    encoding: Encoding,
    standard_sections: BTreeSet<&'static str>,
    types: Vec<String>,
    /// Resolved type index for every function (imported functions followed by defined functions).
    func_type_indices: Vec<u32>,
    /// Global types for every global (imported globals followed by defined globals).
    global_types: Vec<GlobalType>,
    /// Memory types for every memory (imported memories followed by defined memories).
    all_memories: Vec<MemoryType>,
    /// Table types for every table (imported tables followed by defined tables).
    all_tables: Vec<TableType>,
    /// Resolved type index for every tag (imported tags followed by defined tags).
    tag_type_indices: Vec<u32>,
    imports: Vec<WasmImport>,
    exports: Vec<WasmExport>,
    start_func: Option<u32>,
    custom_sections: Vec<CustomSectionReader<'data>>,
}

struct WasmImport {
    module: String,
    name: String,
    ty: TypeRef,
}

struct WasmExport {
    name: String,
    kind: ExternalKind,
    index: u32,
}

impl<'data> WasmBinary<'data> {
    pub(crate) fn parse(path: &Path, bytes: &'data [u8]) -> Self {
        Self {
            file_name: path.file_name().map(ToOwned::to_owned),
            module: WasmModule::parse(bytes),
        }
    }

    fn module(&self) -> Result<&WasmModule<'data>> {
        self.module.as_ref().map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn custom_sections(
        &self,
        name: &str,
    ) -> Result<impl Iterator<Item = &CustomSectionReader<'data>>> {
        Ok(self
            .module()?
            .custom_sections
            .iter()
            .filter(move |section| section.name() == name))
    }
}

impl<'data> WasmModule<'data> {
    fn parse(bytes: &'data [u8]) -> Result<Self> {
        let mut version = 0;
        let mut encoding = Encoding::Module;
        let mut standard_sections = BTreeSet::new();
        let mut types = Vec::new();
        let mut func_type_indices = Vec::new();
        let mut global_types = Vec::new();
        let mut all_memories = Vec::new();
        let mut all_tables = Vec::new();
        let mut tag_type_indices = Vec::new();
        let mut imports = Vec::new();
        let mut exports = Vec::new();
        let mut start_func = None;
        let mut custom_sections = Vec::new();

        for payload in Parser::new(0).parse_all(bytes) {
            match payload.context("Failed to parse Wasm payload")? {
                Payload::Version {
                    num, encoding: enc, ..
                } => {
                    version = num;
                    encoding = enc;
                }
                Payload::TypeSection(section) => {
                    standard_sections.insert("Type");
                    for group in section {
                        for sub_ty in group
                            .context("Invalid type group in Wasm Type section")?
                            .into_types()
                        {
                            types.push(format_composite_inner_type(&sub_ty.composite_type.inner));
                        }
                    }
                }
                Payload::ImportSection(section) => {
                    standard_sections.insert("Import");
                    for import in section.into_imports() {
                        let import = import.context("Invalid entry in Wasm Import section")?;
                        match import.ty {
                            TypeRef::Func(ty_idx) | TypeRef::FuncExact(ty_idx) => {
                                func_type_indices.push(ty_idx);
                            }
                            TypeRef::Table(table_ty) => {
                                all_tables.push(table_ty);
                            }
                            TypeRef::Memory(mem_ty) => {
                                all_memories.push(mem_ty);
                            }
                            TypeRef::Global(global_ty) => {
                                global_types.push(global_ty);
                            }
                            TypeRef::Tag(tag_ty) => {
                                tag_type_indices.push(tag_ty.func_type_idx);
                            }
                        }
                        imports.push(WasmImport {
                            module: import.module.to_owned(),
                            name: import.name.to_owned(),
                            ty: import.ty,
                        });
                    }
                }
                Payload::FunctionSection(section) => {
                    standard_sections.insert("Function");
                    for ty_idx in section {
                        let ty_idx = ty_idx.context("Invalid entry in Wasm Function section")?;
                        func_type_indices.push(ty_idx);
                    }
                }
                Payload::TableSection(section) => {
                    standard_sections.insert("Table");
                    for table in section {
                        let table = table.context("Invalid entry in Wasm Table section")?;
                        all_tables.push(table.ty);
                    }
                }
                Payload::MemorySection(section) => {
                    standard_sections.insert("Memory");
                    for memory in section {
                        let memory = memory.context("Invalid entry in Wasm Memory section")?;
                        all_memories.push(memory);
                    }
                }
                Payload::TagSection(section) => {
                    standard_sections.insert("Tag");
                    for tag in section {
                        let tag = tag.context("Invalid entry in Wasm Tag section")?;
                        tag_type_indices.push(tag.func_type_idx);
                    }
                }
                Payload::GlobalSection(section) => {
                    standard_sections.insert("Global");
                    for global in section {
                        let global = global.context("Invalid entry in Wasm Global section")?;
                        global_types.push(global.ty);
                    }
                }
                Payload::ExportSection(section) => {
                    standard_sections.insert("Export");
                    for export in section {
                        let export = export.context("Invalid entry in Wasm Export section")?;
                        exports.push(WasmExport {
                            name: export.name.to_owned(),
                            kind: export.kind,
                            index: export.index,
                        });
                    }
                }
                Payload::StartSection { func, .. } => {
                    standard_sections.insert("Start");
                    start_func = Some(func);
                }
                Payload::ElementSection(_) => {
                    standard_sections.insert("Element");
                }
                Payload::DataCountSection { .. } => {
                    standard_sections.insert("DataCount");
                }
                Payload::CodeSectionStart { .. } => {
                    standard_sections.insert("Code");
                }
                Payload::DataSection(_) => {
                    standard_sections.insert("Data");
                }
                Payload::CustomSection(section) => custom_sections.push(section),
                _ => {}
            }
        }

        Ok(Self {
            version,
            encoding,
            standard_sections,
            types,
            func_type_indices,
            global_types,
            all_memories,
            all_tables,
            tag_type_indices,
            imports,
            exports,
            start_func,
            custom_sections,
        })
    }

    fn resolve_type(&self, type_index: u32) -> String {
        self.types
            .get(type_index as usize)
            .cloned()
            .unwrap_or_else(|| format!("<invalid type index {type_index}>"))
    }

    fn resolve_func_type(&self, func_index: u32) -> String {
        self.func_type_indices.get(func_index as usize).map_or_else(
            || format!("<invalid func index {func_index}>"),
            |&ty_idx| self.resolve_type(ty_idx),
        )
    }

    fn resolve_tag_type(&self, tag_index: u32) -> String {
        self.tag_type_indices.get(tag_index as usize).map_or_else(
            || format!("<invalid tag index {tag_index}>"),
            |&ty_idx| self.resolve_type(ty_idx),
        )
    }
}

pub(crate) fn report_diffs(report: &mut Report, binaries: &[WasmBinary<'_>]) {
    // If any binary failed to parse, report that directly instead of cascading errors through
    // every section check.
    if binaries.iter().any(|b| b.module.is_err()) {
        let values = binaries
            .iter()
            .map(|b| match &b.module {
                Ok(_) => "OK".to_owned(),
                Err(e) => e.to_string(),
            })
            .collect();
        report.add_diff(Diff {
            key: "wasm.parse".to_owned(),
            values: DiffValues::PerObject(values),
        });
        return;
    }

    report.add_diffs(diff_fields_generic(
        binaries,
        read_header_fields,
        "wasm.header",
        DiffMode::Normal,
    ));
    report.add_diffs(diff_fields_generic(
        binaries,
        read_section_fields,
        "wasm.section",
        DiffMode::Normal,
    ));
    report.add_diffs(diff_fields_generic(
        binaries,
        read_import_fields,
        "wasm.import",
        DiffMode::Normal,
    ));
    report.add_diffs(diff_exports(binaries));
    report.add_diffs(diff_fields_generic(
        binaries,
        read_memory_fields,
        "wasm.memory",
        DiffMode::Normal,
    ));
    report.add_diffs(diff_fields_generic(
        binaries,
        read_table_fields,
        "wasm.table",
        DiffMode::Normal,
    ));
    report.add_diffs(diff_fields_generic(
        binaries,
        read_start_fields,
        "wasm.start",
        DiffMode::Normal,
    ));
    report.add_diffs(diff_fields_generic(
        binaries,
        read_custom_section_fields,
        "wasm.custom",
        DiffMode::Normal,
    ));
    // A section that only some binaries have is already reported under `wasm.custom.*`, so its
    // content is only compared when every binary has it.
    if all_have_custom_section(binaries, "target_features") {
        report.add_diffs(diff_fields_generic(
            binaries,
            read_target_features_fields,
            "wasm.target_features",
            DiffMode::Normal,
        ));
    }
    if all_have_custom_section(binaries, "producers") {
        report.add_diffs(diff_fields_generic(
            binaries,
            read_producers_fields,
            "wasm.producers",
            DiffMode::Normal,
        ));
    }
    if all_have_custom_section(binaries, "name") {
        report.add_diffs(diff_names(binaries));
    }
}

fn read_header_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let module = bin.module()?;
    let mut values = FieldValues::default();
    values.insert_string("version", module.version.to_string());
    values.insert_string("encoding", format!("{:?}", module.encoding));
    Ok(values)
}

fn read_section_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let module = bin.module()?;
    let mut values = FieldValues::default();
    for &sec in &module.standard_sections {
        values.insert_string(sec, "present".to_owned());
    }
    Ok(values)
}

fn read_import_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let module = bin.module()?;
    let mut values = FieldValues::default();
    for import in &module.imports {
        let key = format!("{}.{}", import.module, import.name);
        let desc = match import.ty {
            TypeRef::Func(ty_idx) | TypeRef::FuncExact(ty_idx) => {
                format!("func {}", module.resolve_type(ty_idx))
            }
            // Memory and table limits are compared separately under `wasm.memory.*` and
            // `wasm.table.*` so individual properties (like `initial`) can be ignored without
            // hiding import/export mismatches.
            TypeRef::Table(table_ty) => format!("table {}", format_table_summary(&table_ty)),
            TypeRef::Memory(mem_ty) => format!("memory {}", format_memory_summary(&mem_ty)),
            TypeRef::Global(global_ty) => format!("global {}", format_global_type(&global_ty)),
            TypeRef::Tag(tag_ty) => format!("tag {}", module.resolve_type(tag_ty.func_type_idx)),
        };
        values.insert_string_owned(key, desc);
    }
    values.sort_values();
    Ok(values)
}

fn diff_exports(binaries: &[WasmBinary]) -> Vec<Diff> {
    let mut per_binary = Vec::with_capacity(binaries.len());
    let mut errors = Vec::with_capacity(binaries.len());
    let mut has_errors = false;

    for bin in binaries {
        match read_export_map(bin) {
            Ok(exports) => {
                per_binary.push(exports);
                errors.push("OK".to_owned());
            }
            Err(e) => {
                errors.push(e.to_string());
                has_errors = true;
            }
        }
    }

    if has_errors {
        return vec![Diff {
            key: "wasm.export".to_owned(),
            values: DiffValues::PerObject(errors),
        }];
    }

    diff_named_entries(&per_binary, "wasm.export", |descs| descs.join(","))
}

/// Compares entries by name. An entry that only the references have is reported as
/// `{table_name}.missing.{name}` and one that only our file has as `{table_name}.extra.{name}`.
fn diff_named_entries<V: PartialEq>(
    per_binary: &[BTreeMap<String, V>],
    table_name: &str,
    format_value: impl Fn(&V) -> String,
) -> Vec<Diff> {
    let mut all_names = BTreeSet::new();
    for entries in per_binary {
        all_names.extend(entries.keys());
    }

    let mut mismatches = Vec::new();
    for name in all_names {
        let first = per_binary.first().and_then(|m| m.get(name));
        if per_binary.iter().skip(1).all(|m| m.get(name) != first) {
            let key = match first {
                None => format!("{table_name}.missing.{name}"),
                Some(_) if per_binary.iter().skip(1).all(|m| m.get(name).is_none()) => {
                    format!("{table_name}.extra.{name}")
                }
                Some(_) => format!("{table_name}.{name}"),
            };
            let values = per_binary
                .iter()
                .map(|m| m.get(name).map_or_default(&format_value))
                .collect();
            mismatches.push(Diff {
                key,
                values: DiffValues::PerObject(values),
            });
        }
    }
    mismatches
}

fn read_export_map(bin: &WasmBinary) -> Result<BTreeMap<String, Vec<String>>> {
    let module = bin.module()?;
    let mut values: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for export in &module.exports {
        let desc = match export.kind {
            ExternalKind::Func | ExternalKind::FuncExact => {
                format!("func {}", module.resolve_func_type(export.index))
            }
            ExternalKind::Table => module.all_tables.get(export.index as usize).map_or_else(
                || format!("table <invalid table index {}>", export.index),
                |ty| format!("table {}", format_table_summary(ty)),
            ),
            ExternalKind::Memory => module.all_memories.get(export.index as usize).map_or_else(
                || format!("memory <invalid memory index {}>", export.index),
                |ty| format!("memory {}", format_memory_summary(ty)),
            ),
            ExternalKind::Global => module.global_types.get(export.index as usize).map_or_else(
                || format!("global <invalid global index {}>", export.index),
                |ty| format!("global {}", format_global_type(ty)),
            ),
            ExternalKind::Tag => format!("tag {}", module.resolve_tag_type(export.index)),
        };
        values.entry(export.name.clone()).or_default().push(desc);
    }
    for descs in values.values_mut() {
        descs.sort();
    }
    Ok(values)
}

fn read_memory_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let module = bin.module()?;
    let mut values = FieldValues::default();
    for (idx, mem) in module.all_memories.iter().enumerate() {
        values.insert_string_owned(
            format!("{idx}.kind"),
            if mem.memory64 { "memory64" } else { "memory32" }.to_owned(),
        );
        values.insert_string_owned(format!("{idx}.initial"), mem.initial.to_string());
        values.insert_string_owned(
            format!("{idx}.max"),
            mem.maximum
                .map_or_else(|| "none".to_owned(), |m| m.to_string()),
        );
        values.insert_string_owned(format!("{idx}.shared"), mem.shared.to_string());
        if let Some(page_size_log2) = mem.page_size_log2 {
            values.insert_string_owned(format!("{idx}.page_size_log2"), page_size_log2.to_string());
        }
    }
    Ok(values)
}

fn read_table_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let module = bin.module()?;
    let mut values = FieldValues::default();
    for (idx, table) in module.all_tables.iter().enumerate() {
        values.insert_string_owned(
            format!("{idx}.element_type"),
            format!("{}", table.element_type),
        );
        values.insert_string_owned(format!("{idx}.initial"), table.initial.to_string());
        values.insert_string_owned(
            format!("{idx}.max"),
            table
                .maximum
                .map_or_else(|| "none".to_owned(), |m| m.to_string()),
        );
        values.insert_string_owned(format!("{idx}.table64"), table.table64.to_string());
        values.insert_string_owned(format!("{idx}.shared"), table.shared.to_string());
    }
    Ok(values)
}

fn read_start_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let module = bin.module()?;
    let mut values = FieldValues::default();
    if let Some(func_idx) = module.start_func {
        values.insert_string("type", module.resolve_func_type(func_idx));
    }
    Ok(values)
}

fn all_have_custom_section(binaries: &[WasmBinary], name: &str) -> bool {
    binaries.iter().all(|bin| {
        bin.custom_sections(name)
            .is_ok_and(|mut sections| sections.next().is_some())
    })
}

fn read_custom_section_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let module = bin.module()?;
    let mut values = FieldValues::default();
    for section in &module.custom_sections {
        values.insert_string_owned(section.name().to_owned(), "present".to_owned());
    }
    Ok(values)
}

fn read_target_features_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let mut values = FieldValues::default();
    for section in bin.custom_sections("target_features")? {
        let mut reader = section.data_reader();
        let count = reader
            .read_var_u32()
            .context("Invalid feature count in Wasm target_features section")?;
        for _ in 0..count {
            let prefix = reader
                .read_u8()
                .context("Invalid feature prefix in Wasm target_features section")?;
            let feature = reader
                .read_string()
                .context("Invalid feature name in Wasm target_features section")?;
            values.insert_string_owned(feature.to_owned(), char::from(prefix).to_string());
        }
        anyhow::ensure!(
            reader.eof(),
            "Trailing bytes in Wasm target_features section"
        );
    }
    Ok(values)
}

fn read_producers_fields(bin: &WasmBinary) -> Result<FieldValues> {
    let mut values = FieldValues::default();
    for section in bin.custom_sections("producers")? {
        let KnownCustom::Producers(fields) = section.as_known() else {
            anyhow::bail!("Invalid Wasm producers section");
        };
        for field in fields {
            let field = field.context("Invalid field in Wasm producers section")?;
            for value in field.values {
                let value = value.context("Invalid value in Wasm producers section")?;
                // Languages usually have no version, which would otherwise look like a missing
                // entry.
                let version = if value.version.is_empty() {
                    "present"
                } else {
                    value.version
                };
                values.insert_string_owned(
                    format!("{}.{}", field.name, value.name),
                    version.to_owned(),
                );
            }
        }
    }
    values.sort_values();
    Ok(values)
}

#[derive(Default)]
struct NameSection {
    module: Option<String>,
    /// How many times each name occurs, by kind of named item. Indices aren't kept, since they
    /// depend on how each linker orders its output.
    names: BTreeMap<&'static str, BTreeMap<String, usize>>,
}

fn diff_names(binaries: &[WasmBinary]) -> Vec<Diff> {
    let sections = binaries.iter().map(read_name_section).collect_vec();
    let mut diffs = diff_fields_generic(
        &sections,
        read_module_name_fields,
        "wasm.name",
        DiffMode::Normal,
    );
    let Ok(mut sections) = sections.into_iter().collect::<Result<Vec<_>>>() else {
        return diffs;
    };

    let kinds: BTreeSet<&str> = sections
        .iter()
        .flat_map(|section| section.names.keys().copied())
        .collect();
    for kind in kinds {
        let per_binary = sections
            .iter_mut()
            .map(|section| section.names.remove(kind).unwrap_or_default())
            .collect_vec();
        diffs.extend(diff_named_entries(
            &per_binary,
            &format!("wasm.name.{kind}"),
            usize::to_string,
        ));
    }
    diffs
}

fn read_name_section(bin: &WasmBinary) -> Result<NameSection> {
    let mut out = NameSection::default();
    for section in bin.custom_sections("name")? {
        let KnownCustom::Name(subsections) = section.as_known() else {
            anyhow::bail!("Invalid Wasm name section");
        };
        for subsection in subsections {
            let (kind, map) = match subsection.context("Invalid subsection in Wasm name section")? {
                Name::Module { name, .. } => {
                    // Linkers default the module name to the output file name, which necessarily
                    // differs between the files being compared.
                    let is_file_name = bin.file_name.as_deref().is_some_and(|f| f == name);
                    out.module = Some(if is_file_name { "<output>" } else { name }.to_owned());
                    continue;
                }
                Name::Function(map) => ("function", map),
                Name::Type(map) => ("type", map),
                Name::Table(map) => ("table", map),
                Name::Memory(map) => ("memory", map),
                Name::Global(map) => ("global", map),
                Name::Element(map) => ("element", map),
                Name::Data(map) => ("data", map),
                Name::Tag(map) => ("tag", map),
                _ => continue,
            };
            let names = out.names.entry(kind).or_default();
            for naming in map {
                let naming = naming.context("Invalid entry in Wasm name section")?;
                *names.entry(naming.name.to_owned()).or_default() += 1;
            }
        }
    }
    Ok(out)
}

fn read_module_name_fields(section: &Result<NameSection>) -> Result<FieldValues> {
    let section = section.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut values = FieldValues::default();
    if let Some(module) = &section.module {
        values.insert_string("module", module.clone());
    }
    Ok(values)
}

fn format_composite_inner_type(inner: &CompositeInnerType) -> String {
    match inner {
        CompositeInnerType::Func(func_ty) => format_func_type(func_ty),
        other => format!("{other:?}"),
    }
}

fn format_func_type(ty: &FuncType) -> String {
    let mut out = String::from("(");
    for (i, param) in ty.params().iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "{param}");
    }
    out.push_str(") -> (");
    for (i, result) in ty.results().iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "{result}");
    }
    out.push(')');
    out
}

fn format_memory_summary(mem: &MemoryType) -> String {
    let kind = if mem.memory64 { "memory64" } else { "memory32" };
    format!("{kind} shared={}", mem.shared)
}

fn format_table_summary(table: &TableType) -> String {
    let mut out = format!("{}", table.element_type);
    if table.table64 {
        out.push_str(" table64");
    }
    if table.shared {
        out.push_str(" shared");
    }
    out
}

fn format_global_type(global: &GlobalType) -> String {
    let mutability = if global.mutable { "mut" } else { "const" };
    let mut out = format!("{mutability} {}", global.content_type);
    if global.shared {
        out.push_str(" shared");
    }
    out
}
