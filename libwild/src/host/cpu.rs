//! Host CPU topology and affinity services.

pub(crate) use super::imp::cpu::CpuAffinityGuard;
pub(crate) use super::imp::cpu::performance_core_count;
pub(crate) use super::imp::cpu::pin_to_performance_cores;
