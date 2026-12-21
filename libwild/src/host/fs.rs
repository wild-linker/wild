//! Host filesystem services: reading inputs, output preallocation and page advice, file
//! permissions, symlinks and path conversion.

pub(crate) use super::imp::fs::InputBytes;
pub(crate) use super::imp::fs::advise_huge_pages;
pub(crate) use super::imp::fs::create_symlink;
pub(crate) use super::imp::fs::filesystem_info;
pub(crate) use super::imp::fs::invalidate_mapped_output;
pub(crate) use super::imp::fs::is_same_file;
pub(crate) use super::imp::fs::make_executable;
pub(crate) use super::imp::fs::may_have_multiple_links;
pub(crate) use super::imp::fs::path_from_bytes;
pub(crate) use super::imp::fs::preallocate;
pub(crate) use super::imp::fs::read_input;
pub(crate) use super::imp::fs::release_input_memory;

/// What we learn about the filesystem that holds an output file.
// Only constructed on hosts whose tree detects filesystems.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct FilesystemInfo {
    pub(crate) kind: FilesystemKind,
    /// Free bytes, or `None` if the filesystem reports no size, as tmpfs does with `size=0`. Counted
    /// in blocks, which is right for tmpfs but may not be where the fragment size differs.
    pub(crate) available_space: Option<u64>,
}

/// The kinds of filesystem that change wild's default output strategy.
// Only constructed on hosts whose tree detects filesystems.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilesystemKind {
    Btrfs,
    Vfat,
    /// ext2, ext3 or ext4. They share a superblock magic.
    Ext4,
    Xfs,
    Tmpfs,
    Other,
}
