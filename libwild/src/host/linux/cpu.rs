//! Linux performance-core detection and CPU affinity pinning.

use std::fs;
use std::mem::size_of;

/// Restores the calling thread's original CPU affinity when dropped.
pub(crate) struct CpuAffinityGuard {
    original: libc::cpu_set_t,
}

impl Drop for CpuAffinityGuard {
    fn drop(&mut self) {
        // Safety: `self.original` came from `sched_getaffinity` for the current thread and has the
        // size of `cpu_set_t`.
        unsafe {
            libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &raw const self.original);
        }
    }
}

/// Returns the number of performance-core CPUs available to the current thread.
///
/// Returns `None` if the host is homogeneous, its topology can't be determined, or none of its
/// performance cores are available in the current thread's affinity mask.
pub(crate) fn performance_core_count() -> Option<usize> {
    available_performance_cpus().map(|cpus| cpus.len())
}

/// Pins the calling thread (and threads it spawns later) to performance cores.
///
/// Returns a guard that restores the original affinity when dropped, or `None` if the affinity
/// already matches, no performance cores were detected, or pinning failed.
pub(crate) fn pin_to_performance_cores() -> Option<CpuAffinityGuard> {
    let cpus = available_performance_cpus()?;
    let original = current_affinity()?;
    let mut desired = zeroed_cpu_set();

    for cpu in cpus {
        if cpu_is_set(cpu, &original) {
            set_cpu(cpu, &mut desired);
        }
    }

    // Safety: both pointers point to initialized `cpu_set_t` values.
    if unsafe { libc::CPU_EQUAL(&original, &desired) } {
        return None;
    }

    // Safety: `desired` is a valid `cpu_set_t` for the current thread.
    if unsafe { libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &raw const desired) } != 0
    {
        return None;
    }

    Some(CpuAffinityGuard { original })
}

fn available_performance_cpus() -> Option<Vec<usize>> {
    let performance_cpus = detected_performance_cpus()?;
    let current = current_affinity()?;
    let available: Vec<usize> = performance_cpus
        .into_iter()
        .filter(|&cpu| cpu_is_set(cpu, &current))
        .collect();

    if available.is_empty() {
        None
    } else {
        Some(available)
    }
}

fn detected_performance_cpus() -> Option<Vec<usize>> {
    let online = read_cpu_list("/sys/devices/system/cpu/online")
        .or_else(|| read_cpu_list("/sys/devices/system/cpu/present"))?;

    // On Intel hybrid CPUs, `cpu_core` exposes the performance-core CPUs and `cpu_atom` exposes
    // the efficiency cores. Only use it when it is a proper subset of the online CPUs.
    if let Some(core_cpus) = read_cpu_list("/sys/devices/cpu_core/cpus")
        && core_cpus.len() < online.len()
        && core_cpus.iter().all(|cpu| online.contains(cpu))
    {
        return Some(core_cpus);
    }

    // Some Arm big.LITTLE systems expose relative CPU capacity.
    if let Some(capacities) = read_cpu_values(&online, |cpu| {
        format!("/sys/devices/system/cpu/cpu{cpu}/cpu_capacity")
    }) && let Some(cpus) = select_top_group(&capacities, 100)
    {
        return Some(cpus);
    }

    // Fall back to maximum frequency. Include CPUs within 90% of the fastest so that P-cores with
    // slightly different maximum frequencies are grouped together.
    if let Some(frequencies) = read_cpu_values(&online, |cpu| {
        format!("/sys/devices/system/cpu/cpu{cpu}/cpufreq/cpuinfo_max_freq")
    }) && let Some(cpus) = select_top_group(&frequencies, 90)
    {
        return Some(cpus);
    }

    None
}

fn read_cpu_values(online: &[usize], path: impl Fn(usize) -> String) -> Option<Vec<(usize, u64)>> {
    let mut values = Vec::with_capacity(online.len());
    for &cpu in online {
        let value = fs::read_to_string(path(cpu)).ok()?;
        values.push((cpu, value.trim().parse().ok()?));
    }
    Some(values)
}

