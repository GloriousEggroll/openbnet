// SPDX-License-Identifier: GPL-3.0-or-later
//! Finished frames in memory shared by the helper and the launcher.
//!
//! This is a triple buffer. Of the three slots, the writer owns one, the
//! reader owns one, and the third holds the newest finished frame. Which
//! one that is, and whether the reader has seen it, is a single atomic
//! word; both sides only ever *swap* their own slot for it. So neither
//! waits for the other, a frame being read is never written to, and frames
//! the reader had no time for are dropped.
//!
//! Every slot also says what changed in the last [`HISTORY`] frames, so a
//! side that skipped some can still copy just the difference.
//!
//! All `unsafe` of this crate that touches the memory is in this module.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use memmap2::{MmapOptions, MmapRaw};
use rustix::fs::{MemfdFlags, SealFlags};

use crate::{Damage, Rect};

/// The largest frame. Memory is only used for pages that were written, so
/// room for an 8K screen costs address space and nothing else.
pub const MAX_WIDTH: u32 = 7680;
pub const MAX_HEIGHT: u32 = 4320;

const SLOTS: usize = 3;
const SLOT_BYTES: usize = MAX_WIDTH as usize * MAX_HEIGHT as usize * 4;

/// How many frames back the damage is remembered, and in how many
/// rectangles each; more become their bounding box.
const HISTORY: usize = 16;
const RECTS: usize = 8;
/// In place of a number of rectangles: everything changed.
const FULL: u32 = u32::MAX;

// The control block, counted in 32-bit words: the state, then for each slot
// its frame number, width, height, length of history and the history itself.
const CONTROL_BYTES: usize = 16 * 1024;
const STATE: usize = 0;
const HEADERS: usize = 16;
const ENTRY_WORDS: usize = 1 + RECTS * 4;
const HEADER_WORDS: usize = 4 + HISTORY * ENTRY_WORDS;
const _: () = assert!((HEADERS + SLOTS * HEADER_WORDS) * 4 <= CONTROL_BYTES);

const TOTAL_BYTES: usize = CONTROL_BYTES + SLOTS * SLOT_BYTES;

/// Set in the state word while its slot holds a frame the reader has not
/// taken yet; the low bits are the slot.
const FRESH: u32 = 4;
const SLOT_MASK: u32 = 3;

struct Memory(MmapRaw);

impl Memory {
    fn map(fd: impl AsFd) -> io::Result<Memory> {
        let file = File::from(fd.as_fd().try_clone_to_owned()?);
        if file.metadata()?.len() != TOTAL_BYTES as u64 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a frame buffer"));
        }
        Ok(Memory(MmapOptions::new().len(TOTAL_BYTES).map_raw(&file)?))
    }

    fn word(&self, index: usize) -> &AtomicU32 {
        assert!(index < CONTROL_BYTES / 4);
        // SAFETY: in bounds (just checked) and aligned, as the mapping
        // starts on a page. The control block is only ever accessed through
        // these atomics, on both sides, and lives as long as `self`.
        unsafe { AtomicU32::from_ptr(self.0.as_mut_ptr().cast::<u32>().add(index)) }
    }

    fn header(&self, slot: usize, index: usize) -> &AtomicU32 {
        debug_assert!(slot < SLOTS && index < HEADER_WORDS);
        self.word(HEADERS + slot * HEADER_WORDS + index)
    }

    fn pixels(&self, slot: usize) -> *mut u8 {
        assert!(slot < SLOTS);
        // SAFETY: every slot lies within the mapping.
        unsafe { self.0.as_mut_ptr().add(CONTROL_BYTES + slot * SLOT_BYTES) }
    }
}

/// Makes the shared memory. Its size is sealed, so neither side can pull
/// pages out from under the other.
pub fn create() -> io::Result<OwnedFd> {
    let fd = rustix::fs::memfd_create(
        "openbnet-pane",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?;
    rustix::fs::ftruncate(&fd, TOTAL_BYTES as u64)?;
    rustix::fs::fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL)?;
    Ok(fd)
}

/// The helper's side.
pub struct Writer {
    memory: Memory,
    slot: usize,
    sequence: u32,
    size: (u32, u32),
    /// The frame each slot was last brought up to date with.
    written: [u32; SLOTS],
    /// Damage of the last frames, the newest first; `None` is everything.
    history: VecDeque<Option<Vec<Rect>>>,
}

