use crate::elf::AllowedRange;
use crate::elf::RelocationKind;
use crate::elf::RelocationKindInfo;
use crate::elf::RelocationSize;
use crate::elf::Sign;
use crate::relaxation::RelocationModifier;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelaxationKind {
    NoOp,
}

impl RelaxationKind {
    pub fn apply(self, _section_bytes: &mut [u8], _offset_in_section: &mut u64, _addend: &mut i64) {
    }

    #[must_use]
    pub fn next_modifier(&self) -> RelocationModifier {
        RelocationModifier::Normal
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
