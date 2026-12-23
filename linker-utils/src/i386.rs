use crate::elf::AllowedRange;
use crate::elf::RelocationKind;
use crate::elf::RelocationKindInfo;
use crate::elf::RelocationSize;
use crate::elf::Sign;
use crate::relaxation::RelocationModifier;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelaxationKind {
    /// Leave the instruction alone. Used when we only want to change the kind of relocation used.
    NoOp,

    /// Transforms an indirect GOT mov into an absolute mov.
    MovGotToAbsolute,

    /// Transforms an indirect GOT mov into a GOTOFF-relative lea.
    MovGotToLea,

    /// Transforms an indirect GOT call into a direct PC-relative call.
    CallGotToRelative,

    /// Transforms an indirect GOT jump into a direct PC-relative jump.
    JmpGotToRelative,

    /// Transforms an indirect GOT add into an absolute add.
    AddGotToAbsolute,

    /// Transforms an indirect GOT cmp into an absolute cmp.
    CmpGotToAbsolute,

    /// Transforms an indirect GOT push into an absolute push.
    PushGotToAbsolute,

    /// Transforms an initial-exec TLS mov into `%eax` into a local-exec mov.
    TlsIeToLeMovEax,

    /// Transforms an initial-exec TLS mov into a register into a local-exec mov.
    TlsIeToLeMovReg,

    /// Transforms an initial-exec TLS add into a local-exec add.
    TlsIeToLeAddReg,

    /// Transforms a GOT-relative initial-exec TLS add into a lea.
    TlsGotIeToLeAddToLea,

    /// Transform general dynamic (GD) into local exec.
    TlsGdToLe,

    /// Transform general dynamic (GD) into initial exec.
    TlsGdToIe,

    /// Transform local dynamic (LD) with a PLT call into local exec.
    TlsLdToLePlt,

    /// Transform local dynamic (LD) with an indirect GOT call into local exec.
    TlsLdToLeGot,

    /// Transform TLSDESC to local exec.
    TlsGotDescToLe,

    /// Transform TLSDESC to initial exec.
    TlsGotDescToIe,

    /// Convert a TLSDESC call to a no-op.
    TlsDescCallToNop,
}