impl Writer {
    /// To be made once per [`create`], before anything is read.
    pub fn new(fd: impl AsFd) -> io::Result<Writer> {
        let memory = Memory::map(fd)?;
        memory.word(STATE).store(1, Ordering::Release);
        Ok(Writer {
            memory,
            slot: 0,
            sequence: 0,
            size: (0, 0),
            written: [0; SLOTS],
            history: VecDeque::new(),
        })
    }

    /// Publishes a frame of BGRA `pixels`. `damage` is what differs from
    /// the previous frame, with no rectangles meaning everything. Returns
    /// whether the reader should be told: false while it has not looked at
    /// the frame before this one yet, or when the frame is unusable.
    pub fn publish(
        &mut self,
        pixels: &[u8],
        stride: usize,
        (width, height): (u32, u32),
        damage: &[Rect],
    ) -> bool {
        let row = width as usize * 4;
        if width == 0
            || height == 0
            || width > MAX_WIDTH
            || height > MAX_HEIGHT
            || stride < row
            || pixels.len() < stride * (height as usize - 1) + row
        {
            return false;
        }
        let damage = if self.size == (width, height) { simplify(damage, self.size) } else { None };
        self.size = (width, height);
        self.sequence += 1;
        self.history.truncate(HISTORY - 1);
        self.history.push_front(damage);

        let behind = (self.sequence - self.written[self.slot]) as usize;
        let everything = [Rect { x: 0, y: 0, width, height }];
        let stale: Vec<Rect> = match self.history.iter().take(behind).cloned().collect() {
            Some::<Vec<Vec<Rect>>>(rects)
                if self.written[self.slot] != 0 && behind <= self.history.len() =>
            {
                rects.concat()
            }
            _ => everything.to_vec(),
        };
        for rect in stale {
            let bytes = rect.width as usize * 4;
            for y in rect.y as usize..(rect.y + rect.height) as usize {
                let from = y * stride + rect.x as usize * 4;
                let to = y * row + rect.x as usize * 4;
                // SAFETY: `simplify` keeps rectangles inside the frame and
                // the frame fits a slot, so this is within the slot. The
                // slot is ours alone: the reader only gets at it by the
                // swap below, and `&mut self` rules out another writer.
                let target = unsafe {
                    std::slice::from_raw_parts_mut(self.memory.pixels(self.slot).add(to), bytes)
                };
                bgra_to_rgba(&pixels[from..from + bytes], target);
            }
        }
        self.written[self.slot] = self.sequence;
        self.write_header(width, height);

        // Release hands over everything written above; acquire takes over
        // the slot that comes back.
        let new = self.slot as u32 | FRESH;
        let old = self.memory.word(STATE).swap(new, Ordering::AcqRel);
        self.slot = (old & SLOT_MASK) as usize;
        assert!(self.slot < SLOTS, "corrupt frame state");
        old & FRESH == 0
    }

    fn write_header(&self, width: u32, height: u32) {
        let set = |index, value| {
            self.memory.header(self.slot, index).store(value, Ordering::Relaxed);
        };
        set(0, self.sequence);
        set(1, width);
        set(2, height);
        set(3, self.history.len() as u32);
        for (age, damage) in self.history.iter().enumerate() {
            let entry = 4 + age * ENTRY_WORDS;
            let Some(rects) = damage else {
                set(entry, FULL);
                continue;
            };
            set(entry, rects.len() as u32);
            for (n, rect) in rects.iter().enumerate() {
                let at = entry + 1 + n * 4;
                for (n, value) in [rect.x, rect.y, rect.width, rect.height].iter().enumerate() {
                    set(at + n, *value);
                }
            }
        }
    }

    /// Whether the reader has taken the last frame.
    pub fn taken(&self) -> bool {
        self.memory.word(STATE).load(Ordering::Relaxed) & FRESH == 0
    }
}

/// `damage` cut to the frame and to at most [`RECTS`] rectangles; `None`
/// if it is everything.
fn simplify(damage: &[Rect], (width, height): (u32, u32)) -> Option<Vec<Rect>> {
    if damage.is_empty() {
        return None;
    }
    let mut rects: Vec<Rect> = damage
        .iter()
        .map(|rect| {
            let (x, y) = (rect.x.min(width), rect.y.min(height));
            let right = rect.x.saturating_add(rect.width).min(width);
            let bottom = rect.y.saturating_add(rect.height).min(height);
            Rect { x, y, width: right - x, height: bottom - y }
        })
        .filter(|rect| rect.width > 0 && rect.height > 0)
        .collect();
    if rects.len() > RECTS {
        let x = rects.iter().map(|r| r.x).min()?;
        let y = rects.iter().map(|r| r.y).min()?;
        let right = rects.iter().map(|r| r.x + r.width).max()?;
        let bottom = rects.iter().map(|r| r.y + r.height).max()?;
        rects = vec![Rect { x, y, width: right - x, height: bottom - y }];
    }
    let whole = Rect { x: 0, y: 0, width, height };
    if rects.contains(&whole) { None } else { Some(rects) }
}

