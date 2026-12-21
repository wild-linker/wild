use crate::Result;
use crate::arch::Arch;
use crate::arch::Instruction;
use crate::arch::PltEntry;
use crate::arch::Relaxation;
use crate::arch::RelaxationByteRange;
use crate::asm_diff::BasicValueKind;
use linker_utils::elf::DynamicRelocationKind;
use linker_utils::elf::RelocationKindInfo;
use linker_utils::elf::i386_rel_type_to_string;
use linker_utils::i386::RelaxationKind;
use linker_utils::utils::u32_from_slice;
use std::fmt::Display;

const BIT_CLASS: u32 = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct I386;

impl Arch for I386 {
    type RType = RType;

    type RelaxationKind = linker_utils::i386::RelaxationKind;

    type RawInstruction = iced_x86::Instruction;

    const MAX_RELAX_MODIFY_BEFORE: u64 = 0;
    const MAX_RELAX_MODIFY_AFTER: u64 = 0;

    fn next_relocation_modifier(
        relaxation_kind: Self::RelaxationKind,
    ) -> linker_utils::relaxation::RelocationModifier {
        relaxation_kind.next_modifier()
    }

    fn relaxation_byte_range(_relaxation: Relaxation<Self>) -> RelaxationByteRange {
        RelaxationByteRange {
            offset_shift: 0,
            num_bytes: 0,
        }
    }

    fn possible_relaxations_do(
        r_type: Self::RType,
        _section_kind: object::SectionKind,
        mut cb: impl FnMut(Relaxation<Self>),
    ) {
        let mut relax = |relaxation_kind, new_r_type| {
            cb(Relaxation {
                relaxation_kind,
                new_r_type: RType(new_r_type),
                alt_r_type: None,
            });
        };

        relax(RelaxationKind::NoOp, r_type.0);
    }

    fn apply_relaxation(
        relaxation_kind: Self::RelaxationKind,
        section_bytes: &mut [u8],
        offset_in_section: &mut u64,
        addend: &mut i64,
    ) -> Result<()> {
        relaxation_kind.apply(section_bytes, offset_in_section, addend);
        Ok(())
    }

