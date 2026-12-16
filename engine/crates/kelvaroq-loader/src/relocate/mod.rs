// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod image;
mod references;

use iced_x86::{Decoder, DecoderOptions, Mnemonic};

use image::{FunctionAt, Mapped};
use references::Ranges;

#[derive(Debug, Clone, Copy)]
pub struct Moved {
    pub rva: u32,
    pub len: u32,
    pub room: u32,
    pub sites: u32,
    pub extra: &'static [u32],
    pub fields: &'static [(u32, i32)],
}

#[derive(Debug, thiserror::Error)]
pub enum MoveError {
    #[error("the image's headers cannot be read")]
    Headers,
    #[error("range {0} (title+{1:#x}) has {2} references in this image, not {3}")]
    Sites(usize, u32, u32, u32),
    #[error("an absolute pointer at title+{0:#x} points into range {1}")]
    Pointer(u32, usize),
    #[error("the operand at title+{0:#x} may address range {1} from the image base")]
    ImageRelative(u32, usize),
    #[error("the instruction at title+{0:#x} named for range {1} has no RIP-relative operand")]
    Extra(u32, usize),
    #[error("no room near the image for {0:#x} bytes")]
    NoRoom(usize),
    #[error("the block of ours is out of reach of the reference at title+{0:#x}")]
    Reach(u32),
    #[error("the code at title+{0:#x} cannot be made writable")]
    Protect(u32),
}

#[derive(Clone, Copy)]
struct Reference {
    field: u32,
    range: usize,
}

/// # Safety
/// `base` is the mapped image of the build `moved` describes, and none of its code runs.
pub unsafe fn move_data(base: usize, moved: &[Moved]) -> Result<Vec<usize>, MoveError> {
    let image = unsafe { Mapped::read(base) }.ok_or(MoveError::Headers)?;
    let [_, ..] = moved else { return Ok(Vec::new()) };
    let to_aim = checked_references(&image, base, moved)?;
    let (block, total, homes) = homes_near(base, moved)?;
    let shifts: Vec<i64> = homes.iter().zip(moved).map(|(&home, m)| home as i64 - (base + m.rva as usize) as i64).collect();
    let writes = to_aim
        .iter()
        .map(|r| {
            let old = i64::from(image.u32(r.field).unwrap_or(0) as i32);
            i32::try_from(old + shifts[r.range]).map(|new| (r.field, new)).map_err(|_| MoveError::Reach(r.field))
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (m, &home) in moved.iter().zip(&homes) {
        unsafe { std::ptr::copy_nonoverlapping((base + m.rva as usize) as *const u8, home as *mut u8, m.len as usize) };
    }
    unsafe { write_fields(&image, base, &writes) }?;
    tracing::debug!(
        ranges = moved.len(),
        references = writes.len(),
        block = format_args!("{block:#x}"),
        bytes = total,
        "title data: moved"
    );
    Ok(homes)
}

fn checked_references(image: &Mapped, base: usize, moved: &[Moved]) -> Result<Vec<Reference>, MoveError> {
    let ranges = Ranges::new(moved.iter().map(|m| (m.rva, m.len)));
    let pointing_in = image.pointer_sites().into_iter().find_map(|site| {
        let rva = u32::try_from(image.u64(site).unwrap_or(0).wrapping_sub(base as u64)).ok()?;
        ranges.holding(i64::from(rva)).map(|range| MoveError::Pointer(site, range))
    });
    if let Some(error) = pointing_in {
        return Err(error);
    }
    let found = references::find(image, &ranges, moved.len())?;
    if let Some((range, (m, sites))) = moved.iter().zip(&found).enumerate().find(|(_, (m, s))| s.len() as u32 != m.sites) {
        return Err(MoveError::Sites(range, m.rva, sites.len() as u32, m.sites));
    }
    let mut to_aim: Vec<Reference> = Vec::new();
    for (range, (m, sites)) in moved.iter().zip(found).enumerate() {
        to_aim.extend(sites.into_iter().map(|field| Reference { field, range }));
        let extra = m.extra.iter().map(|&at| references::displacement_of(image, at).ok_or(MoveError::Extra(at, range)));
        let fields = m.fields.iter().map(|&(field, value)| match image.u32(field) {
            Some(held) if held as i32 == value => Ok(field),
            _ => Err(MoveError::Extra(field, range)),
        });
        for field in extra.chain(fields) {
            to_aim.push(Reference { field: field?, range });
        }
    }
    Ok(to_aim)
}

fn homes_near(base: usize, moved: &[Moved]) -> Result<(usize, usize, Vec<usize>), MoveError> {
    let lowest = moved.iter().map(|m| m.rva).min().unwrap_or(0);
    let highest = moved.iter().max_by_key(|m| m.rva).map_or(0, |m| m.rva + m.len);
    let mut offsets = Vec::with_capacity(moved.len());
    let mut total = 0;
    for m in moved {
        let skew = (m.rva % 64) as usize;
        offsets.push(total + skew);
        total += (skew + m.room.max(m.len) as usize).next_multiple_of(64);
    }
    let block = crate::tls::alloc_near_bytes(base + lowest as usize, (highest - lowest) as usize, total)
        .map_err(|_| MoveError::NoRoom(total))? as usize;
    Ok((block, total, offsets.into_iter().map(|o| block + o).collect()))
}

unsafe fn write_fields(image: &Mapped, base: usize, writes: &[(u32, i32)]) -> Result<(), MoveError> {
    for section in &image.sections {
        let inside = |&&(field, _): &&(u32, i32)| section.start <= field && field < section.end;
        let poke = || {
            for &(field, value) in writes.iter().filter(inside) {
                unsafe { ((base + field as usize) as *mut i32).write_unaligned(value) };
            }
        };
        let len = (section.end - section.start) as usize;
        unsafe { crate::tls::while_writable(base + section.start as usize, len, poke) }
            .map_err(|_| MoveError::Protect(section.start))?;
    }
    Ok(())
}

/// # Safety
/// `base` is a mapped image, or readable memory that does not start with `MZ`.
pub unsafe fn function_ends(base: usize, starts: &[u32]) -> Vec<Option<u32>> {
    let Some(image) = (unsafe { Mapped::read(base) }) else {
        return vec![None; starts.len()];
    };
    starts
        .iter()
        .map(|&start| match image.function_at(start) {
            FunctionAt::Listed(end) => Some(end),
            FunctionAt::Inside => None,
            FunctionAt::Unlisted { next } => {
                let limit = next.unwrap_or(u32::MAX).min(start.saturating_add(256));
                end_of_leaf(&image, start, limit)
            }
        })
        .collect()
}

fn end_of_leaf(image: &Mapped, start: u32, limit: u32) -> Option<u32> {
    Decoder::with_ip(64, image.bytes(start, limit), u64::from(start), DecoderOptions::NONE)
        .into_iter()
        .map_while(|instruction| (!instruction.is_invalid()).then_some(instruction))
        .find(|instruction| instruction.mnemonic() == Mnemonic::Ret)
        .map(|ret| ret.next_ip() as u32)
}