/// Swaps red and blue. Written so that the compiler vectorises it.
fn bgra_to_rgba(source: &[u8], target: &mut [u8]) {
    for (from, to) in source.chunks_exact(4).zip(target.chunks_exact_mut(4)) {
        let pixel = u32::from_le_bytes([from[0], from[1], from[2], from[3]]);
        let swapped = pixel & 0xff00_ff00 | pixel >> 16 & 0xff | (pixel & 0xff) << 16;
        to.copy_from_slice(&swapped.to_le_bytes());
    }
}

/// The frames of a pane. Cheap to clone and usable from any thread, so a
/// widget can keep one and look when it draws.
#[derive(Clone)]
pub struct Frames(Arc<Reader>);

struct Reader {
    memory: Memory,
    front: Mutex<Front>,
}

struct Front {
    slot: usize,
    /// The slot holds a frame, not its initial emptiness.
    valid: bool,
}

impl std::fmt::Debug for Frames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Frames")
    }
}

impl Frames {
    /// To be made once per [`create`]; clone it for more.
    pub fn new(fd: impl AsFd) -> io::Result<Frames> {
        let front = Mutex::new(Front { slot: 2, valid: false });
        Ok(Frames(Arc::new(Reader { memory: Memory::map(fd)?, front })))
    }

    /// The newest frame, or `None` before the first. It stays as it is for
    /// as long as it is held, while newer ones collect; other calls wait
    /// for it, so do not hold on to it.
    pub fn latest(&self) -> Option<Frame<'_>> {
        let memory = &self.0.memory;
        let mut front = self.0.front.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if memory.word(STATE).load(Ordering::Relaxed) & FRESH != 0 {
            let old = memory.word(STATE).swap(front.slot as u32, Ordering::AcqRel);
            let slot = (old & SLOT_MASK) as usize;
            if slot >= SLOTS {
                front.valid = false;
                return None;
            }
            *front = Front { slot, valid: true };
        }
        if !front.valid {
            return None;
        }
        // The helper deals with web content, so its numbers are checked
        // once, here, and not read again.
        let get = |index| memory.header(front.slot, index).load(Ordering::Relaxed);
        let (sequence, width, height) = (get(0), get(1), get(2));
        if width == 0 || height == 0 || width > MAX_WIDTH || height > MAX_HEIGHT {
            return None;
        }
        Some(Frame { reader: &self.0, front, sequence, width, height })
    }
}

/// One finished frame, straight from the shared memory.
pub struct Frame<'a> {
    reader: &'a Reader,
    front: MutexGuard<'a, Front>,
    sequence: u32,
    width: u32,
    height: u32,
}

