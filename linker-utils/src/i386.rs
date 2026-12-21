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
/// Returns the supplied i386 relocation as RelocationKindType. Returns `None` if the r_type isn't
/// recognised.
#[must_use]
#[inline(always)]
pub const fn relocation_from_raw(
    r_type: object::elf::RelocationType,
) -> Option<RelocationKindInfo> {
    let (kind, size, range) = match r_type {
        object::elf::R_386_16 => (
            RelocationKind::Absolute,
            RelocationSize::ByteSize(2),
            AllowedRange::new(-(2i64.pow(15)), 2i64.pow(16)),
        ),
        object::elf::R_386_32 => (
            RelocationKind::Absolute,
            RelocationSize::ByteSize(4),
            AllowedRange::new(-(2i64.pow(31)), 2i64.pow(32)),
        ),
        object::elf::R_386_PC32 => (
            RelocationKind::Relative,
            RelocationSize::ByteSize(4),
            AllowedRange::from_byte_size(4, Sign::Signed),
        ),
        object::elf::R_386_GOT32 => (
            RelocationKind::GotRelGotBase,
            RelocationSize::ByteSize(4),
            AllowedRange::from_byte_size(4, Sign::Signed),
        ),
        object::elf::R_386_GOTPC => (
            RelocationKind::Relative,
            RelocationSize::ByteSize(4),
            AllowedRange::from_byte_size(4, Sign::Signed),
        ),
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
