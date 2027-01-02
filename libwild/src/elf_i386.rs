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
use linker_utils::elf::shf;
use linker_utils::i386::RelaxationKind;
use linker_utils::relaxation::RelocationModifier;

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
        relocation_kind: <Self::Platform as Platform>::RelocationInfo,
        section_bytes: &[u8],
        offset_in_section: u64,
        flags: ValueFlags,
        output_kind: OutputKind,
        section_flags: <Self::Platform as Platform>::SectionFlags,
        _relax_deltas: Option<&linker_utils::relaxation::SectionRelaxDeltas>,
        _sym_addr: u64,
        _section_address: u64,
        _rel_addend: i64,
        _previous_relocation: Option<
            PreviousRelocationInfo<<Self::Platform as Platform>::RelocationInfo>,
        >,
    ) -> Option<Self::Relaxation> {
        let interposable = flags.is_interposable();
        let rel_info = |r_type| linker_utils::i386::relocation_from_raw(r_type).unwrap();

        // IFuncs cannot be referenced directly; they always need to go via the PLT/GOT.
        if flags.is_ifunc() {
            return match relocation_kind {
                object::elf::R_386_PC32 => Some(Relaxation {
                    kind: RelaxationKind::NoOp,
                    rel_info: rel_info(object::elf::R_386_PLT32),
                    mandatory: true,
                }),
                _ => None,
            };
        }

        if !section_flags.contains(shf::EXECINSTR) {
            return None;
        }

        let offset = offset_in_section as usize;

        match relocation_kind {
            object::elf::R_386_GOT32X
                if !interposable && offset >= 2 && section_bytes.get(offset - 2) == Some(&0x8b) =>
            {
                let modrm = *section_bytes.get(offset - 1)?;
                let is_abs_got = (modrm & 0xc7) == 0x5;
                if is_abs_got && output_kind.has_fixed_load_address() {
                    Some(Relaxation {
                        kind: RelaxationKind::MovGotToAbsolute,
                        rel_info: rel_info(object::elf::R_386_32),
                        mandatory: false,
                    })
                } else if (modrm & 0xc0) == 0x80 {
                    if output_kind.has_fixed_load_address() {
                        Some(Relaxation {
                            kind: RelaxationKind::MovGotToAbsolute,
                            rel_info: rel_info(object::elf::R_386_32),
                            mandatory: false,
                        })
                    } else if !flags.is_undefined_weak() && !flags.is_absolute() {
                        Some(Relaxation {
                            kind: RelaxationKind::MovGotToLea,
                            rel_info: rel_info(object::elf::R_386_GOTOFF),
                            mandatory: false,
                        })
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            object::elf::R_386_GOT32X
                if !interposable
                    && offset >= 2
                    && output_kind.has_fixed_load_address()
                    && matches!(section_bytes.get(offset - 2), Some(0x03 | 0x3b)) =>
            {
                let modrm = *section_bytes.get(offset - 1)?;
                if (modrm & 0xc7) == 0x5 || (modrm & 0xc0) == 0x80 {
                    let kind = match section_bytes[offset - 2] {
                        0x03 => RelaxationKind::AddGotToAbsolute,
                        0x3b => RelaxationKind::CmpGotToAbsolute,
                        _ => unreachable!(),
                    };
                    Some(Relaxation {
                        kind,
                        rel_info: rel_info(object::elf::R_386_32),
                        mandatory: false,
                    })
                } else {
                    None
                }
            }
            object::elf::R_386_GOT32X
                if !interposable && offset >= 2 && section_bytes.get(offset - 2) == Some(&0xff) =>
            {
                let (kind, r_type) = match section_bytes.get(offset - 1)? {
                    0x15 | 0x90..=0x97 => {
                        (RelaxationKind::CallGotToRelative, object::elf::R_386_PC32)
                    }
                    0x25 | 0xa0..=0xa7 => {
                        (RelaxationKind::JmpGotToRelative, object::elf::R_386_PC32)
                    }
                    0xb0..=0xb7 if output_kind.has_fixed_load_address() => {
                        (RelaxationKind::PushGotToAbsolute, object::elf::R_386_32)
                    }
                    _ => return None,
                };
                Some(Relaxation {
                    kind,
                    rel_info: rel_info(r_type),
                    mandatory: false,
                })
            }
            object::elf::R_386_PLT32 if !interposable => Some(Relaxation {
                kind: RelaxationKind::NoOp,
                rel_info: rel_info(object::elf::R_386_PC32),
                mandatory: output_kind.is_static_executable(),
            }),
            object::elf::R_386_TLS_IE if !interposable && output_kind.is_executable() => {
                let kind = if offset >= 1 && section_bytes.get(offset - 1) == Some(&0xa1) {
                    RelaxationKind::TlsIeToLeMovEax
                } else if offset >= 2 {
                    match section_bytes.get(offset - 2)? {
                        0x8b => RelaxationKind::TlsIeToLeMovReg,
                        0x03 => RelaxationKind::TlsIeToLeAddReg,
                        _ => return None,
                    }
                } else {
                    return None;
                };
                Some(Relaxation {
                    kind,
                    rel_info: rel_info(object::elf::R_386_TLS_LE),
                    mandatory: output_kind.is_static_executable(),
                })
            }
            object::elf::R_386_TLS_GOTIE
                if !interposable && output_kind.is_executable() && offset >= 2 =>
            {
                let kind = match section_bytes.get(offset - 2)? {
                    0x8b => RelaxationKind::TlsIeToLeMovReg,
                    0x03 => RelaxationKind::TlsGotIeToLeAddToLea,
                    _ => return None,
                };
                Some(Relaxation {
                    kind,
                    rel_info: rel_info(object::elf::R_386_TLS_LE),
                    mandatory: output_kind.is_static_executable(),
                })
            }
            object::elf::R_386_TLS_GD if output_kind.is_executable() && offset >= 2 => {
                let start = if section_bytes.get(offset - 2) == Some(&0x04) {
                    offset.checked_sub(3)?
                } else {
                    offset - 2
                };
                if section_bytes.len() < start + 12 {
                    return None;
                }
                if interposable {
                    Some(Relaxation {
                        kind: RelaxationKind::TlsGdToIe,
                        rel_info: rel_info(object::elf::R_386_TLS_GOTIE),
                        mandatory: false,
                    })
                } else {
                    Some(Relaxation {
                        kind: RelaxationKind::TlsGdToLe,
                        rel_info: rel_info(object::elf::R_386_TLS_LE_32),
                        mandatory: output_kind.is_static_executable(),
                    })
                }
            }
            object::elf::R_386_TLS_LDM
                if output_kind.is_executable()
                    && offset >= 2
                    && section_bytes.len() >= offset + 10 =>
            {
                let kind = if section_bytes.get(offset + 4) == Some(&0xe8) {
                    RelaxationKind::TlsLdToLePlt
                } else {
                    RelaxationKind::TlsLdToLeGot
                };
                Some(Relaxation {
                    kind,
                    rel_info: rel_info(object::elf::R_386_NONE),
                    mandatory: output_kind.is_static_executable(),
                })
            }
            object::elf::R_386_TLS_GOTDESC
                if output_kind.is_executable()
                    && matches!(
                        section_bytes.get(offset.checked_sub(2)?..offset),
                        Some(&[0x8d, modrm]) if (modrm & 0xc0) == 0x80
                    ) =>
            {
                if interposable {
                    Some(Relaxation {
                        kind: RelaxationKind::TlsGotDescToIe,
                        rel_info: rel_info(object::elf::R_386_TLS_GOTIE),
                        mandatory: false,
                    })
                } else {
                    Some(Relaxation {
                        kind: RelaxationKind::TlsGotDescToLe,
                        rel_info: rel_info(object::elf::R_386_TLS_LE),
                        mandatory: output_kind.is_static_executable(),
                    })
                }
            }
            object::elf::R_386_TLS_DESC_CALL
                if !interposable
                    && output_kind.is_executable()
                    && section_bytes.len() >= offset + 2 =>
            {
                Some(Relaxation {
                    kind: RelaxationKind::TlsDescCallToNop,
                    rel_info: rel_info(object::elf::R_386_NONE),
                    mandatory: output_kind.is_static_executable(),
                })
            }
            _ => None,
        }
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
