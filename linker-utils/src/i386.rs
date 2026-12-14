use crate::elf::RelocationKindInfo;
use crate::relaxation::RelocationModifier;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelaxationKind {}

impl RelaxationKind {
    pub fn apply(self, _section_bytes: &mut [u8], _offset_in_section: &mut u64, _addend: &mut i64) {
        todo!()
    }

    #[must_use]
    pub fn next_modifier(&self) -> RelocationModifier {
        todo!()
    }
}
/// Returns the supplied i386 relocation as RelocationKindType. Returns `None` if the r_type isn't
/// recognised.
#[must_use]
#[inline(always)]
pub const fn relocation_from_raw(
    _r_type: object::elf::RelocationType,
) -> Option<RelocationKindInfo> {
    None
}
