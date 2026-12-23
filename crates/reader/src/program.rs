use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use goblin::pe::PE;
use goblin::pe::options::ParseOptions;
use iced_x86::{Decoder, DecoderOptions, Formatter, Instruction, Mnemonic, NasmFormatter, OpKind};

use crate::text::Located;

const EXECUTABLE: u32 = 0x2000_0000;
const CODE_ENTROPY: f64 = 7.2;
const DATA_ENTROPY: f64 = 7.95;
const LARGE_DATA: usize = 512 << 10;
const LOOK_BACK: u64 = 80;
const LARGE_EXTRA: usize = 64 << 10;

#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub address: u64,
    pub start: usize,
    pub size: usize,
    pub executable: bool,
    pub entropy: f64,
}

#[derive(Debug, Clone)]
pub struct Import {
    pub library: String,
    pub name: String,
    pub slot: u64,
}

impl Import {
    pub fn place(&self) -> String {
        format!("import:{}!{}", self.library.to_lowercase(), self.name)
    }
}

#[derive(Debug, Clone)]
pub struct Program {
    pub bits: u32,
    pub base: u64,
    pub entry: u64,
    pub library: bool,
    pub dotnet: bool,
    pub signed: bool,
    pub supported: bool,
    pub sections: Vec<Section>,
    pub imports: Vec<Import>,
    pub exports: Vec<(String, u64)>,
    pub extra: Option<(usize, usize)>,
    slots: BTreeMap<u64, usize>,
}

pub struct Line {
    pub address: u64,
    pub text: String,
}