impl Frame<'_> {
    /// Counts up from 1; compare it to know whether a frame is new.
    pub fn sequence(&self) -> u32 {
        self.sequence
    }

    /// In physical pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The pixels: RGBA, opaque, rows from the top without gaps.
    pub fn rgba(&self) -> &[u8] {
        let length = self.width as usize * self.height as usize * 4;
        // SAFETY: the size was checked to fit a slot. The writer does not
        // touch a slot the reader holds, and the lock in `self.front` keeps
        // it held. A helper that broke this rule could garble the picture,
        // but nothing here or in the callers trusts pixel values.
        unsafe { std::slice::from_raw_parts(self.reader.memory.pixels(self.front.slot), length) }
    }

    /// What changed after the frame numbered `seen` (0 for none).
    pub fn damage_since(&self, seen: u32) -> Damage {
        if seen == self.sequence {
            return Damage::None;
        }
        let get = |index| self.reader.memory.header(self.front.slot, index).load(Ordering::Relaxed);
        let behind = self.sequence.wrapping_sub(seen) as usize;
        if seen == 0 || behind > HISTORY.min(get(3) as usize) {
            return Damage::Full;
        }
        let mut rects = Vec::new();
        for age in 0..behind {
            let entry = 4 + age * ENTRY_WORDS;
            let count = get(entry) as usize;
            if count > RECTS {
                return Damage::Full;
            }
            for n in 0..count {
                let at = entry + 1 + n * 4;
                let rect =
                    Rect { x: get(at), y: get(at + 1), width: get(at + 2), height: get(at + 3) };
                let inside = |start: u32, length: u32, limit: u32| {
                    length > 0 && start.checked_add(length).is_some_and(|end| end <= limit)
                };
                if !inside(rect.x, rect.width, self.width)
                    || !inside(rect.y, rect.height, self.height)
                {
                    return Damage::Full;
                }
                rects.push(rect);
            }
        }
        if rects.is_empty() { Damage::None } else { Damage::Rects(rects) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Writer, Frames) {
        let fd = create().unwrap();
        (Writer::new(&fd).unwrap(), Frames::new(&fd).unwrap())
    }

    fn solid(width: u32, height: u32, bgra: [u8; 4]) -> Vec<u8> {
        bgra.repeat((width * height) as usize)
    }

    fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn nothing_before_the_first_frame() {
        let (mut writer, frames) = pair();
        assert!(frames.latest().is_none());
        assert!(writer.publish(&solid(3, 2, [1, 2, 3, 255]), 12, (3, 2), &[]));
        let frame = frames.latest().unwrap();
        assert_eq!((frame.size(), frame.sequence()), ((3, 2), 1));
        assert_eq!(frame.rgba(), [3, 2, 1, 255].repeat(6));
        assert_eq!(frame.damage_since(0), Damage::Full);
        assert_eq!(frame.damage_since(1), Damage::None);
    }

    #[test]
    fn the_newest_frame_wins_and_is_announced_once() {
        let (mut writer, frames) = pair();
        assert!(writer.publish(&solid(2, 2, [1; 4]), 8, (2, 2), &[]));
        for shade in 2..10 {
            assert!(!writer.publish(&solid(2, 2, [shade; 4]), 8, (2, 2), &[]));
            assert!(!writer.taken());
        }
        assert_eq!(frames.latest().unwrap().rgba()[0], 9);
        assert!(writer.taken());
        // The same frame again, then a new one.
        assert_eq!(frames.latest().unwrap().sequence(), 9);
        assert!(writer.publish(&solid(2, 2, [10; 4]), 8, (2, 2), &[]));
        assert_eq!(frames.latest().unwrap().rgba()[0], 10);
    }

    #[test]
    fn a_held_frame_does_not_change() {
        let (mut writer, frames) = pair();
        writer.publish(&solid(2, 2, [1; 4]), 8, (2, 2), &[]);
        let held = frames.latest().unwrap();
        for shade in 2..20 {
            writer.publish(&solid(2, 2, [shade; 4]), 8, (2, 2), &[]);
            assert!(held.rgba().iter().all(|&byte| byte == 1));
        }
        drop(held);
        assert_eq!(frames.latest().unwrap().rgba()[0], 19);
    }

    /// Frames that each change one spot: whatever the reader skips, every
    /// frame it gets must be complete, and the reported damage must turn
    /// its previous frame into the new one.
    #[test]
    fn damage_adds_up() {
        let (mut writer, frames) = pair();
        let (width, height) = (40, 30);
        let stride = width as usize * 4 + 16;
        let mut source = vec![0u8; stride * height as usize];
        let mut copy = vec![0u8; (width * height * 4) as usize];
        let mut seen = 0;
        let mut random = 7u32;
        let mut next = |limit: u32| {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (random >> 16) % limit
        };
        for step in 0..600 {
            let spot = rect(next(width), next(height), 1 + next(9), 1 + next(9));
            for y in spot.y..(spot.y + spot.height).min(height) {
                for x in spot.x..(spot.x + spot.width).min(width) {
                    let at = y as usize * stride + x as usize * 4;
                    source[at..at + 4].copy_from_slice(&[step as u8, next(256) as u8, 9, 255]);
                }
            }
            let damage = if step % 97 == 0 { vec![] } else { vec![spot] };
            writer.publish(&source, stride, (width, height), &damage);
            // Sometimes skips more than the history holds.
            if next(if step % 200 < 100 { 3 } else { 30 }) != 0 {
                continue;
            }
            let frame = frames.latest().unwrap();
            let rects = match frame.damage_since(seen) {
                Damage::None => vec![],
                Damage::Full => vec![rect(0, 0, width, height)],
                Damage::Rects(rects) => rects,
            };
            for r in rects {
                for y in r.y..r.y + r.height {
                    let at = ((y * width + r.x) * 4) as usize;
                    let range = at..at + r.width as usize * 4;
                    copy[range.clone()].copy_from_slice(&frame.rgba()[range]);
                }
            }
            seen = frame.sequence();
            assert_eq!(frame.rgba(), copy, "step {step}");
            let mut whole = vec![0u8; copy.len()];
            for y in 0..height as usize {
                let row = width as usize * 4;
                bgra_to_rgba(&source[y * stride..][..row], &mut whole[y * row..][..row]);
            }
            assert_eq!(copy, whole, "step {step}");
        }
    }

    #[test]
    fn a_resize_damages_everything() {
        let (mut writer, frames) = pair();
        writer.publish(&solid(4, 4, [1; 4]), 16, (4, 4), &[]);
        let seen = frames.latest().unwrap().sequence();
        writer.publish(&solid(2, 8, [2; 4]), 8, (2, 8), &[rect(0, 0, 1, 1)]);
        let frame = frames.latest().unwrap();
        assert_eq!(frame.size(), (2, 8));
        assert_eq!(frame.damage_since(seen), Damage::Full);
        assert!(frame.rgba().iter().all(|&byte| byte == 2));
    }

    #[test]
    fn unusable_frames_are_dropped() {
        let (mut writer, frames) = pair();
        assert!(!writer.publish(&[], 0, (0, 0), &[]));
        assert!(!writer.publish(&[0; 15], 8, (2, 2), &[]));
        assert!(!writer.publish(&[0; 64], 4, (2, 2), &[]));
        assert!(!writer.publish(&[0; 64], 8, (MAX_WIDTH + 1, 1), &[]));
        assert!(frames.latest().is_none());
    }

    #[test]
    fn damage_is_cut_and_merged() {
        assert_eq!(simplify(&[], (10, 10)), None);
        assert_eq!(simplify(&[rect(0, 0, 99, 99)], (10, 10)), None);
        assert_eq!(simplify(&[rect(8, 9, 5, 5)], (10, 10)), Some(vec![rect(8, 9, 2, 1)]));
        assert_eq!(simplify(&[rect(50, 50, 5, 5)], (10, 10)), Some(vec![]));
        assert_eq!(simplify(&[rect(u32::MAX, 0, 5, 5)], (10, 10)), Some(vec![]));
        let many: Vec<_> = (1..=9).map(|n| rect(n, n, 1, 1)).collect();
        assert_eq!(simplify(&many, (10, 10)), Some(vec![rect(1, 1, 9, 9)]));
    }

    /// The header is the helper's word; a wrong one must not take the
    /// launcher down.
    #[test]
    fn bad_headers_are_caught() {
        let (mut writer, frames) = pair();
        writer.publish(&solid(2, 2, [1; 4]), 8, (2, 2), &[]);
        writer.publish(&solid(2, 2, [1; 4]), 8, (2, 2), &[rect(0, 0, 1, 1)]);
        let frame = frames.latest().unwrap();
        assert_eq!(frame.damage_since(1), Damage::Rects(vec![rect(0, 0, 1, 1)]));
        let slot = frame.front.slot;
        let set = |index: usize, value| {
            writer.memory.header(slot, index).store(value, Ordering::Relaxed);
        };
        set(4 + 1, u32::MAX);
        assert_eq!(frame.damage_since(1), Damage::Full);
        set(4, 1000);
        assert_eq!(frame.damage_since(1), Damage::Full);
        set(3, u32::MAX);
        assert_eq!(frame.damage_since(u32::MAX - 50), Damage::Full);
        drop(frame);
        set(1, u32::MAX);
        assert!(frames.latest().is_none());
        writer.memory.word(STATE).store(3 | FRESH, Ordering::Relaxed);
        assert!(frames.latest().is_none());
    }

    /// Every frame is one colour, so a torn one would show two.
    #[test]
    fn frames_are_never_torn() {
        let (mut writer, frames) = pair();
        let (width, height) = (512, 256);
        let thread = std::thread::spawn(move || {
            for n in 0..3000u32 {
                let shade = (n % 251) as u8;
                let pixels = solid(width, height, [shade; 4]);
                writer.publish(&pixels, width as usize * 4, (width, height), &[]);
            }
        });
        let mut last = 0;
        while !thread.is_finished() {
            let Some(frame) = frames.latest() else { continue };
            assert!(frame.sequence() >= last);
            last = frame.sequence();
            let shade = ((last - 1) % 251) as u8;
            assert!(frame.rgba().iter().all(|&byte| byte == shade));
        }
        thread.join().unwrap();
        assert_eq!(frames.latest().unwrap().sequence(), 3000);
    }

    #[test]
    fn other_files_are_refused() {
        let fd = rustix::fs::memfd_create("x", MemfdFlags::CLOEXEC).unwrap();
        assert!(Writer::new(&fd).is_err());
        assert!(Frames::new(&fd).is_err());
        let fd = create().unwrap();
        assert!(rustix::fs::ftruncate(&fd, 0).is_err());
    }
}