impl RelaxationKind {
    pub fn apply(self, section_bytes: &mut [u8], offset_in_section: &mut u64, addend: &mut i64) {
        let offset = *offset_in_section as usize;
        match self {
            RelaxationKind::NoOp => {}
            RelaxationKind::MovGotToAbsolute => {
                let reg = (section_bytes[offset - 1] >> 3) & 7;
                section_bytes[offset - 2] = 0xc7;
                section_bytes[offset - 1] = 0xc0 | reg;
            }
            RelaxationKind::MovGotToLea => {
                section_bytes[offset - 2] = 0x8d;
            }
            RelaxationKind::CallGotToRelative => {
                section_bytes[offset - 2] = 0x67;
                section_bytes[offset - 1] = 0xe8;
                *addend -= 4;
            }
            RelaxationKind::JmpGotToRelative => {
                section_bytes[offset - 2] = 0xe9;
                section_bytes[offset + 3] = 0x90;
                *offset_in_section -= 1;
                *addend -= 4;
            }
            RelaxationKind::AddGotToAbsolute => {
                let reg = (section_bytes[offset - 1] >> 3) & 7;
                section_bytes[offset - 2] = 0x81;
                section_bytes[offset - 1] = 0xc0 | reg;
            }
            RelaxationKind::CmpGotToAbsolute => {
                let reg = (section_bytes[offset - 1] >> 3) & 7;
                section_bytes[offset - 2] = 0x81;
                section_bytes[offset - 1] = 0xf8 | reg;
            }
            RelaxationKind::PushGotToAbsolute => {
                section_bytes[offset - 2] = 0x2e;
                section_bytes[offset - 1] = 0x68;
            }
            RelaxationKind::TlsIeToLeMovEax => {
                section_bytes[offset - 1] = 0xb8;
            }
            RelaxationKind::TlsIeToLeMovReg => {
                let reg = (section_bytes[offset - 1] >> 3) & 7;
                section_bytes[offset - 2] = 0xc7;
                section_bytes[offset - 1] = 0xc0 | reg;
            }
            RelaxationKind::TlsIeToLeAddReg => {
                let reg = (section_bytes[offset - 1] >> 3) & 7;
                section_bytes[offset - 2] = 0x81;
                section_bytes[offset - 1] = 0xc0 | reg;
            }
            RelaxationKind::TlsGotIeToLeAddToLea => {
                let reg = (section_bytes[offset - 1] >> 3) & 7;
                section_bytes[offset - 2] = 0x8d;
                section_bytes[offset - 1] = 0x80 | (reg << 3) | reg;
            }
            RelaxationKind::TlsGdToLe => {
                const INST: [u8; 12] = [
                    0x65, 0xa1, 0x00, 0x00, 0x00, 0x00, // movl %gs:0, %eax
                    0x81, 0xe8, 0, 0, 0, 0, // subl $x@tpoff, %eax
                ];
                let start = if section_bytes[offset - 2] == 0x04 {
                    offset - 3
                } else {
                    offset - 2
                };
                section_bytes[start..start + INST.len()].copy_from_slice(&INST);
                *offset_in_section = (start + 8) as u64;
            }
            RelaxationKind::TlsGdToIe => {
                const INST: [u8; 12] = [
                    0x65, 0xa1, 0x00, 0x00, 0x00, 0x00, // movl %gs:0, %eax
                    0x03, 0x83, 0, 0, 0, 0, // addl x@gotntpoff(%ebx), %eax
                ];
                let start = if section_bytes[offset - 2] == 0x04 {
                    offset - 3
                } else {
                    offset - 2
                };
                section_bytes[start..start + INST.len()].copy_from_slice(&INST);
                *offset_in_section = (start + 8) as u64;
            }
            RelaxationKind::TlsLdToLePlt => {
                const INST: [u8; 11] = [
                    0x65, 0xa1, 0x00, 0x00, 0x00, 0x00, // movl %gs:0, %eax
                    0x90, // nop
                    0x8d, 0x74, 0x26, 0x00, // leal 0(%esi,1), %esi
                ];
                section_bytes[offset - 2..offset - 2 + INST.len()].copy_from_slice(&INST);
            }
            RelaxationKind::TlsLdToLeGot => {
                const INST: [u8; 12] = [
                    0x65, 0xa1, 0x00, 0x00, 0x00, 0x00, // movl %gs:0, %eax
                    0x8d, 0xb6, 0x00, 0x00, 0x00, 0x00, // leal (%esi), %esi
                ];
                section_bytes[offset - 2..offset - 2 + INST.len()].copy_from_slice(&INST);
            }
            RelaxationKind::TlsGotDescToLe => {
                section_bytes[offset - 1] = (section_bytes[offset - 1] & 0x38) | 0x05;
            }
            RelaxationKind::TlsGotDescToIe => {
                section_bytes[offset - 2] = 0x8b;
            }
            RelaxationKind::TlsDescCallToNop => {
                section_bytes[offset] = 0x66;
                section_bytes[offset + 1] = 0x90;
            }
        }
    }

    #[must_use]
    pub fn next_modifier(&self) -> RelocationModifier {
        match self {
            RelaxationKind::TlsGdToLe
            | RelaxationKind::TlsGdToIe
            | RelaxationKind::TlsLdToLePlt
            | RelaxationKind::TlsLdToLeGot => RelocationModifier::SkipNextRelocation,
            _ => RelocationModifier::Normal,
        }
    }
}
type RelocSizeAndRange = (RelocationSize, AllowedRange);

