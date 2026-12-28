use crate::OutputKind;
use crate::elf::Elf32;
use crate::elf::PLT_ENTRY_SIZE;
use crate::error::Context;
use crate::error::Result;
use crate::platform::Platform;
use crate::platform::PreviousRelocationInfo;
use crate::value_flags::ValueFlags;
use linker_utils::elf::DynamicRelocationKind;
use linker_utils::elf::RelocationKind;
use linker_utils::elf::RelocationKindInfo;
use linker_utils::elf::i386_rel_type_to_string;
use linker_utils::relaxation::RelocationModifier;
use linker_utils::x86_64::RelaxationKind;

pub(crate) struct ElfI386;

const PLT_ENTRY_TEMPLATE: &[u8] = &[
    0xf3, 0x0f, 0x1e, 0xfb, // endbr32
    0xff, 0x00, 0x00, 0x00, 0x00, 0x00, // jmp *{relative/absolute GOT address}(%ebx)
    0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00, // nopw 0x0(%eax,%eax,1)
];

const _ASSERTS: () = {
    assert!(PLT_ENTRY_TEMPLATE.len() as u64 == PLT_ENTRY_SIZE);
};

impl crate::platform::Arch for ElfI386 {
    type Relaxation = Relaxation;
    type Platform = Elf32;

    const DEFAULT_RELOCATION_TYPE: linker_utils::elf::SectionType = linker_utils::elf::sht::REL;

    fn arch_identifier() -> <Self::Platform as Platform>::ArchIdentifier {
        object::elf::EM_386
    }

    fn ifunc_address_uses_plt(output_kind: OutputKind) -> bool {
        output_kind.is_executable()
    }

    #[inline(always)]
    fn relocation_from_raw(
        r_type: <Self::Platform as Platform>::RelocationInfo,
    ) -> Result<<Self::Platform as Platform>::RelocationKindInfo> {
        linker_utils::i386::relocation_from_raw(r_type).with_context(|| {
            format!(
                "Unsupported relocation type {}",
                Self::rel_type_to_string(r_type)
            )
        })
    }

    fn get_dynamic_relocation_type(
        relocation: DynamicRelocationKind,
    ) -> <Self::Platform as Platform>::RelocationInfo {
        relocation.i386_r_type()
    }

    fn write_plt_entry(_plt_entry: &mut [u8], _got_address: u64, _plt_address: u64) -> Result {
        unreachable!("i386 uses write_plt_entry_with_got_base")
    }

    fn write_plt_entry_with_got_base(
        plt_entry: &mut [u8],
        got_address: u64,
        _plt_address: u64,
        got_base: u64,
        is_pic: bool,
    ) -> Result {
        plt_entry.copy_from_slice(PLT_ENTRY_TEMPLATE);
        let offset: [u8; 4] = if is_pic {
            plt_entry[5] = 0xa3;
            let offset: i32 = (got_address as i64 - got_base as i64)
                .try_into()
                .context("GOT entry address does not fit in 32 bits")?;
            offset.to_le_bytes()
        } else {
            plt_entry[5] = 0x25;
            let addr: u32 = got_address
                .try_into()
                .context("GOT entry address does not fit in 32 bits")?;
            addr.to_le_bytes()
        };
        plt_entry[6..10].copy_from_slice(&offset);
        Ok(())
    }

    fn rel_type_to_string(
        r_type: <Self::Platform as Platform>::RelocationInfo,
    ) -> std::borrow::Cow<'static, str> {
        i386_rel_type_to_string(r_type)
    }

    fn tp_offset_start(layout: &crate::layout::Layout<Self::Platform>) -> u64 {
        layout.tls_end_address()
    }

    fn get_property_class(property_type: u32) -> Option<crate::elf::PropertyClass> {
        crate::elf::x86_property_class(property_type)
    }

    fn merge_eflags(
        _eflags: impl Iterator<Item = <Self::Platform as Platform>::FileFlags>,
    ) -> Result<<Self::Platform as Platform>::FileFlags> {
        Ok(object::elf::FileFlags(0))
    }

    fn high_part_relocations() -> &'static [<Self::Platform as Platform>::RelocationInfo] {
        &[]
    }

    fn new_relaxation(
        _relocation_kind: <Self::Platform as Platform>::RelocationInfo,
        _section_bytes: &[u8],
        _offset_in_section: u64,
        _flags: ValueFlags,
        _output_kind: OutputKind,
        _section_flags: <Self::Platform as Platform>::SectionFlags,
        _relax_deltas: Option<&linker_utils::relaxation::SectionRelaxDeltas>,
        _sym_addr: u64,
        _section_address: u64,
        _rel_addend: i64,
        _previous_relocation: Option<
            PreviousRelocationInfo<<Self::Platform as Platform>::RelocationInfo>,
        >,
    ) -> Option<Self::Relaxation> {
        None
    }

    fn get_source_info<'data>(
        object: &<Self::Platform as Platform>::File<'data>,
        relocations: &<Self::Platform as Platform>::RelocationSections,
        section: &<Self::Platform as Platform>::SectionHeader,
        offset_in_section: u64,
    ) -> Result<crate::platform::SourceInfo> {
        crate::dwarf_address_info::get_source_info::<crate::elf::Class32, Self>(
            object,
            relocations,
            section,
            offset_in_section,
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Relaxation {
    kind: RelaxationKind,
    rel_info: RelocationKindInfo,
    mandatory: bool,
}

impl crate::platform::Relaxation for Relaxation {
    type RelocationKindInfo = RelocationKindInfo;

    fn apply(&self, section_bytes: &mut [u8], offset_in_section: &mut u64, addend: &mut i64) {
        self.kind.apply(section_bytes, offset_in_section, addend);
    }

    fn rel_info(&self) -> RelocationKindInfo {
        self.rel_info
    }

    fn debug_kind(&self) -> impl std::fmt::Debug {
        &self.kind
    }

    fn next_modifier(&self) -> RelocationModifier {
        self.kind.next_modifier()
    }

    fn is_mandatory(&self) -> bool {
        self.mandatory
    }

    fn needs_got_fallback(&self) -> bool {
        self.rel_info.kind == RelocationKind::Absolute
    }
}
