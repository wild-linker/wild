//! Helpers shared by the writers for handling DWARF debug information.

use linker_utils::elf::secnames::DEBUG_LOC_SECTION_NAME;
use linker_utils::elf::secnames::DEBUG_RANGES_SECTION_NAME;

/// Which tombstone values to write for debug relocations whose target was removed.
///
/// DWARF 5 uses zero (and one for `.debug_ranges`/`.debug_loc`), while DWARF 6 uses `-1` and `-2`.
/// The DWARF 6 constants are already emitted by wasm-ld, even though the standard isn't finalised
/// yet and some consumers still don't understand them.
///
/// TODO: Switch to [`DwarfTombstone::Dwarf6`] once consumers of the DWARF format fully support
/// the new tombstone values.
///
/// Link: <https://dwarfstd.org/issues/200609.1.html>
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DwarfTombstone {
    Dwarf5,
    Dwarf6,
}

impl DwarfTombstone {
    /// The tombstone value to write in the debug section named `section_name`.
    ///
    /// `.debug_ranges` and `.debug_loc` already use the regular tombstone value as a base address
    /// selection marker (or list terminator), so they get a different value.
    pub(crate) fn value(self, section_name: &[u8]) -> u64 {
        let is_ranges_or_loc =
            section_name == DEBUG_LOC_SECTION_NAME || section_name == DEBUG_RANGES_SECTION_NAME;
        match (self, is_ranges_or_loc) {
            (DwarfTombstone::Dwarf5, false) => 0,
            (DwarfTombstone::Dwarf5, true) => 1,
            (DwarfTombstone::Dwarf6, false) => u64::MAX,
            (DwarfTombstone::Dwarf6, true) => u64::MAX - 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DwarfTombstone;

    #[test]
    fn tombstone_values_match_dwarf_version() {
        assert_eq!(DwarfTombstone::Dwarf5.value(b".debug_info"), 0);
        assert_eq!(DwarfTombstone::Dwarf5.value(b".debug_ranges"), 1);
        assert_eq!(DwarfTombstone::Dwarf5.value(b".debug_loc"), 1);

        assert_eq!(DwarfTombstone::Dwarf6.value(b".debug_info"), u64::MAX);
        assert_eq!(DwarfTombstone::Dwarf6.value(b".debug_ranges"), u64::MAX - 1);
        assert_eq!(DwarfTombstone::Dwarf6.value(b".debug_loc"), u64::MAX - 1);
    }
}