const RELOC_4_BYTE_UNSIGNED: RelocSizeAndRange = (
    RelocationSize::ByteSize(4),
    AllowedRange::from_byte_size(4, Sign::Unsigned),
);
const RELOC_4_BYTE_SIGNED: RelocSizeAndRange = (
    RelocationSize::ByteSize(4),
    AllowedRange::from_byte_size(4, Sign::Signed),
);
const RELOC_4_BYTE_MIXED: RelocSizeAndRange = (
    RelocationSize::ByteSize(4),
    AllowedRange::new(-(2i64.pow(31)), 2i64.pow(32)),
);
const RELOC_2_BYTE_SIGNED: RelocSizeAndRange = (
    RelocationSize::ByteSize(2),
    AllowedRange::from_byte_size(2, Sign::Signed),
);
const RELOC_2_BYTE_MIXED: RelocSizeAndRange = (
    RelocationSize::ByteSize(2),
    AllowedRange::new(-(2i64.pow(15)), 2i64.pow(16)),
);
const RELOC_1_BYTE_SIGNED: RelocSizeAndRange = (
    RelocationSize::ByteSize(1),
    AllowedRange::from_byte_size(1, Sign::Signed),
);
const RELOC_1_BYTE_MIXED: RelocSizeAndRange = (
    RelocationSize::ByteSize(1),
    AllowedRange::new(-(2i64.pow(7)), 2i64.pow(8)),
);
const RELOC_NONE: RelocSizeAndRange = (RelocationSize::ByteSize(0), AllowedRange::no_check());

/// Returns the supplied i386 relocation as RelocationKindType. Returns `None` if the r_type isn't
/// recognised.
#[must_use]
#[inline(always)]
pub const fn relocation_from_raw(
    r_type: object::elf::RelocationType,
) -> Option<RelocationKindInfo> {
    let (kind, (size, range)) = match r_type {
        object::elf::R_386_32 => (RelocationKind::Absolute, RELOC_4_BYTE_MIXED),
        object::elf::R_386_PC32 => (RelocationKind::Relative, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_GOT32 | object::elf::R_386_GOT32X => {
            (RelocationKind::GotRelGotBase, RELOC_4_BYTE_SIGNED)
        }
        object::elf::R_386_PLT32 => (RelocationKind::PltRelative, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_GOTOFF => (RelocationKind::SymRelGotBase, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_GOTPC => (RelocationKind::Relative, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_SIZE32 => (RelocationKind::SymbolSize, RELOC_4_BYTE_UNSIGNED),
        object::elf::R_386_16 => (RelocationKind::Absolute, RELOC_2_BYTE_MIXED),
        object::elf::R_386_PC16 => (RelocationKind::Relative, RELOC_2_BYTE_SIGNED),
        object::elf::R_386_8 => (RelocationKind::Absolute, RELOC_1_BYTE_MIXED),
        object::elf::R_386_PC8 => (RelocationKind::Relative, RELOC_1_BYTE_SIGNED),
        object::elf::R_386_TLS_GD => (RelocationKind::TlsGdGotBase, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_TLS_LDM => (RelocationKind::TlsLdGotBase, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_TLS_LDO_32 => (RelocationKind::DtpOff, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_TLS_IE => (RelocationKind::GotTpOffGot, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_TLS_GOTIE => (RelocationKind::GotTpOffGotBase, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_TLS_LE => (RelocationKind::TpOff, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_TLS_LE_32 => (RelocationKind::TpOffNeg, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_TLS_GOTDESC => (RelocationKind::TlsDescGotBase, RELOC_4_BYTE_SIGNED),
        object::elf::R_386_TLS_DESC_CALL => (RelocationKind::TlsDescCall, RELOC_NONE),
        object::elf::R_386_NONE => (RelocationKind::None, RELOC_NONE),
        _ => return None,
    };

    Some(RelocationKindInfo {
        kind,
        size,
        mask: None,
        range,
        alignment: 1,
        bias: None,
        thunkable: false,
        implicit_addend: true,
    })
}