    fn decode_instructions_in_range(
        section_bytes: &[u8],
        section_address: u64,
        function_offset_in_section: u64,
        range: std::ops::Range<u64>,
    ) -> Vec<Instruction<'_, Self>> {
        crate::utils::decode_x86_instructions_in_range(
            BIT_CLASS,
            section_bytes,
            section_address,
            function_offset_in_section,
            range,
        )
    }

    fn instruction_to_string(instruction: &Instruction<Self>) -> String {
        crate::utils::format_x86_instruction(&instruction.raw_instruction)
    }

    fn decode_plt_entry(plt_entry: &[u8], _plt_base: u64, _plt_offset: u64) -> Option<PltEntry> {
        const PLT_ENTRY_LENGTH: usize = 0x10;
        if plt_entry.len() != PLT_ENTRY_LENGTH {
            return None;
        }

        {
            const PLT_ENTRY_TEMPLATE: &[u8; PLT_ENTRY_LENGTH] = &[
                0xf3, 0x0f, 0x1e, 0xfb, // endbr32
                0xff, 0x25, 0x00, 0x00, 0x00, 0x00, // jmp   *{absolute GOT entry address}
                0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00, // nopw  0x0(%eax,%eax,1)
            ];
            if plt_entry[..6] == PLT_ENTRY_TEMPLATE[..6] {
                let addr = u64::from(u32_from_slice(&plt_entry[6..]));
                return Some(PltEntry::DerefJmp(addr));
            }
        }

        {
            const PLT_ENTRY_TEMPLATE: &[u8; PLT_ENTRY_LENGTH] = &[
                0xf3, 0x0f, 0x1e, 0xfb, // endbr32
                0xff, 0xa3, 0x00, 0x00, 0x00, 0x00, // jmp   *{GOT offset}(%ebx)
                0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00, // nopw  0x0(%eax,%eax,1)
            ];
            if plt_entry[..6] == PLT_ENTRY_TEMPLATE[..6] {
                let offset = i64::from(u32_from_slice(&plt_entry[6..]) as i32);
                return Some(PltEntry::GotRelativeJmp(offset));
            }
        }

        {
            const PLT_ENTRY_TEMPLATE: &[u8; PLT_ENTRY_LENGTH] = &[
                0xf3, 0x0f, 0x1e, 0xfb, // endbr32
                0x68, 0, 0, 0, 0, // push $index
                0xe9, 0, 0, 0, 0, // jmp  {plt[0]}
                0x66, 0x90, // xchg %ax,%ax
            ];
            if plt_entry[..5] == PLT_ENTRY_TEMPLATE[..5] {
                let index = u32_from_slice(&plt_entry[5..]);
                return Some(PltEntry::JumpSlot(index));
            }
        }

        {
            const PLT_ENTRY_TEMPLATE: &[u8; PLT_ENTRY_LENGTH] = &[
                0xff, 0x25, 0, 0, 0, 0, // jmp *{absolute GOT entry address}
                0x68, 0, 0, 0, 0, // push $index
                0xe9, 0, 0, 0, 0, // jmp {plt[0]}
            ];
            if plt_entry[..2] == PLT_ENTRY_TEMPLATE[..2]
                && plt_entry[6] == PLT_ENTRY_TEMPLATE[6]
                && plt_entry[11] == PLT_ENTRY_TEMPLATE[11]
            {
                let addr = u64::from(u32_from_slice(&plt_entry[2..]));
                return Some(PltEntry::DerefJmp(addr));
            }
        }

        {
            const PLT_ENTRY_TEMPLATE: &[u8; PLT_ENTRY_LENGTH] = &[
                0xff, 0xa3, 0, 0, 0, 0, // jmp *{GOT offset}(%ebx)
                0x68, 0, 0, 0, 0, // push $index
                0xe9, 0, 0, 0, 0, // jmp {plt[0]}
            ];
            if plt_entry[..2] == PLT_ENTRY_TEMPLATE[..2]
                && plt_entry[6] == PLT_ENTRY_TEMPLATE[6]
                && plt_entry[11] == PLT_ENTRY_TEMPLATE[11]
            {
                let offset = i64::from(u32_from_slice(&plt_entry[2..]) as i32);
                return Some(PltEntry::GotRelativeJmp(offset));
            }
        }

        None
    }

    fn should_chain_relocations(_chain_prefix: &[Self::RType]) -> bool {
        false
    }

    fn get_relocation_base_mask(_relocation_info: &RelocationKindInfo) -> u64 {
        u64::MAX
    }

    fn relocation_to_pc_offset(relocation_info: &RelocationKindInfo) -> u64 {
        if let linker_utils::elf::RelocationSize::ByteSize(b) = relocation_info.size {
            u64::from(b)
        } else {
            0
        }
    }

    fn is_complete_chain(_chain: impl Iterator<Item = Self::RType>) -> bool {
        true
    }

    fn get_basic_value_for_tp_offset() -> BasicValueKind {
        BasicValueKind::TlsOffset
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RType(object::elf::RelocationType);

impl crate::arch::RType for RType {
    fn from_raw(raw: object::elf::RelocationType) -> Self {
        RType(raw)
    }

    fn from_dynamic_relocation_kind(kind: DynamicRelocationKind) -> Self {
        Self::from_raw(kind.i386_r_type())
    }

    fn opt_relocation_info(self) -> Option<RelocationKindInfo> {
        linker_utils::i386::relocation_from_raw(self.0)
    }

    fn dynamic_relocation_kind(self) -> Option<DynamicRelocationKind> {
        DynamicRelocationKind::from_i386_r_type(self.0)
    }

    fn dynamic_relocation_ignores_addend(self) -> bool {
        matches!(
            self.0,
            object::elf::R_386_JMP_SLOT | object::elf::R_386_GLOB_DAT
        )
    }
}

impl Display for RType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Display::fmt(&i386_rel_type_to_string(self.0), f)
    }
}

impl crate::arch::RelaxationKind for RelaxationKind {
    fn is_no_op(self) -> bool {
        matches!(self, RelaxationKind::NoOp)
    }

    fn is_replace_with_no_op(self) -> bool {
        false
    }
}