impl Program {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        catch_unwind(AssertUnwindSafe(|| Self::parse_inner(bytes)))
            .ok()
            .flatten()
    }

    fn parse_inner(bytes: &[u8]) -> Option<Self> {
        let pe = PE::parse(bytes).ok().or_else(|| {
            let mut options = ParseOptions::default();
            options.parse_attribute_certificates = false;
            PE::parse_with_opts(bytes, &options).ok()
        })?;
        let base = pe.image_base;
        let optional = pe.header.optional_header?;
        let machine = pe.header.coff_header.machine;
        let certificate = optional.data_directories.get_certificate_table().copied();
        let certificate = certificate.filter(|table| table.size > 0);
        let mut end = 0usize;
        let mut sections = Vec::new();
        for section in &pe.sections {
            let start = (section.pointer_to_raw_data as usize).min(bytes.len());
            let stop = start
                .saturating_add(section.size_of_raw_data as usize)
                .min(bytes.len());
            end = end.max(stop);
            sections.push(Section {
                name: section.name().unwrap_or("?").to_owned(),
                address: base.wrapping_add(section.virtual_address as u64),
                start,
                size: stop - start,
                executable: section.characteristics & EXECUTABLE != 0,
                entropy: entropy(&bytes[start..stop]),
            });
        }
        let stop = certificate
            .map(|table| table.virtual_address as usize)
            .filter(|at| (end..=bytes.len()).contains(at))
            .unwrap_or(bytes.len());
        let imports: Vec<Import> = pe
            .imports
            .iter()
            .map(|import| Import {
                library: import.dll.to_owned(),
                name: import.name.to_string(),
                slot: base.wrapping_add(import.offset as u64),
            })
            .collect();
        let slots = imports
            .iter()
            .enumerate()
            .map(|(i, x)| (x.slot, i))
            .collect();
        Some(Self {
            bits: if pe.is_64 { 64 } else { 32 },
            base,
            entry: base.wrapping_add(pe.entry as u64),
            library: pe.is_lib,
            dotnet: optional
                .data_directories
                .get_clr_runtime_header()
                .is_some_and(|table| table.size > 0),
            signed: certificate.is_some(),
            supported: matches!(machine, 0x014c | 0x8664),
            sections,
            imports,
            exports: pe
                .exports
                .iter()
                .filter_map(|export| {
                    let name = export.name?.to_owned();
                    Some((name, base.wrapping_add(export.rva as u64)))
                })
                .collect(),
            extra: (stop > end).then_some((end, stop)),
            slots,
        })
    }

    pub fn gaps(&self, bytes: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        if self.dotnet {
            out.push("Its code is .NET, so only its names and text could be read.".to_owned());
        } else if !self.supported {
            out.push("It is built for a type of processor that can’t be read yet.".to_owned());
        } else if self.imports.is_empty() && !self.library {
            out.push("It hides which parts of Windows it uses.".to_owned());
        }
        let packed = self.sections.iter().any(|section| {
            let limit = if section.executable {
                CODE_ENTROPY
            } else {
                DATA_ENTROPY
            };
            let floor = if section.executable { 4096 } else { LARGE_DATA };
            section.size >= floor && section.entropy > limit
        });
        if packed {
            out.push("Part of it is scrambled or compressed.".to_owned());
        }
        if self.sections.iter().any(|s| s.executable && s.size == 0) {
            out.push("Some of its code only appears once it is running.".to_owned());
        }
        if let Some((start, end)) = self.extra
            && end - start > LARGE_EXTRA
            && entropy(&bytes[start..end]) > CODE_ENTROPY
        {
            out.push("It carries packed data that couldn’t be opened.".to_owned());
        }
        out
    }

    pub fn offset(&self, address: u64) -> Option<usize> {
        self.sections.iter().find_map(|section| {
            let inside = address.checked_sub(section.address)?;
            (inside < section.size as u64).then(|| section.start + inside as usize)
        })
    }

    pub fn address(&self, offset: usize) -> Option<u64> {
        self.sections.iter().find_map(|section| {
            let inside = offset.checked_sub(section.start)?;
            (inside < section.size).then(|| section.address.wrapping_add(inside as u64))
        })
    }

    pub fn code(&self, bytes: &[u8], at: u64, count: usize, strings: &[Located]) -> Vec<Line> {
        let Some(section) = self
            .sections
            .iter()
            .find(|s| s.executable && at >= s.address && at - s.address < s.size as u64)
        else {
            return Vec::new();
        };
        let start = section.start + (at - section.address) as usize;
        let data = &bytes[start..section.start + section.size];
        let mut decoder = Decoder::with_ip(self.bits, data, at, DecoderOptions::NONE);
        let mut formatter = NasmFormatter::new();
        let mut out = Vec::new();
        let mut instruction = Instruction::default();
        while out.len() < count && decoder.can_decode() {
            decoder.decode_out(&mut instruction);
            let mut text = String::new();
            formatter.format(&instruction, &mut text);
            for target in targets(&instruction) {
                if let Some(note) = self.describe(bytes, target, strings) {
                    text.push_str(" ; ");
                    text.push_str(&note);
                    break;
                }
            }
            out.push(Line {
                address: instruction.ip(),
                text,
            });
        }
        out
    }

    pub fn around(&self, bytes: &[u8], at: u64, strings: &[Located]) -> Vec<Line> {
        for back in (0..=LOOK_BACK).rev() {
            let Some(start) = at.checked_sub(back) else {
                continue;
            };
            let lines = self.code(bytes, start, LOOK_BACK as usize, strings);
            if let Some(index) = lines.iter().position(|line| line.address == at) {
                let from = index.saturating_sub(14);
                return lines.into_iter().skip(from).take(24).collect();
            }
        }
        Vec::new()
    }

    fn describe(&self, bytes: &[u8], target: u64, strings: &[Located]) -> Option<String> {
        if let Some(import) = self.import_at(bytes, target) {
            return Some(import.place());
        }
        let offset = self.offset(target)?;
        let index = strings.partition_point(|s| s.offset < offset);
        let found = strings.get(index).filter(|s| s.offset == offset)?;
        Some(format!(
            "{:?}",
            found.text.chars().take(160).collect::<String>()
        ))
    }

    fn import_at(&self, bytes: &[u8], target: u64) -> Option<&Import> {
        if let Some(index) = self.slots.get(&target) {
            return self.imports.get(*index);
        }
        let start = self.offset(target)?;
        let data = bytes.get(start..(start + 16).min(bytes.len()))?;
        let mut decoder = Decoder::with_ip(self.bits, data, target, DecoderOptions::NONE);
        let instruction = decoder.decode();
        if instruction.mnemonic() != Mnemonic::Jmp {
            return None;
        }
        let slot = memory_target(&instruction)?;
        self.imports.get(*self.slots.get(&slot)?)
    }

    pub fn uses(&self, bytes: &[u8], wanted: u64, limit: usize) -> Vec<u64> {
        let mut out = Vec::new();
        let mut thunks = Vec::new();
        let is_import = self.slots.contains_key(&wanted);
        self.sweep(bytes, |instruction| {
            if targets(instruction).any(|target| target == wanted) {
                if is_import && instruction.mnemonic() == Mnemonic::Jmp {
                    thunks.push(instruction.ip());
                } else {
                    out.push(instruction.ip());
                }
            }
            out.len() < limit
        });
        if !thunks.is_empty() && out.len() < limit {
            self.sweep(bytes, |instruction| {
                if targets(instruction).any(|target| thunks.contains(&target)) {
                    out.push(instruction.ip());
                }
                out.len() < limit
            });
        }
        out
    }

    fn sweep(&self, bytes: &[u8], mut visit: impl FnMut(&Instruction) -> bool) {
        let mut instruction = Instruction::default();
        for section in self.sections.iter().filter(|s| s.executable) {
            let data = &bytes[section.start..section.start + section.size];
            let mut decoder =
                Decoder::with_ip(self.bits, data, section.address, DecoderOptions::NONE);
            while decoder.can_decode() {
                decoder.decode_out(&mut instruction);
                if !visit(&instruction) {
                    return;
                }
            }
        }
    }
}

fn memory_target(instruction: &Instruction) -> Option<u64> {
    if instruction.is_ip_rel_memory_operand() {
        return Some(instruction.ip_rel_memory_address());
    }
    let has_memory = (0..instruction.op_count()).any(|i| instruction.op_kind(i) == OpKind::Memory);
    let displacement = instruction.memory_displacement64();
    (has_memory && displacement > 0xffff).then_some(displacement)
}

fn targets(instruction: &Instruction) -> impl Iterator<Item = u64> + use<> {
    let memory = memory_target(instruction);
    let mut other = None;
    for i in 0..instruction.op_count() {
        match instruction.op_kind(i) {
            OpKind::NearBranch32 | OpKind::NearBranch64 => {
                other = Some(instruction.near_branch_target());
            }
            OpKind::Immediate32 | OpKind::Immediate64 | OpKind::Immediate32to64 => {
                other = Some(instruction.immediate(i));
            }
            _ => {}
        }
    }
    memory.into_iter().chain(other)
}

pub fn entropy(bytes: &[u8]) -> f64 {
    if bytes.is_empty() {
        return 0.0;
    }
    let mut counts = [0usize; 256];
    for byte in bytes {
        counts[*byte as usize] += 1;
    }
    let total = bytes.len() as f64;
    counts
        .iter()
        .filter(|count| **count > 0)
        .map(|count| {
            let share = *count as f64 / total;
            -share * share.log2()
        })
        .sum()
}
