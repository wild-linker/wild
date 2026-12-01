use crate::Diff;
use crate::DiffValues;
use crate::Report;
use crate::Result;
use crate::header_diff::DiffMode;
use crate::header_diff::FieldValues;
use crate::header_diff::diff_fields_generic;
use anyhow::Context as _;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use wasmparser::CompositeInnerType;
use wasmparser::Encoding;
use wasmparser::ExternalKind;
use wasmparser::FuncType;
use wasmparser::GlobalType;
use wasmparser::MemoryType;
use wasmparser::Parser;
use wasmparser::Payload;
use wasmparser::TableType;
use wasmparser::TypeRef;

const WASM_MAGIC: &[u8; 4] = b"\0asm";

pub(crate) fn is_wasm(bytes: &[u8]) -> bool {
    bytes.starts_with(WASM_MAGIC)
}

pub(crate) struct WasmBinary {
    module: Result<WasmModule>,
}

struct WasmModule {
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

impl WasmBinary {
    pub(crate) fn parse(bytes: &[u8]) -> Self {
        Self {
            module: WasmModule::parse(bytes),
        }
    }

    fn module(&self) -> Result<&WasmModule> {
        self.module.as_ref().map_err(|e| anyhow::anyhow!("{e}"))
    }
}

impl WasmModule {
    fn parse(bytes: &[u8]) -> Result<Self> {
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

pub(crate) fn report_diffs(report: &mut Report, binaries: &[WasmBinary]) {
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

    let mut all_names = BTreeSet::new();
    for exports in &per_binary {
        all_names.extend(exports.keys());
    }

    let mut mismatches = Vec::new();
    for name in all_names {
        let first = per_binary.first().and_then(|m| m.get(name));
        if per_binary.iter().skip(1).all(|m| m.get(name) != first) {
            let key = match first {
                None => format!("wasm.export.missing.{name}"),
                Some(_) if per_binary.iter().skip(1).all(|m| m.get(name).is_none()) => {
                    format!("wasm.export.extra.{name}")
                }
                Some(_) => format!("wasm.export.{name}"),
            };
            let values = per_binary
                .iter()
                .map(|m| m.get(name).map_or_default(|v| v.join(",")))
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