fn select_top_group(values: &[(usize, u64)], threshold_percent: u64) -> Option<Vec<usize>> {
    let max = values.iter().map(|(_, value)| *value).max()?;
    if values.iter().all(|(_, value)| *value == max) {
        return None;
    }

    let threshold = max.saturating_mul(threshold_percent) / 100;
    let cpus: Vec<usize> = values
        .iter()
        .filter(|(_, value)| *value >= threshold)
        .map(|(cpu, _)| *cpu)
        .collect();

    if cpus.is_empty() || cpus.len() == values.len() {
        None
    } else {
        Some(cpus)
    }
}

fn read_cpu_list(path: &str) -> Option<Vec<usize>> {
    fs::read_to_string(path)
        .ok()
        .and_then(|contents| parse_cpu_list(&contents))
}

/// Parses a CPU list in the format used by Linux sysfs (e.g. `0-3,8-9`).
fn parse_cpu_list(input: &str) -> Option<Vec<usize>> {
    let mut cpus = Vec::new();
    for part in input.trim().split(',') {
        let part = part.trim();
        if part.is_empty() {
            return None;
        }

        if let Some((start, end)) = part.split_once('-') {
            let start: usize = start.trim().parse().ok()?;
            let end: usize = end.trim().parse().ok()?;
            if start > end {
                return None;
            }
            cpus.extend(start..=end);
        } else {
            cpus.push(part.parse().ok()?);
        }
    }

    if cpus.is_empty() { None } else { Some(cpus) }
}

fn current_affinity() -> Option<libc::cpu_set_t> {
    let mut set = zeroed_cpu_set();
    // Safety: `set` is a valid `cpu_set_t` buffer for the current thread.
    let result = unsafe { libc::sched_getaffinity(0, size_of::<libc::cpu_set_t>(), &raw mut set) };
    (result == 0).then_some(set)
}

fn zeroed_cpu_set() -> libc::cpu_set_t {
    // Safety: `cpu_set_t` is a plain C data structure for which all-zero bits is a valid empty set.
    unsafe { std::mem::zeroed() }
}

fn cpu_is_set(cpu: usize, set: &libc::cpu_set_t) -> bool {
    if cpu >= max_cpus() {
        return false;
    }
    // Safety: `cpu < max_cpus()`, so the index fits in `cpu_set_t`.
    unsafe { libc::CPU_ISSET(cpu, set) }
}

fn set_cpu(cpu: usize, set: &mut libc::cpu_set_t) {
    assert!(
        cpu < max_cpus(),
        "CPU index {cpu} does not fit in cpu_set_t"
    );
    // Safety: `cpu < max_cpus()` is asserted above.
    unsafe {
        libc::CPU_SET(cpu, set);
    }
}

fn max_cpus() -> usize {
    size_of::<libc::cpu_set_t>() * 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_list_parsing() {
        assert_eq!(parse_cpu_list("0-2\n"), Some(vec![0, 1, 2]));
        assert_eq!(parse_cpu_list("0,2,4-5"), Some(vec![0, 2, 4, 5]));
        assert_eq!(parse_cpu_list(""), None);
        assert_eq!(parse_cpu_list("3-1"), None);
        assert_eq!(parse_cpu_list("0-"), None);
    }

    #[test]
    fn top_group_selection() {
        let values = [(0, 1024), (1, 512), (2, 1024)];
        assert_eq!(select_top_group(&values, 100), Some(vec![0, 2]));

        let homogeneous = [(0, 1024), (1, 1024)];
        assert_eq!(select_top_group(&homogeneous, 100), None);
    }

    #[test]
    fn cpu_set_bounds() {
        let mut set = zeroed_cpu_set();
        let last = max_cpus() - 1;
        set_cpu(last, &mut set);
        assert!(cpu_is_set(last, &set));
        assert!(!cpu_is_set(max_cpus(), &set));
    }
}
