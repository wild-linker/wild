//! macOS host tree.

pub(crate) mod fs {
    pub(crate) use crate::host::common::advise_huge_pages_unsupported as advise_huge_pages;
    pub(crate) use crate::host::common::filesystem_info_unknown as filesystem_info;
    pub(crate) use crate::host::common::preallocate_unsupported as preallocate;
    pub(crate) use crate::host::unix::fs::InputBytes;
    pub(crate) use crate::host::unix::fs::create_symlink;
    pub(crate) use crate::host::unix::fs::is_same_file;
    pub(crate) use crate::host::unix::fs::make_executable;
    pub(crate) use crate::host::unix::fs::may_have_multiple_links;
    pub(crate) use crate::host::unix::fs::path_from_bytes;
    pub(crate) use crate::host::unix::fs::read_input;
    pub(crate) use crate::host::unix::fs::release_input_memory;

    /// Invalidates OS caches that may have observed partially written output.
    /// Seems the operation is quite expensive and makes the mmap output mode pretty heavy.
    pub(crate) fn invalidate_mapped_output(output: &mut memmap2::MmapMut, len: usize) {
        unsafe {
            libc::msync(
                output.as_mut_ptr().cast(),
                len,
                libc::MS_INVALIDATE | libc::MS_ASYNC,
            );
        }
    }
}

pub(crate) mod os {
    pub(crate) use crate::host::common::kernel_version_unknown as kernel_version;
    #[cfg(test)]
    pub(crate) use crate::host::unix::os::SANDBOXED;

    pub(crate) const IS_MACOS: bool = true;

    pub(crate) const CLANG_DRIVER_NOOP_SHORT_FLAGS: &[&str] = &[];
}

#[cfg(feature = "plugins")]
pub(crate) mod linker_plugin {
    pub(crate) use crate::host::unix::linker_plugin::OffT;
    pub(crate) use crate::host::unix::linker_plugin::PluginLibrary;
    pub(crate) use crate::host::unix::linker_plugin::SUPPORTED;
    pub(crate) use crate::host::unix::linker_plugin::file_descriptor;
    pub(crate) use crate::host::unix::linker_plugin::increase_file_limit;
}

pub(crate) mod perf {
    pub(crate) use crate::host::common::UnsupportedCounterList as CounterList;
}

pub(crate) mod cpu {
    pub(crate) use crate::host::common::no_performance_cores::CpuAffinityGuard;
    pub(crate) use crate::host::common::no_performance_cores::performance_core_count;
    pub(crate) use crate::host::common::no_performance_cores::pin_to_performance_cores;
}

pub(crate) mod process {
    pub(crate) use crate::host::unix::process::CAN_FORK;
    pub(crate) use crate::host::unix::process::ParentNotifier;
    pub(crate) use crate::host::unix::process::fork_linker;
}
