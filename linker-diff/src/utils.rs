use crate::arch::Arch;
use crate::arch::ArchKind;
use crate::arch::Instruction;
use anyhow::Context;
use anyhow::Result;
use iced_x86::Formatter as _;
use itertools::Itertools;
use std::io::Write;
use std::process::Command;
use std::process::Stdio;
use tempfile::NamedTempFile;

pub fn decode_insn_with_objdump(insn: &[u8], address: u64, arch: ArchKind) -> Result<String> {
    // TODO: seems objdump cannot read from stdin
    let mut tmpfile = NamedTempFile::new()?;
    tmpfile.write_all(insn)?;
    tmpfile.flush()?;

    let (objdump_arch, objdump_bin_candidates) = match arch {
        ArchKind::Aarch64 => ("aarch64", ["aarch64-linux-gnu-objdump", "objdump"]),
        ArchKind::RiscV64 => ("riscv:rv64", ["riscv64-linux-gnu-objdump", "objdump"]),
        ArchKind::X86_64 => todo!(), // x86_64 objdump is not used in linker-diff currently
        ArchKind::LoongArch64 => ("Loongarch64", ["loongarch64-linux-gnu-objdump", "objdump"]),
        ArchKind::Ppc64 => (
            "powerpc:common64",
            ["powerpc64le-linux-gnu-objdump", "objdump"],
        ),
        ArchKind::RiscV32 => ("riscv:rv32", ["riscv32-linux-gnu-objdump", "objdump"]),
        ArchKind::I386 => todo!(),
    };

    let objdump = objdump_bin_candidates
        .iter()
        .find(|bin| which::which(bin).is_ok())
        .unwrap();

    let command = Command::new(objdump)
        .arg("-b")
        .arg("binary")
        // Every target we support is little-endian. Be explicit, since some machines (e.g. the
        // generic `powerpc:common64`) default to big-endian and would otherwise disassemble the
        // raw bytes as garbage on a big-endian-defaulting host.
        .arg("--endian=little")
        .arg(format!("--adjust-vma=0x{address:x}"))
        .arg("-m")
        .arg(objdump_arch)
        .arg("-D")
        .arg(tmpfile.path())
        .stdout(Stdio::piped())
        .spawn()
        .context("Failed to spawn objdump")?;

    let output = command.wait_with_output().expect("Failed to read stdout");
    let insn_line = String::from_utf8_lossy(&output.stdout)
        .lines()
        .last()
        .context("No objdump output")?
        .to_owned();

    Ok(insn_line.split_whitespace().skip(2).join(" "))
}

pub(crate) fn decode_x86_instructions_in_range<A: Arch<RawInstruction = iced_x86::Instruction>>(
    bit_class: u32,
    section_bytes: &[u8],
    section_address: u64,
    function_offset_in_section: u64,
    range: std::ops::Range<u64>,
) -> Vec<Instruction<'_, A>> {
    let mut instructions = Vec::new();

    let mut decoder = AsmDecoder::new(
        bit_class,
        section_address + function_offset_in_section,
        &section_bytes[function_offset_in_section as usize..],
    );

    while let Some(instruction) = decoder.next() {
        let instruction_offset = instruction.address() - section_address;

        if instruction_offset >= range.end {
            break;
        }

        let instruction_end = instruction_offset + instruction.bytes.len() as u64;

        if instruction_end > range.start {
            instructions.push(instruction);
        }
    }

    instructions
}

pub(crate) fn format_x86_instruction(instruction: &iced_x86::Instruction) -> String {
    let mut out = String::new();
    let mut formatter = iced_x86::GasFormatter::new();
    formatter.format(instruction, &mut out);
    out
}

struct AsmDecoder<'data> {
    base_address: u64,
    instruction_decoder: iced_x86::Decoder<'data>,
    bytes: &'data [u8],
}

impl<'data> AsmDecoder<'data> {
    fn new(bit_class: u32, base_address: u64, bytes: &'data [u8]) -> Self {
        let options = iced_x86::DecoderOptions::NONE;
        Self {
            base_address,
            instruction_decoder: iced_x86::Decoder::with_ip(
                bit_class,
                bytes,
                base_address,
                options,
            ),
            bytes,
        }
    }

    // Note, this could be (and used to be) in an implementation of the Iterator trait. We don't
    // need it to be though, since we always call it directly. By not using a trait, it's easier to
    // find callers of this method.
    fn next<A: Arch<RawInstruction = iced_x86::Instruction>>(
        &mut self,
    ) -> Option<Instruction<'data, A>> {
        if !self.instruction_decoder.can_decode() {
            return None;
        }
        let offset = self.instruction_decoder.position();
        let instruction = self.instruction_decoder.decode();
        let next_offset = self.instruction_decoder.position();
        let bytes = &self.bytes[offset..next_offset];
        Some(Instruction {
            address: self.base_address + offset as u64,
            raw_instruction: instruction,
            bytes,
        })
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_align_up() {
    // Some distributions don't enable the features in objdump required for disassembly of aarch64,
    // so we only check that we can disassemble if we're running on aarch64 or if test
    // cross-compilation is enabled.
    if cfg!(target_arch = "aarch64")
        || std::env::var("WILD_TEST_CROSS")
            .is_ok_and(|v| v == "all" || v.split(',').any(|a| a == "aarch64"))
    {
        assert_eq!(
            decode_insn_with_objdump(&[0xe3, 0x93, 0x44, 0xa9], 0x1000, ArchKind::Aarch64).unwrap(),
            "ldp x3, x4, [sp, #72]"
        );
    }

    if cfg!(target_arch = "riscv64")
        || std::env::var("WILD_TEST_CROSS")
            .is_ok_and(|v| v == "all" || v.split(',').any(|a| a == "riscv64"))
    {
        assert_eq!(
            decode_insn_with_objdump(&[0x00, 0x20, 0xb0, 0x23], 0x1000, ArchKind::RiscV64).unwrap(),
            "fld fa2,64(a5)"
        );
    }

    if cfg!(target_arch = "riscv32")
        || std::env::var("WILD_TEST_CROSS")
            .is_ok_and(|v| v == "all" || v.split(',').any(|a| a == "riscv32"))
    {
        assert_eq!(
            decode_insn_with_objdump(&[0x00, 0x20, 0xb0, 0x23], 0x1000, ArchKind::RiscV32).unwrap(),
            "fld fa2,64(a5)"
        );
    }
}
