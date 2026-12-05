//! Host memory for the textures the title fills, and for their staging
//! buffers, cut from blocks made once.
//!
//! Each such texture had an allocation of its own and its staging buffer
//! another. On an RX 7900 XTX an allocation takes about 310 microseconds
//! whatever its size, on one thread (`texture::allocation_costs`), and a
//! texture cut from a block 6: the pass that makes the textures shaders pick by
//! index (`draw.rs` `heap_textures`) got through 350-500 of the 24,000 queued
//! when the world loads in each of its 250 ms turns, some forty seconds of a
//! world without its textures.
//!
//! A piece given back is used again only two seconds later (nothing the card
//! was told before that is still running: Windows resets a card that takes
//! that long over one submission), and by then no list names it (the owners' rule, as for allocations of their own): a
//! texture's piece comes back when the last reference to the host texture
//! goes (an object of ours the texture holds says so), a staging buffer's
//! when the last list that recorded its copy is reset.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// Bytes of a block; pieces of more than half of one are not pooled (with
/// blocks made ahead, [`AHEAD`]: of more than one).
pub(crate) const BLOCK: u64 = 64 << 20;
/// Blocks with nothing in them that are kept even under high VRAM pressure
/// (overflow blocks are retired asynchronously via host::retire()).
const SPARE: usize = 2;
const SPARE_WITH_ROOM: usize = 6;
/// The same of blocks of staging buffers, which are the PC's memory: run
/// crash-1 held 5.2 GB of them.
const STAGING_KEPT: usize = 2;
/// How many are kept now.
static SPARES: AtomicUsize = AtomicUsize::new(SPARE);

/// Sets how many empty blocks stay, by the card's memory (budget and use):
/// [`SPARE_WITH_ROOM`] below 80 %, else [`SPARE`].
/// Always reclaims idle empty blocks once a second, retiring GPU heaps
/// asynchronously via `host::retire`.
pub(crate) fn room(memory: Option<[u64; 4]>) {
    let limit = spares(memory);
    SPARES.store(limit, Ordering::Relaxed);
    let tick = now();
    let dropped_tex = if let Ok(mut pool) = TEXTURES.try_lock() {
        pool.reclaim(tick, limit, true)
    } else {
        Vec::new()
    };
    for block in dropped_tex {
        let_go(block);
    }
    let dropped_stg = if let Ok(mut pool) = STAGING.try_lock() {
        let staging_limit = limit;
        pool.reclaim(tick, staging_limit, true)
    } else {
        Vec::new()
    };
    for block in dropped_stg {
        crate::host::retire(block);
    }
}

fn spares(memory: Option<[u64; 4]>) -> usize {
    let kept = crate::resource::targets_room_kept(memory.map(|[budget, ..]| budget));
    match memory {
        Some([budget, used, ..]) if u128::from(used + kept) * 100 < u128::from(budget) * 80 => {
            SPARE_WITH_ROOM
        }
        _ => SPARE,
    }
}

/// Milliseconds until a piece given back is used again (5 s gives multi-frame
/// in-flight GPU work and deferred command lists ample time to drain before
/// a heap piece is reused or a 64 MiB heap block is retired).
const REST: u64 = 5000;

fn now() -> u64 {
    crate::host::now_ms()
}

/// How many blocks of textures are made ahead, so that one has been there
/// for a while when its first piece is taken.
///
/// A page fault of lists already on the card, in a texture made the same
/// tenth of a second as the first piece of a block made for it, lost the
/// device in runs n08 and n11 (2026-11-25): the title gives a slot that
/// those lists read by index a new texture. Why the card does not have the
/// new block's addresses yet is not known (n11 waited for `MakeResident`;
/// `indirect::tests::new_blocks_under_readers` never loses it). A block that
/// every submission begun before its making has left behind ([`Ripe`]) has
/// no such lists: pieces are cut from those first.
const AHEAD: usize = 2;

/// Submissions begun and finished ([`crate::host::submissions`]), and how
/// many blocks to make ahead (0: every block is ripe at once).
#[derive(Clone, Copy)]
struct Ripe {
    started: u64,
    finished: u64,
    ahead: usize,
}

impl Ripe {
    const ALL: Ripe = Ripe {
        started: 0,
        finished: 0,
        ahead: 0,
    };

    fn now() -> Ripe {
        let (started, finished) = crate::host::submissions();
        // Not more than are kept ([`room`]): they would go and be made again.
        Ripe {
            started,
            finished,
            ahead: AHEAD.min(SPARES.load(Ordering::Relaxed)),
        }
    }

    fn is<B>(self, block: &Block<B>) -> bool {
        self.ahead == 0 || block.made <= self.finished
    }
}

/// Pieces cut from blocks that were not ripe, for want of a ripe one.
static UNRIPE: AtomicU64 = AtomicU64::new(0);

/// The free ranges of a block: start and length, never two that touch.
struct Ranges(BTreeMap<u64, u64>, Option<(u64, u64)>);

impl Ranges {
    fn new(size: u64) -> Ranges {
        Ranges(BTreeMap::from([(0, size)]), None)
    }

    /// The tightest place for `len` bytes at a multiple of `align`: the free
    /// range with the least left over, the lowest such on a tie; an exact
    /// fit ends the look. The lowest place that fit cut small pieces from a
    /// block's big ranges while its small holes stayed, so big textures
    /// found no range and a block's holes seldom joined into a whole block
    /// to give back (foxhound b90bb90: 1.1 to 1.9 GB free in blocks while
    /// new textures went without).
    fn take(&mut self, len: u64, align: u64) -> Option<u64> {
        let mut best: Option<(u64, u64, u64, u64)> = None;
        for (&start, &size) in &self.0 {
            let at = start.next_multiple_of(align);
            if at + len > start + size {
                continue;
            }
            let left = start + size - at - len;
            // Ascending starts: a strict less keeps the lowest on a tie.
            if best.is_none_or(|(least, ..)| left < least) {
                best = Some((left, start, size, at));
            }
            if left == 0 {
                break;
            }
        }
        let (_, start, size, at) = best?;
        self.0.remove(&start);
        if at > start {
            self.0.insert(start, at - start);
        }
        if at + len < start + size {
            self.0.insert(at + len, start + size - at - len);
        }
        Some(at)
    }

    fn give(&mut self, mut start: u64, mut len: u64) {
        if let Some((&before, &size)) = self.0.range(..start).next_back()
            && before + size == start
        {
            self.0.remove(&before);
            (start, len) = (before, len + size);
        }
        if let Some(size) = self.0.remove(&(start + len)) {
            len += size;
        }
        if let Some((align, max)) = &mut self.1 {
            *max = (*max).max((start + len).saturating_sub(start.next_multiple_of(*align)));
        }
        self.0.insert(start, len);
    }

    fn whole(&self, size: u64) -> bool {
        self.0.get(&0) == Some(&size)
    }
}

/// A part of a block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piece {
    block: usize,
    start: u64,
    len: u64,
}

impl Piece {
    pub(crate) fn block(&self) -> usize {
        self.block
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.len
    }
}

struct Block<B> {
    memory: B,
    free: Ranges,
    /// The end of the highest piece ever taken: above it the memory is as
    /// it was made (zeros).
    used_to: u64,
    /// The newest submission begun when it was made ([`Ripe`]).
    made: u64,
    /// When that was (ms).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    since: u64,
    out: u64,
    leaving: u64,
    draining: bool,
    /// Its pieces lie at multiples of less than 64 KiB ([`small_apart`]): a
    /// block holds pieces of one kind, and an empty one takes either.
    small: bool,
}

struct Pool<B> {
    /// `None`: a block let go, its place to be used again.
    blocks: Vec<Option<Block<B>>>,
    /// Pieces given back, and when each may be used again.
    resting: VecDeque<(u64, Piece)>,
    /// Bytes of those pieces: free in their blocks only once rested.
    resting_bytes: u64,
    /// The empty blocks it was last told to keep, and the most it keeps.
    spare: usize,
    most: usize,
    /// No new block is asked for before this time after one was refused
    /// ([`Pool::grow`]).
    retry_growth_at: u64,
    /// Pieces are cut from the fullest block with room first, not the first
    /// one by index ([`fullest_first`]).
    fullest: bool,
}

impl<B: Clone> Pool<B> {
    const fn new(most: usize) -> Pool<B> {
        Pool {
            blocks: Vec::new(),
            resting: VecDeque::new(),
            resting_bytes: 0,
            spare: 0,
            most,
            retry_growth_at: 0,
            fullest: false,
        }
    }

    /// A piece of `len` bytes and the memory it lies in, and whether that
    /// part was ever used before; `make` makes a block when none has room.
    #[allow(dead_code)]
    fn take(
        &mut self,
        len: u64,
        align: u64,
        now: u64,
        make: impl FnMut() -> Option<B>,
    ) -> Option<(Piece, B, bool)> {
        self.take_ripe(len, align, now, Ripe::ALL, make)
    }

    /// The same from a block that is ripe, if one has room; `make` makes one
    /// ahead too, when few are empty.
    #[allow(dead_code)]
    fn take_ripe(
        &mut self,
        len: u64,
        align: u64,
        now: u64,
        ripe: Ripe,
        mut make: impl FnMut() -> Option<B>,
    ) -> Option<(Piece, B, bool)> {
        let mut dropped = Vec::new();
        self.take_piece(len, align, false, now, ripe, true, &mut dropped, &mut make)
    }

    fn take_piece(
        &mut self,
        len: u64,
        align: u64,
        small: bool,
        now: u64,
        ripe: Ripe,
        grow: bool,
        dropped: &mut Vec<B>,
        mut make: impl FnMut() -> Option<B>,
    ) -> Option<(Piece, B, bool)> {
        // With blocks made ahead, what would be an allocation of its own (and
        // new when the card first reads it) lies in one of those too.
        if len == 0 || len > if ripe.ahead > 0 { BLOCK } else { BLOCK / 2 } {
            return None;
        }
        dropped.extend(self.rested(now));
        let ready = |block: &Block<B>| {
            ripe.is(block)
                && (grow || block.made <= ripe.finished)
                && (block.small == small || block.free.whole(BLOCK))
        };
        // The first block with room by index, or with [`Pool::fullest`] the
        // one that keeps the most (ties by index; an empty block comes last,
        // a block being emptied after every other).
        let mut order: Vec<usize> = (0..self.blocks.len()).collect();
        if self.fullest {
            order.sort_by_key(|&i| {
                std::cmp::Reverse(
                    self.blocks[i]
                        .as_ref()
                        .map_or(0, |b| b.out.saturating_sub(b.leaving)),
                )
            });
        }
        let mut found = order.into_iter().find_map(|i| {
            let block = self.blocks[i].as_mut().filter(|b| !b.draining && ready(b))?;
            Some((i, block.free.take(len, align)?))
        });
        if found.is_none() {
            let mut draining: Vec<(std::cmp::Reverse<u64>, usize)> = self
                .blocks
                .iter()
                .enumerate()
                .filter_map(|(i, b)| {
                    let b = b.as_ref().filter(|b| b.draining && ready(b))?;
                    Some((std::cmp::Reverse(b.out.saturating_sub(b.leaving)), i))
                })
                .collect();
            draining.sort_unstable();
            found = draining
                .into_iter()
                .find_map(|(_, i)| Some((i, self.blocks[i].as_mut()?.free.take(len, align)?)));
        }
        if grow && found.is_none() && ripe.ahead > 0 {
            // The one that has been there the longest.
            let mut unripe: Vec<(u64, usize)> = self
                .blocks
                .iter()
                .enumerate()
                .filter_map(|(i, b)| {
                    let b = b
                        .as_ref()
                        .filter(|b| b.small == small || b.free.whole(BLOCK))?;
                    Some((b.made, i))
                })
                .collect();
            unripe.sort_unstable();
            found = unripe
                .into_iter()
                .find_map(|(_, i)| Some((i, self.blocks[i].as_mut()?.free.take(len, align)?)));
        }
        let (i, start) = match found {
            Some(found) => found,
            None if !grow => return None,
            None => {
                let memory = self.grow(now, &mut make)?;
                let i = self.add(memory, ripe.started, small);
                (i, self.blocks[i].as_mut()?.free.take(len, align)?)
            }
        };
        if grow && ripe.ahead > 0 {
            if !ripe.is(self.blocks[i].as_ref()?) {
                let n = UNRIPE.fetch_add(1, Ordering::Relaxed) + 1;
                if n.is_power_of_two() {
                    tracing::info!(
                        "textures cut from blocks made while lists ran that still run: {n}"
                    );
                }
            }
            let empty = self
                .blocks
                .iter()
                .flatten()
                .filter(|b| b.free.whole(BLOCK))
                .count();
            if empty < ripe.ahead
                && let Some(memory) = self.grow(now, &mut make)
            {
                self.add(memory, ripe.started, small);
            }
        }
        let block = self.blocks[i].as_mut()?;
        block.small = small;
        let again = start < block.used_to;
        block.used_to = block.used_to.max(start + len);
        block.out += len;
        if std::mem::take(&mut block.draining) {
            REFILLED.fetch_add(1, Ordering::Relaxed);
        }
        Some((
            Piece {
                block: i,
                start,
                len,
            },
            block.memory.clone(),
            again,
        ))
    }

    /// A new block from `make`, unless one was refused less than 500 ms ago
    /// (codec-d/cool_fox 08e4574d: a refused 64 MiB block is not asked for
    /// again for each small texture; the blocks there are still used).
    fn grow(&mut self, now: u64, make: &mut impl FnMut() -> Option<B>) -> Option<B> {
        if now < self.retry_growth_at {
            return None;
        }
        let block = make();
        if block.is_none() {
            self.retry_growth_at = now.saturating_add(500);
        }
        block
    }

    fn add(&mut self, memory: B, made: u64, small: bool) -> usize {
        let i = match self.blocks.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                self.blocks.push(None);
                self.blocks.len() - 1
            }
        };
        self.blocks[i] = Some(Block {
            memory,
            free: Ranges::new(BLOCK),
            used_to: 0,
            made,
            since: crate::host::now_ms(),
            out: 0,
            leaving: 0,
            draining: false,
            small,
        });
        i
    }

    fn give(&mut self, piece: Piece, now: u64) {
        if let Some(block) = self.blocks[piece.block].as_mut() {
            block.out = block.out.saturating_sub(piece.len);
        }
        self.resting_bytes += piece.len;
        self.resting.push_back((now + REST, piece));
    }

    /// Makes the pieces that rested long enough free, and returns empty
    /// blocks past [`SPARES`] so the caller can retire them after unlocking.
    fn rested(&mut self, now: u64) -> Vec<B> {
        self.reclaim(now, SPARES.load(Ordering::Relaxed), false)
    }

    /// [`Pool::rested`] with at most `limit` empty blocks kept; `sweep`: the
    /// empty blocks are looked at even if no piece came back. Returns overflow
    /// blocks so GPU heaps are retired asynchronously rather than unmapped live.
    fn reclaim(&mut self, now: u64, limit: usize, sweep: bool) -> Vec<B> {
        let mut any = false;
        while let Some(&(ready, piece)) = self.resting.front()
            && ready <= now
        {
            self.resting.pop_front();
            self.resting_bytes = self.resting_bytes.saturating_sub(piece.len);
            if let Some(block) = self.blocks[piece.block].as_mut() {
                block.free.give(piece.start, piece.len);
                any |= block.free.whole(BLOCK);
            }
        }
        let mut dropped = Vec::new();
        // (Without a piece given back too, once there is less room.)
        let most = limit.min(self.most);
        if sweep || any || most < self.spare {
            self.spare = most;
            let mut spare = 0;
            for block in &mut self.blocks {
                if let Some(b) = block.as_mut().filter(|b| b.free.whole(BLOCK)) {
                    b.draining = false;
                    b.leaving = 0;
                    spare += 1;
                    if spare > most
                        && let Some(old) = block.take()
                    {
                        dropped.push(old.memory);
                    }
                }
            }
        }
        dropped
    }

    fn blocks(&self) -> usize {
        self.blocks.iter().flatten().count()
    }
}

/// A mapped upload buffer's memory.
#[derive(Clone)]
struct Upload(ID3D12Resource, *mut u8);
// SAFETY: the mapping is written by the owners of its pieces, each its own.
unsafe impl Send for Upload {}

static TEXTURES: Mutex<Pool<ID3D12Heap>> = Mutex::new(Pool::new(64));
static STAGING: Mutex<Pool<Upload>> = Mutex::new(Pool::new(STAGING_KEPT));

fn lock<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Bytes of the pieces textures hold now.
static HELD: AtomicU64 = AtomicU64::new(0);

/// Bytes of the texture blocks no texture holds and no piece lies resting
/// in: the card's memory in use by us that new textures take first. A
/// resting piece is free only once it has rested ([`REST`]); counted as room,
/// it let `resource::room` say yes for textures its hole could not take yet.
pub(crate) fn texture_room() -> u64 {
    let pool = lock(&TEXTURES);
    (pool.blocks() as u64 * BLOCK)
        .saturating_sub(HELD.load(Ordering::Relaxed))
        .saturating_sub(pool.resting_bytes)
}

/// Textures the card had no room for, put in free space of blocks already
/// made (`texture_with_growth` without growth, `resource::in_existing_heap`),
/// and those that found none, since the start.
static IN_HOLES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// [`IN_HOLES`] for the memory line: placed, and found no place.
pub(crate) fn in_holes() -> [u64; 2] {
    IN_HOLES.each_ref().map(|n| n.load(Ordering::Relaxed))
}

static GOING: AtomicU64 = AtomicU64::new(0);
static GONE: AtomicU64 = AtomicU64::new(0);
static REFILLED: AtomicU64 = AtomicU64::new(0);

struct Going(#[allow(dead_code)] ID3D12Heap);

impl Drop for Going {
    fn drop(&mut self) {
        GOING.fetch_sub(BLOCK, Ordering::Relaxed);
        GONE.fetch_add(1, Ordering::Relaxed);
    }
}

fn let_go(block: ID3D12Heap) {
    GOING.fetch_add(BLOCK, Ordering::Relaxed);
    crate::host::retire(Going(block));
}

#[derive(Clone, Copy)]
pub(crate) struct Standing {
    pub(crate) out: u64,
    pub(crate) leaving: u64,
    pub(crate) draining: bool,
}

impl Standing {
    pub(crate) fn staying(&self) -> u64 {
        self.out.saturating_sub(self.leaving)
    }
}

pub(crate) fn texture_blocks() -> (Vec<Option<Standing>>, u64) {
    let each = lock(&TEXTURES)
        .blocks
        .iter()
        .map(|block| {
            block.as_ref().map(|b| Standing {
                out: b.out,
                leaving: b.leaving,
                draining: b.draining,
            })
        })
        .collect();
    (each, GOING.load(Ordering::Relaxed))
}

pub(crate) fn drain(only: &[usize]) {
    let mut pool = lock(&TEXTURES);
    for (i, block) in pool.blocks.iter_mut().enumerate() {
        if let Some(b) = block {
            b.draining = only.contains(&i) || b.draining && b.out == b.leaving;
        }
    }
}

pub(crate) fn drains() -> [u64; 5] {
    let (each, _) = texture_blocks();
    let count = |of: fn(&Standing) -> bool| each.iter().flatten().filter(|b| of(b)).count() as u64;
    [
        count(|_| true),
        count(|b| b.draining),
        count(|b| b.draining && b.out == b.leaving),
        GONE.load(Ordering::Relaxed),
        REFILLED.load(Ordering::Relaxed),
    ]
}

static STAGED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn staged() -> u64 {
    STAGED.load(Ordering::Relaxed)
}

/// For the memory line: blocks of textures and of staging buffers, in MiB.
pub(crate) fn memory() -> [u64; 2] {
    [
        lock(&TEXTURES).blocks() as u64 * (BLOCK >> 20),
        lock(&STAGING).blocks() as u64 * (BLOCK >> 20),
    ]
}

/// Part of a block of mapped upload memory, back in the pool when dropped.
pub(crate) struct StagingPiece(Piece);

impl Drop for StagingPiece {
    fn drop(&mut self) {
        STAGED.fetch_sub(self.0.len, Ordering::Relaxed);
        lock(&STAGING).give(self.0, now());
    }
}

/// `bytes` of upload memory, all zeros: the buffer it lies in, where in
/// that buffer, and its mapping. `None`: not pooled.
pub(crate) fn staging(
    host: &crate::host::Host,
    bytes: u64,
) -> Option<(StagingPiece, ID3D12Resource, u64, *mut u8)> {
    // Copies from a buffer begin at multiples of 512.
    let bytes = bytes.next_multiple_of(512);
    let mut dropped = Vec::new();
    let taken = lock(&STAGING).take_piece(
        bytes,
        512,
        false,
        now(),
        Ripe::ALL,
        true,
        &mut dropped,
        || {
            let (buffer, data) = host.texture_staging(BLOCK)?;
            crate::host::name(&buffer, || "staging of textures (a block)".into());
            Some(Upload(buffer, data))
        },
    );
    for old in dropped {
        crate::host::retire(old);
    }
    let (piece, memory, again) = taken?;
    STAGED.fetch_add(piece.len, Ordering::Relaxed);
    let owned = StagingPiece(piece);
    // SAFETY: the piece lies in the block's mapping.
    let data = unsafe { memory.1.add(piece.start as usize) };
    if again {
        // What is not detiled into it (an unmapped texture) uploads zeros,
        // as from a buffer of its own.
        // SAFETY: the piece is ours alone.
        unsafe { std::ptr::write_bytes(data, 0, bytes as usize) };
    }
    Some((owned, memory.0, piece.start, data))
}

/// An object the host texture holds and releases when it goes: its piece
/// is free then.
#[repr(C)]
struct Reclaim {
    methods: &'static [*const (); 3],
    references: AtomicU32,
    piece: Piece,
    leaving: AtomicBool,
    /// Placed at a multiple of less than 64 KiB ([`SMALL`]).
    small: bool,
    /// A small texture at a 64 KiB multiple for want of a block of its kind:
    /// its bytes at a 4 KiB multiple ([`WIDE_FOR_WANT`]), else 0.
    small_bytes: u64,
}

struct Methods([*const (); 3]);
// SAFETY: function addresses only.
unsafe impl Sync for Methods {}

static RECLAIM: Methods = Methods([
    query as *const (),
    add_ref as *const (),
    release as *const (),
]);

unsafe extern "system" fn query(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    const E_NOINTERFACE: HRESULT = HRESULT(0x8000_4002_u32 as i32);
    // SAFETY: COM's arguments.
    unsafe {
        if out.is_null() {
            return HRESULT(0x8000_4003_u32 as i32);
        }
        if iid.as_ref().is_some_and(|iid| *iid == IUnknown::IID) {
            add_ref(this);
            *out = this;
            return HRESULT(0);
        }
        *out = std::ptr::null_mut();
    }
    E_NOINTERFACE
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: one of ours, alive while a reference to it is.
    unsafe {
        (*this.cast::<Reclaim>())
            .references
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: as above; the last reference frees the box it was made as.
    unsafe {
        let left = (*this.cast::<Reclaim>())
            .references
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            let gone = Box::from_raw(this.cast::<Reclaim>());
            HELD.fetch_sub(gone.piece.len, Ordering::Relaxed);
            if gone.small {
                counted_small(gone.piece.len, false);
            }
            if gone.small_bytes != 0 {
                counted_wide_for_want(gone.piece.len, gone.small_bytes, false);
            }
            let now = now();
            let mut pool = lock(&TEXTURES);
            if gone.leaving.load(Ordering::Relaxed)
                && let Some(block) = pool.blocks[gone.piece.block].as_mut()
            {
                block.leaving = block.leaving.saturating_sub(gone.piece.len);
            }
            pool.give(gone.piece, now);
        }
        left
    }
}

/// Diagnostics: whether the card reads a pooled texture inside the piece it
/// was placed in. A block's address is taken as the lowest of its textures'
/// descriptor bases less their pieces' starts (a texture's first level may
/// lie past its piece's start, never before it); a texture whose first level
/// the card would read from past its piece's end is said loudly.
#[cfg(feature = "diagnostics")]
fn where_the_card_reads(heap: &ID3D12Heap, texture: &ID3D12Resource, piece: Piece) {
    static BLOCKS: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());
    static SAID: AtomicU64 = AtomicU64::new(0);
    let Some(base) = crate::book::address(texture) else {
        return;
    };
    let Some(seen) = base.checked_sub(piece.start) else {
        return;
    };
    let raw = heap.as_raw() as usize;
    let block = {
        let mut blocks = BLOCKS.lock().unwrap_or_else(|e| e.into_inner());
        match blocks.iter_mut().find(|b| b.0 == raw) {
            Some(b) => {
                b.1 = b.1.min(seen);
                b.1
            }
            None => {
                if blocks.len() >= 4096 {
                    blocks.remove(0);
                }
                blocks.push((raw, seen));
                seen
            }
        }
    };
    let into = base - block - piece.start;
    // SAFETY: a live texture.
    let desc = unsafe { texture.GetDesc() };
    // The first level's bytes, as a copy would have them.
    let mut level = 0u64;
    if let Some(host) = crate::host::made_host() {
        // SAFETY: plain query of a valid description.
        unsafe {
            host.device.GetCopyableFootprints(
                &desc,
                0,
                1,
                0,
                None,
                None,
                None,
                Some(&raw mut level),
            )
        };
    }
    if into + level > piece.len {
        let n = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 50 || n.is_power_of_two() {
            // (Debug only: it assumes a texture's address is its block's
            // start and its piece's offset, which this driver does not
            // keep: 56 false alarms in run pool-1.)
            tracing::debug!(
                times = n,
                base = format_args!("{base:#x}"),
                piece_start = format_args!("{:#x}", piece.start),
                piece_len = format_args!("{:#x}", piece.len),
                into = format_args!("{into:#x}"),
                first_level_bytes = format_args!("{level:#x}"),
                width = desc.Width,
                height = desc.Height,
                levels = desc.MipLevels,
                format = desc.Format.0,
                "POOL: the card reads a pooled texture's first level past the end of the piece it was placed in"
            );
        }
    }
    // Every placement offset and where the first level lies, a few of them.
    static SHOWN: AtomicU64 = AtomicU64::new(0);
    if into > 0 && SHOWN.fetch_add(1, Ordering::Relaxed) < 40 {
        tracing::info!(
            into = format_args!("{into:#x}"),
            piece_start = format_args!("{:#x}", piece.start),
            piece_len = format_args!("{:#x}", piece.len),
            width = desc.Width,
            height = desc.Height,
            levels = desc.MipLevels,
            format = desc.Format.0,
            alignment = desc.Alignment,
            "pool: a texture's first level lies past its piece's start"
        );
    }
}

/// Textures made in the last second ([`fresh`]), and when.
static RECENT: Mutex<VecDeque<(usize, u64)>> = Mutex::new(VecDeque::new());

/// Whether `texture` was made in a block in the last second.
pub(crate) fn fresh(texture: &ID3D12Resource) -> bool {
    let raw = texture.as_raw() as usize;
    let since = now().saturating_sub(1000);
    RECENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .rev()
        .take_while(|r| r.1 >= since)
        .any(|r| r.0 == raw)
}

fn made_now(texture: &ID3D12Resource) {
    let now = now();
    let raw = texture.as_raw() as usize;
    {
        let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
        while recent.front().is_some_and(|r| r.1 + 1000 < now) {
            recent.pop_front();
        }
        recent.push_back((raw, now));
    }
    let begun = crate::host::submissions().0;
    NEWEST_BEGUN.fetch_max(begun, Ordering::Relaxed);
    let mut unseen = UNSEEN.lock().unwrap_or_else(|e| e.into_inner());
    let finished = crate::host::submissions().1;
    // Those every submission begun before them has left behind are no
    // one's concern any more (and a raw pointer may come again).
    unseen.retain(|_, b| *b > finished);
    unseen.insert(raw, begun);
}

/// Pooled textures made while submissions begun before them may still run:
/// the submissions begun when each was made.
static UNSEEN: std::sync::LazyLock<Mutex<std::collections::HashMap<usize, u64>>> =
    std::sync::LazyLock::new(Default::default);
/// The newest of those numbers (nothing to look up once it has finished).
static NEWEST_BEGUN: AtomicU64 = AtomicU64::new(0);

/// Whether a texture was made in a block while a submission begun before
/// it may still run ([`begun_before`]).
pub(crate) fn any_unseen() -> bool {
    NEWEST_BEGUN.load(Ordering::Relaxed) > crate::host::submissions().1
}

/// The submissions begun when `texture` was made in a block, if one of
/// those may still be on the card: lists already sent then must not find it
/// in a slot they read by index.
/// Every device loss with the pool in the report (runs n08, n11, n15,
/// steps-ab2, start-3 and the user's play-1125-2107) was a page fault at the
/// first byte of a texture made that very millisecond, its title slot
/// changed "at once" while lists sent before it read that slot by index.
pub(crate) fn begun_before(texture: &ID3D12Resource) -> Option<u64> {
    if !any_unseen() {
        return None;
    }
    let finished = crate::host::submissions().1;
    let raw = texture.as_raw() as usize;
    let unseen = UNSEEN.lock().unwrap_or_else(|e| e.into_inner());
    unseen.get(&raw).copied().filter(|&begun| begun > finished)
}

const KEY: GUID = GUID::from_u128(0x6f0e2f0c_5a59_4b1e_9a3f_7f4d2c9be713);

fn with_reclaim<T>(texture: &ID3D12Resource, read: impl FnOnce(&Reclaim) -> T) -> Option<T> {
    let mut object: *mut c_void = std::ptr::null_mut();
    let mut size = size_of::<*mut c_void>() as u32;
    unsafe {
        texture
            .GetPrivateData(&KEY, &mut size, Some((&raw mut object).cast()))
            .ok()?;
        if object.is_null() {
            return None;
        }
        let read = read(&*object.cast::<Reclaim>());
        release(object);
        Some(read)
    }
}

pub(crate) fn piece_of(texture: &ID3D12Resource) -> Option<Piece> {
    with_reclaim(texture, |reclaim| reclaim.piece)
}

pub(crate) fn leaving(texture: &ID3D12Resource) {
    with_reclaim(texture, |reclaim| {
        if !reclaim.leaving.swap(true, Ordering::Relaxed)
            && let Some(block) = lock(&TEXTURES).blocks[reclaim.piece.block].as_mut()
        {
            block.leaving += reclaim.piece.len;
        }
    });
}

/// Makes `texture` give `piece` back when the last reference to it goes.
fn give_back_with(texture: &ID3D12Resource, piece: Piece, small: bool, small_bytes: u64) {
    let made = Box::into_raw(Box::new(Reclaim {
        methods: &RECLAIM.0,
        references: AtomicU32::new(1),
        piece,
        leaving: AtomicBool::new(false),
        small,
        small_bytes,
    }));
    // SAFETY: a COM object of ours with one reference, which this takes and
    // drops at the end; the texture takes its own.
    unsafe {
        let object = IUnknown::from_raw(made.cast());
        if texture.SetPrivateDataInterface(&KEY, &object).is_err() {
            // Never given back: the piece stays taken, nothing is reused
            // under a texture that may be alive.
            std::mem::forget(object);
        }
    }
}

pub(crate) fn allocation_info(
    device: &ID3D12Device,
    desc: D3D12_RESOURCE_DESC,
) -> D3D12_RESOURCE_ALLOCATION_INFO {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let ask = || unsafe { device.GetResourceAllocationInfo(0, &[desc]) };
    if !*ENABLED.get_or_init(|| {
        std::env::var_os("VICTORY_TEXTURE_ALLOCATION_INFO").is_some_and(|v| v == "1")
    }) {
        return ask();
    }
    type Cache = std::collections::HashMap<[u64; 8], D3D12_RESOURCE_ALLOCATION_INFO>;
    static CACHE: std::sync::LazyLock<std::sync::RwLock<Cache>> =
        std::sync::LazyLock::new(Default::default);
    let key = [
        device.as_raw() as u64,
        desc.Alignment,
        desc.Width,
        u64::from(desc.Height)
            | u64::from(desc.DepthOrArraySize) << 32
            | u64::from(desc.MipLevels) << 48,
        u64::from(desc.Dimension.0 as u32) | u64::from(desc.Format.0 as u32) << 32,
        u64::from(desc.SampleDesc.Count) | u64::from(desc.SampleDesc.Quality) << 32,
        u64::from(desc.Layout.0 as u32),
        u64::from(desc.Flags.0 as u32),
    ];
    if let Some(info) = CACHE.read().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return *info;
    }
    let info = ask();
    if info.SizeInBytes != u64::MAX {
        let mut cache = CACHE.write().unwrap_or_else(|e| e.into_inner());
        if cache.len() < 8192 {
            cache.insert(key, info);
        }
    }
    info
}

/// The most blocks of textures there are (`VICTORY_TEXTURE_POOL_MB`, 0: no
/// limit; on NVIDIA by default one eighth of the reported local-memory budget,
/// capped at the 1,536 MB measured on a 12 GB card; elsewhere none).
///
/// The cap avoids the holes between live textures that once left the card
/// without room for allocations made every frame. Scaling the default keeps
/// the same share on 8 GB cards instead of reserving the full 1,536 MB.
fn default_texture_pool_mb(nvidia: bool, local_budget_mb: Option<u64>) -> u64 {
    let mb = if nvidia {
        local_budget_mb.unwrap_or(8 * 1024) / 8
    } else {
        0
    };
    mb.min(1536)
}

fn texture_blocks_most() -> u64 {
    static MOST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| {
        let host = crate::host::host();
        let nvidia = host.is_some_and(|h| h.nvidia());
        let default_mb = default_texture_pool_mb(
            nvidia,
            host.and_then(|h| h.video_memory())
                .map(|memory| memory[0] >> 20)
                .filter(|&mb| mb > 0),
        );
        let mb = std::env::var("VICTORY_TEXTURE_POOL_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(default_mb);
        if mb == 0 {
            return u64::MAX;
        }
        let most = (mb << 20).div_ceil(BLOCK);
        tracing::info!("texture blocks: at most {most} ({mb} MB; VICTORY_TEXTURE_POOL_MB)");
        most
    })
}

/// Whether the most blocks of textures come down while the card is past its
/// budget (`VICTORY_POOL_SHRINK=1`, off). The driver's own use of the card can
/// grow by 512 MB in one step while the world plays (the prison replay, 6 runs
/// of 46 on 2026-12-03/04); nothing of ours went back then (no block ever
/// empties) and once the frame rate fell to 3 a second. With the switch the
/// most blocks come down by what is past the budget, the sweep waits out that
/// many and moves the textures in use out of them (as `VICTORY_POOL_MOVE`), and
/// the blocks come back one at a time after a quiet minute ([`shrink_step`]).
pub(crate) fn shrink_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("VICTORY_POOL_SHRINK").is_some_and(|v| v == "1");
        if on {
            tracing::info!("texture blocks: fewer while the card is past its budget (VICTORY_POOL_SHRINK)");
        }
        on
    })
}

/// How many blocks the most is down by now ([`shrink_step`]).
static LOWERED: AtomicU64 = AtomicU64::new(0);

/// What [`shrink_step`] keeps between looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shrink {
    /// Blocks the most is down by.
    pub(crate) lowered: u64,
    /// Since when the card has been past [`SHRINK_OVER`] % of its budget.
    over_since: Option<u64>,
    /// Since when it has been below [`SHRINK_CALM`] %.
    calm_since: Option<u64>,
}

/// Past this share of the budget for [`SHRINK_OVER_MS`], the most comes down.
/// (Not lower: the prison replay ran at 96-98 % for minutes with nothing wrong;
/// the fall to 3 frames a second came at 99.8 %.)
const SHRINK_OVER: u64 = 99;
const SHRINK_OVER_MS: u64 = 5_000;
/// The share the most comes down to, and below which it may come back.
const SHRINK_TO: u64 = 97;
const SHRINK_CALM: u64 = 95;
const SHRINK_CALM_MS: u64 = 60_000;

/// One look at the card (`budget`, `used`, bytes) at `now` (ms): past
/// [`SHRINK_OVER`] % for [`SHRINK_OVER_MS`], the most comes down by the blocks
/// that are past [`SHRINK_TO`] % (one at least), again every
/// [`SHRINK_OVER_MS`] while it stays there, by `most_down` blocks at most;
/// below [`SHRINK_CALM`] % for [`SHRINK_CALM_MS`], one block comes back, and one
/// more after every further quiet stretch. Between the two nothing changes.
pub(crate) fn shrink_step(s: Shrink, budget: u64, used: u64, now: u64, most_down: u64) -> Shrink {
    if budget == 0 {
        return s;
    }
    let share = |percent: u64| u128::from(budget) * u128::from(percent);
    let used100 = u128::from(used) * 100;
    if used100 >= share(SHRINK_OVER) {
        let since = s.over_since.unwrap_or(now);
        if now.saturating_sub(since) < SHRINK_OVER_MS {
            return Shrink { over_since: Some(since), calm_since: None, ..s };
        }
        let past = used.saturating_sub((share(SHRINK_TO) / 100) as u64);
        let lowered = (s.lowered + past.div_ceil(BLOCK).max(1)).min(most_down);
        return Shrink { lowered, over_since: Some(now), calm_since: None };
    }
    if used100 < share(SHRINK_CALM) && s.lowered > 0 {
        let since = s.calm_since.unwrap_or(now);
        if now.saturating_sub(since) < SHRINK_CALM_MS {
            return Shrink { over_since: None, calm_since: Some(since), ..s };
        }
        return Shrink { lowered: s.lowered - 1, over_since: None, calm_since: Some(now) };
    }
    Shrink { over_since: None, calm_since: None, ..s }
}

/// [`texture_blocks_most`] less what [`shrink_step`] took off.
fn texture_blocks_most_now() -> u64 {
    let most = texture_blocks_most();
    if most == u64::MAX {
        return most;
    }
    most.saturating_sub(LOWERED.load(Ordering::Relaxed))
}

/// The sweep's look at the card with `VICTORY_POOL_SHRINK=1`: the most blocks
/// now, and how many blocks of textures there are past it.
pub(crate) fn shrink_tick(memory: Option<[u64; 4]>) -> u64 {
    static STATE: Mutex<Shrink> = Mutex::new(Shrink { lowered: 0, over_since: None, calm_since: None });
    let most = texture_blocks_most();
    if !shrink_on() || most == u64::MAX {
        return 0;
    }
    if let Some([budget, used, ..]) = memory {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let next = shrink_step(*state, budget, used, now(), most / 2);
        if next.lowered != state.lowered {
            tracing::info!(
                lowered = next.lowered,
                most = most - next.lowered,
                blocks = lock(&TEXTURES).blocks(),
                used_mb = used >> 20,
                budget_mb = budget >> 20,
                "texture blocks: the most {} while the card is past its budget (VICTORY_POOL_SHRINK)",
                if next.lowered > state.lowered { "comes down" } else { "comes back" }
            );
        }
        *state = next;
        LOWERED.store(next.lowered, Ordering::Relaxed);
    }
    (lock(&TEXTURES).blocks() as u64).saturating_sub(texture_blocks_most_now())
}

/// Whether small textures lie at multiples of 4 KiB in their blocks: by
/// default on NVIDIA, elsewhere with `VICTORY_POOL_SMALL=1` (`=0` turns it off;
/// or its `VICTORY_AB` switch; off: every texture at a multiple of 64 KiB).
/// Host-side only: not part of the pipelines' key. On NVIDIA (RTX 4070, 615)
/// the replays gave about 1 GB more room and a half to three quarters fewer
/// slots shown neutral, at the same frame rate.
///
/// Off elsewhere since upstream took it out after two device losses (AMD, 2026-11-25):
/// both in a block-compressed 256x256 texture at a 4 KiB multiple that is no
/// 64 KiB one, never used before, read the moment its slot was made. SandBar
/// f590af8b found on an RTX 4070 Ti SUPER that a small texture in the same
/// 64 KiB of a block as one of 64 KiB multiples goes wrong (black walls), and
/// keeps them apart ([`small_apart`]). NVIDIA 615 (RTX 4070) gives small
/// textures an alignment of 1 KiB, and vkd3d asks 4 KiB of it unpadded.
fn small_placement() -> bool {
    if let Some(on) = crate::ab::pick("VICTORY_POOL_SMALL") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| match std::env::var_os("VICTORY_POOL_SMALL") {
        Some(v) => v == "1",
        None => crate::host::host().is_some_and(|h| h.nvidia()),
    })
}

/// Whether the textures at multiples of 4 KiB are cut from blocks that hold
/// only such textures (`VICTORY_POOL_SMALL_APART=0`: from any block): a block
/// holds one kind, an empty block takes either (SandBar f590af8b: the card maps
/// a block's memory in pages of one size or the other).
fn small_apart() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_POOL_SMALL_APART").is_none_or(|v| v != "0"))
}

/// Textures at multiples of 4 KiB now: how many, their bytes, and the bytes
/// they would take at multiples of 64 KiB.
static SMALL: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn counted_small(len: u64, made: bool) {
    let each = [1, len, len.next_multiple_of(64 << 10)];
    for (n, by) in SMALL.iter().zip(each) {
        if made {
            n.fetch_add(by, Ordering::Relaxed);
        } else {
            n.fetch_sub(by, Ordering::Relaxed);
        }
    }
}

/// Textures asked at 4 KiB that stayed at 64 KiB, since the start: those the
/// host gave 4 KiB but no saving ([`small_pays`]), those it refused 4 KiB
/// (most of these have a top level past 64 KiB, never small), and those that
/// found no block of small pieces with room.
static SMALL_KEPT_WIDE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// [`SMALL`] and [`SMALL_KEPT_WIDE`] for the texture-blocks line: count, MiB at
/// 4 KiB, MiB at 64 KiB; kept at 64 KiB for no saving, refused 4 KiB, no block.
pub(crate) fn small() -> [u64; 6] {
    let [n, at4k, at64k] = SMALL.each_ref().map(|n| n.load(Ordering::Relaxed));
    let [no_saving, refused, no_block] = SMALL_KEPT_WIDE
        .each_ref()
        .map(|n| n.load(Ordering::Relaxed));
    [n, at4k >> 20, at64k >> 20, no_saving, refused, no_block]
}

/// Small textures at a 64 KiB multiple now for want of a block of their
/// kind with room: how many, their bytes, and their bytes at 4 KiB multiples.
static WIDE_FOR_WANT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn counted_wide_for_want(len: u64, small_bytes: u64, made: bool) {
    for (n, by) in WIDE_FOR_WANT.iter().zip([1, len, small_bytes]) {
        if made {
            n.fetch_add(by, Ordering::Relaxed);
        } else {
            n.fetch_sub(by, Ordering::Relaxed);
        }
    }
}

/// [`WIDE_FOR_WANT`] for the texture-blocks line: how many, and the MiB they
/// take more than at 4 KiB multiples.
pub(crate) fn wide_for_want() -> [u64; 2] {
    let [n, wide, small] = WIDE_FOR_WANT.each_ref().map(|n| n.load(Ordering::Relaxed));
    [n, wide.saturating_sub(small) >> 20]
}

/// The texture blocks now, of small pieces and of wide ones: how many hold
/// something, the MiB their textures hold, and the MiB free in them (pieces
/// resting counted free); and how many blocks are empty.
pub(crate) fn census() -> ([[u64; 3]; 2], u64) {
    let pool = lock(&TEXTURES);
    let mut kinds = [[0u64; 3]; 2];
    let mut empty = 0;
    for b in pool.blocks.iter().flatten() {
        if b.out == 0 {
            empty += 1;
            continue;
        }
        let kind = &mut kinds[usize::from(!b.small)];
        kind[0] += 1;
        kind[1] += b.out;
        kind[2] += BLOCK.saturating_sub(b.out);
    }
    for kind in &mut kinds {
        kind[1] >>= 20;
        kind[2] >>= 20;
    }
    (kinds, empty)
}

/// Whether a texture is cut from the fullest block with room
/// (`VICTORY_POOL_FULLEST=1`), not from the first one by index (from
/// TrustNo1/Darner, where it is on: cut from the first one, new textures fill
/// the holes old ones left in every block, so a block is seldom empty and
/// given back; cut from the fullest, the sparse ones empty as their textures
/// go). Off by default for now.
fn fullest_first() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("VICTORY_POOL_FULLEST").is_some_and(|v| v == "1");
        tracing::info!(on, "texture blocks: the fullest with room first (VICTORY_POOL_FULLEST)");
        on
    })
}

/// Whether a texture the host places at 4 KiB multiples (`small` bytes) takes
/// less there than at 64 KiB multiples (`wide` bytes): not when the host pads
/// it to its 64 KiB size, nor when it fills its 64 KiB anyway. Equal sizes are
/// the rule (NVIDIA 615 asks 1 KiB of small textures, unpadded).
fn small_pays(small: u64, wide: u64) -> bool {
    small != u64::MAX
        && wide != u64::MAX
        && small.next_multiple_of(4 << 10) < wide.next_multiple_of(64 << 10)
}

/// The first small textures' sizes at 4 KiB and at 64 KiB, in the log.
fn said_small(small: u64, wide: u64, wide_alignment: u64) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
        tracing::info!(
            small,
            wide,
            wide_alignment,
            "a small texture: bytes at a 4 KiB multiple, and at its own alignment (VICTORY_POOL_SMALL)"
        );
    }
}

/// A new block of texture memory, resident, or none.
fn texture_block(device: &ID3D12Device) -> Option<ID3D12Heap> {
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: BLOCK,
        Properties: D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES | crate::host::not_resident(),
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain creation.
    if let Err(e) = unsafe { device.CreateHeap(&desc, &mut heap) } {
        crate::residency::allocation_error(&e);
        tracing::warn!(error = %e, "no block of texture memory");
    }
    if let Some(h) = &heap
        && let Err(e) = crate::host::resident(h)
    {
        tracing::warn!(error = %e, "a block of texture memory is not resident");
        return None;
    }
    heap
}

/// A new block of textures, unless the card guard (`VICTORY_CARD_GUARD=1`)
/// says it would take the card past its target ([`crate::guard::may_grow`]).
fn guarded_block(device: &ID3D12Device) -> Option<ID3D12Heap> {
    if !crate::guard::may_grow(BLOCK, crate::guard::BLOCK) {
        return None;
    }
    let block = texture_block(device);
    if block.is_some() {
        crate::guard::grew(BLOCK);
    }
    block
}

pub(crate) unsafe fn texture_with_growth(
    device: &ID3D12Device,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
    grow: bool,
) -> Option<ID3D12Resource> {
    // Every texture lies at a multiple of 64 KiB, unless `VICTORY_POOL_SMALL=1`
    // ([`small_placement`]): then a small one (top level of 64 KiB at most) at
    // a multiple of 4 KiB where the host gives that alignment for it.
    // SAFETY: the caller's description.
    let mut d = unsafe { *desc };
    d.Alignment = if small_placement() {
        u64::from(D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT)
    } else {
        0
    };
    // SAFETY: plain queries.
    let mut info = allocation_info(device, d);
    if d.Alignment != 0 && info.SizeInBytes != u64::MAX && info.Alignment == d.Alignment {
        // A host that pads a small texture to its 64 KiB size saves nothing.
        let wide = allocation_info(device, D3D12_RESOURCE_DESC { Alignment: 0, ..d });
        said_small(info.SizeInBytes, wide.SizeInBytes, wide.Alignment);
        if !small_pays(info.SizeInBytes, wide.SizeInBytes) {
            SMALL_KEPT_WIDE[0].fetch_add(1, Ordering::Relaxed);
            d.Alignment = 0;
            info = wide;
        }
    }
    if info.SizeInBytes == u64::MAX || info.Alignment != d.Alignment {
        if d.Alignment != 0 {
            SMALL_KEPT_WIDE[1].fetch_add(1, Ordering::Relaxed);
        }
        d.Alignment = 0;
        info = allocation_info(device, d);
    }
    if info.SizeInBytes == u64::MAX {
        return None;
    }
    let mut small = d.Alignment != 0;
    let mut dropped = Vec::new();
    // Past [`texture_blocks_most`] a texture is an allocation of its own:
    // the pool's blocks come back only when every piece has gone, and that
    // one comes back when it goes.
    let grow = grow && (lock(&TEXTURES).blocks() as u64) < texture_blocks_most_now();
    let fullest = fullest_first();
    let mut taken = {
        let mut pool = lock(&TEXTURES);
        pool.fullest = fullest;
        pool.take_piece(
        info.SizeInBytes,
        info.Alignment.max(1),
        small && small_apart(),
        now(),
        Ripe::now(),
        grow,
        &mut dropped,
        || guarded_block(device),
        )
    };
    let mut small_bytes = 0;
    if taken.is_none() && small && small_apart() {
        // No block of small pieces with room, and none to make or empty: at a
        // multiple of 64 KiB in the others, as with the switch off (it is
        // turned on while every block is taken, say).
        SMALL_KEPT_WIDE[2].fetch_add(1, Ordering::Relaxed);
        small_bytes = info.SizeInBytes.next_multiple_of(4 << 10);
        d.Alignment = 0;
        info = allocation_info(device, d);
        if info.SizeInBytes == u64::MAX {
            return None;
        }
        small = false;
        taken = lock(&TEXTURES).take_piece(
            info.SizeInBytes,
            info.Alignment.max(1),
            false,
            now(),
            Ripe::now(),
            grow,
            &mut dropped,
            || guarded_block(device),
        );
    }
    for old in dropped {
        let_go(old);
    }
    if !grow {
        IN_HOLES[usize::from(taken.is_none())].fetch_add(1, Ordering::Relaxed);
    }
    #[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
    let (piece, heap, again) = taken?;
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: the piece is no one else's; the heap lives while a piece of
    // it is taken.
    let result =
        unsafe { device.CreatePlacedResource(&heap, piece.start, &d, state, None, &mut made) };
    match (result, made) {
        (Ok(()), Some(made)) => {
            HELD.fetch_add(piece.len, Ordering::Relaxed);
            if small {
                counted_small(piece.len, true);
            }
            if small_bytes != 0 {
                counted_wide_for_want(piece.len, small_bytes, true);
            }
            give_back_with(&made, piece, small, small_bytes);
            made_now(&made);
            #[cfg(feature = "diagnostics")]
            {
                crate::book::made(&made, || "a texture in a block".into());
                where_the_card_reads(&heap, &made, piece);
                crate::book::block(&heap, &made, piece.start, BLOCK);
                crate::book::note(made.as_raw() as usize, || {
                    let block = lock(&TEXTURES)
                        .blocks
                        .get(piece.block)
                        .and_then(Option::as_ref)
                        .map(|b| (b.made, b.since));
                    let (submission, since) = block.unwrap_or_default();
                    format!(
                        "; piece {:#x}+{:#x} of block {} {:#x} made {:.1} s before it at submission {submission}, used before: {again}, made at submissions {:?}",
                        piece.start,
                        piece.len,
                        piece.block,
                        heap.as_raw() as usize,
                        now().saturating_sub(since) as f64 / 1e3,
                        crate::host::submissions()
                    )
                });
            }
            Some(made)
        }
        _ => {
            lock(&TEXTURES).give(piece, now());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_texture_pool_scales_with_local_vram() {
        assert_eq!(super::default_texture_pool_mb(true, Some(8 * 1024)), 1024);
        assert_eq!(super::default_texture_pool_mb(true, Some(12 * 1024)), 1536);
        assert_eq!(super::default_texture_pool_mb(true, Some(16 * 1024)), 1536);
        assert_eq!(super::default_texture_pool_mb(true, None), 1024);
        assert_eq!(super::default_texture_pool_mb(false, Some(8 * 1024)), 0);
    }

    use super::*;

    /// The most comes down only past 99 % for 5 s, by the blocks past 97 %,
    /// again while it stays there, never past the floor; it comes back one
    /// block a quiet minute, and between 95 and 99 % nothing changes.
    #[test]
    fn the_most_blocks_come_down_past_the_budget_and_back_after_quiet() {
        const MB: u64 = 1 << 20;
        let budget = 10_000 * MB;
        let at = |percent_x10: u64| budget / 1000 * percent_x10;
        let s = Shrink::default();
        // 98 %: nothing, however long.
        let s = shrink_step(s, budget, at(980), 0, 12);
        let s = shrink_step(s, budget, at(980), 600_000, 12);
        assert_eq!(s.lowered, 0);
        // 99.5 %: not before 5 s.
        let s = shrink_step(s, budget, at(995), 1_000_000, 12);
        assert_eq!(s.lowered, 0);
        let s = shrink_step(s, budget, at(995), 1_004_000, 12);
        assert_eq!(s.lowered, 0);
        // At 5 s: 2.5 % of 10,000 MB = 250 MB past 97 %, four blocks of 64 MB.
        let s = shrink_step(s, budget, at(995), 1_005_000, 12);
        assert_eq!(s.lowered, 4);
        // Still there 5 s later: four more, then the floor.
        let s = shrink_step(s, budget, at(995), 1_010_000, 12);
        assert_eq!(s.lowered, 8);
        let s = shrink_step(s, budget, at(995), 1_015_000, 12);
        let s = shrink_step(s, budget, at(995), 1_020_000, 12);
        assert_eq!(s.lowered, 12);
        // 96 %: neither down nor back.
        let s = shrink_step(s, budget, at(960), 1_030_000, 12);
        let s = shrink_step(s, budget, at(960), 2_000_000, 12);
        assert_eq!(s.lowered, 12);
        // 90 %: one back after a quiet minute, one more after the next.
        let s = shrink_step(s, budget, at(900), 2_000_000, 12);
        let s = shrink_step(s, budget, at(900), 2_059_000, 12);
        assert_eq!(s.lowered, 12);
        let s = shrink_step(s, budget, at(900), 2_060_000, 12);
        assert_eq!(s.lowered, 11);
        let s = shrink_step(s, budget, at(900), 2_120_000, 12);
        assert_eq!(s.lowered, 10);
        // A moment past 99 % again restarts the quiet minute.
        let s = shrink_step(s, budget, at(992), 2_130_000, 12);
        let s = shrink_step(s, budget, at(900), 2_131_000, 12);
        let s = shrink_step(s, budget, at(900), 2_180_000, 12);
        assert_eq!(s.lowered, 10);
        // No budget known: nothing.
        assert_eq!(shrink_step(s, 0, at(999), 9_000_000, 12), s);
    }


    /// A small texture goes to a 4 KiB multiple only when that takes less.
    #[test]
    fn small_placement_only_where_it_saves() {
        // Unpadded, as NVIDIA 615 gives them: BC1 128x128 with its levels, and
        // one level of 32 KiB.
        assert!(small_pays(13312, 13312));
        assert!(small_pays(32768, 32768));
        // Fills its 64 KiB either way: one level of 64 KiB.
        assert!(!small_pays(65536, 65536));
        // A BC7 256x256 with its levels: 88 KiB against 128 KiB.
        assert!(small_pays(89600, 89600));
        // Padded by the host to its 64 KiB alignment: 13312 + 60 KiB.
        assert!(!small_pays(13312 + (60 << 10), 13312));
        // Refused either way.
        assert!(!small_pays(u64::MAX, 13312));
        assert!(!small_pays(13312, u64::MAX));
    }

    /// Pieces at 4 KiB multiples and pieces of 64 KiB multiples never share a
    /// block while it holds anything; an emptied block takes either kind.
    #[test]
    fn small_and_wide_pieces_keep_to_blocks_of_their_kind() {
        let mut pool: Pool<u32> = Pool::new(8);
        let mut dropped = Vec::new();
        let mut take = |pool: &mut Pool<u32>, len: u64, small: bool, now: u64, made: u32| {
            let align = if small { 4096 } else { 64 << 10 };
            pool.take_piece(
                len,
                align,
                small,
                now,
                Ripe::ALL,
                true,
                &mut dropped,
                || Some(made),
            )
            .map(|(piece, memory, _)| (piece, memory))
        };
        let (a, a_mem) = take(&mut pool, 20 << 10, true, 0, 1).unwrap();
        let (b, b_mem) = take(&mut pool, 64 << 10, false, 0, 2).unwrap();
        assert_ne!(a.block(), b.block(), "a wide piece beside a small one");
        assert_eq!((a_mem, b_mem), (1, 2));
        let (c, _) = take(&mut pool, 20 << 10, true, 0, 3).unwrap();
        assert_eq!(c.block(), a.block(), "small pieces share their block");
        let (d, _) = take(&mut pool, 128 << 10, false, 0, 4).unwrap();
        assert_eq!(d.block(), b.block(), "wide pieces share theirs");
        pool.give(a, 0);
        pool.give(c, 0);
        pool.reclaim(REST + 1, 8, true);
        let (e, _) = take(&mut pool, 64 << 10, false, REST + 1, 5).unwrap();
        assert_eq!(e.block(), a.block(), "the emptied block takes a wide piece");
        let (f, _) = take(&mut pool, 20 << 10, true, REST + 1, 6).unwrap();
        assert!(
            f.block() != a.block() && f.block() != b.block(),
            "and is wide now"
        );
    }

    /// With [`Pool::fullest`] a piece goes to the block of its kind that keeps
    /// the most, not the first with room: neither to a sparse block nor to an
    /// empty one before it, nor to a fuller block of the other kind; a block
    /// being emptied only when no other has room.
    #[test]
    fn the_fullest_block_of_its_kind_with_room_first() {
        const MB: u64 = 1 << 20;
        /// A block holding `held` bytes, of small pieces or wide ones.
        fn block(pool: &mut Pool<u32>, held: u64, small: bool) -> usize {
            let i = pool.add(0, 0, small);
            let b = pool.blocks[i].as_mut().unwrap();
            if held > 0 {
                b.free.take(held, 64 << 10).unwrap();
            }
            b.out = held;
            i
        }
        let take = |pool: &mut Pool<u32>, small: bool| {
            let (len, align) = if small { (8 << 10, 4096) } else { (64 << 10, 64 << 10) };
            let mut dropped = Vec::new();
            pool.take_piece(len, align, small, 0, Ripe::ALL, false, &mut dropped, || None)
                .map(|(piece, _, _)| piece.block())
        };
        for fullest in [false, true] {
            let mut pool: Pool<u32> = Pool::new(8);
            pool.fullest = fullest;
            let empty = block(&mut pool, 0, false);
            block(&mut pool, MB, false);
            let full = block(&mut pool, 40 * MB, false);
            let sparse_small = block(&mut pool, MB, true);
            let small = block(&mut pool, 60 * MB, true);
            // By index the empty block first; the fullest of the kind else.
            assert_eq!(take(&mut pool, false), Some(if fullest { full } else { empty }));
            // The empty block holds a wide piece now (by index).
            let want = if fullest { small } else { sparse_small };
            assert_eq!(take(&mut pool, true), Some(want));
        }
        // A block being emptied takes nothing while the others have room.
        let mut pool: Pool<u32> = Pool::new(8);
        pool.fullest = true;
        let draining = block(&mut pool, 50 * MB, false);
        pool.blocks[draining].as_mut().unwrap().draining = true;
        let other = block(&mut pool, MB, false);
        assert_eq!(take(&mut pool, false), Some(other));
        // Pieces whose textures are leaving count as gone.
        let mut pool: Pool<u32> = Pool::new(8);
        pool.fullest = true;
        let going = block(&mut pool, 50 * MB, false);
        pool.blocks[going].as_mut().unwrap().leaving = 48 * MB;
        let keeping = block(&mut pool, 10 * MB, false);
        assert_eq!(take(&mut pool, false), Some(keeping));
    }

    #[test]
    fn a_failed_block_is_not_retried_for_each_small_upload() {
        let mut pool: Pool<u32> = Pool::new(2);
        let calls = std::cell::Cell::new(0);
        let refuse = || {
            calls.set(calls.get() + 1);
            None
        };
        for size in [704008, 179720, 179720, 24080, 48648, 524288, 89616, 351760] {
            assert!(pool.take(size, 512, 12, refuse).is_none());
        }
        assert_eq!(calls.get(), 1);
        assert!(pool.take(24080, 512, 1012, || Some(1)).is_some());
    }

    #[test]
    fn ranges_are_cut_aligned_and_join_again() {
        let mut r = Ranges::new(1024);
        assert_eq!(r.take(100, 64), Some(0));
        assert_eq!(r.take(100, 64), Some(128));
        assert_eq!(r.take(28, 4), Some(100));
        assert_eq!(r.take(2000, 4), None);
        r.give(128, 100);
        r.give(0, 100);
        assert!(!r.whole(1024));
        r.give(100, 28);
        assert!(r.whole(1024));
    }

    /// A small piece takes the tightest hole, not the lowest range that fits:
    /// the big ranges stay whole for big pieces (foxhound b90bb90's test).
    #[test]
    fn a_small_piece_takes_the_tightest_hole() {
        let mut r = Ranges::new(4096);
        assert_eq!(r.take(2048, 1), Some(0));
        assert_eq!(r.take(256, 1), Some(2048));
        assert_eq!(r.take(1536, 1), Some(2304));
        r.give(0, 2048);
        // Free: the big [0, 2048) and the exact hole [3840, 4096).
        assert_eq!(r.take(256, 1), Some(3840));
        assert_eq!(r.take(2048, 1), Some(0));
        // A tie goes to the lowest.
        let mut t = Ranges::new(1024);
        for _ in 0..3 {
            t.take(256, 1);
        }
        t.give(0, 256);
        t.give(512, 256);
        assert_eq!(t.take(128, 1), Some(0));
        // Free now: the hole [128, 256) and [512, 1024). Aligned to 256 the
        // hole has no place for 128 bytes; the big range does.
        assert_eq!(t.take(128, 256), Some(512));
    }

    /// Pieces resting are not room until they have rested.
    #[test]
    fn resting_pieces_are_counted_until_they_have_rested() {
        let mut pool: Pool<u32> = Pool::new(SPARE);
        let (p, _, _) = pool.take(BLOCK / 4, 1, 0, || Some(1)).unwrap();
        assert_eq!(pool.resting_bytes, 0);
        pool.give(p, 0);
        assert_eq!(pool.resting_bytes, BLOCK / 4);
        pool.reclaim(REST - 1, SPARE, false);
        assert_eq!(pool.resting_bytes, BLOCK / 4);
        pool.reclaim(REST, SPARE, false);
        assert_eq!(pool.resting_bytes, 0);
    }

    #[test]
    fn pieces_never_overlap_and_rest_before_they_are_used_again() {
        let mut pool: Pool<u32> = Pool::new(SPARE);
        let made = std::cell::Cell::new(0);
        let make = || {
            made.set(made.get() + 1);
            Some(made.get())
        };
        let mut taken: Vec<Piece> = Vec::new();
        for i in 0..500u64 {
            let (p, _, again) = pool.take(65536 * (1 + i % 7), 65536, 0, make).unwrap();
            assert!(!again);
            assert!(taken.iter().all(|q| q.block != p.block
                || p.start + p.len <= q.start
                || q.start + q.len <= p.start));
            taken.push(p);
        }
        let blocks = pool.blocks();
        assert!(blocks >= 2);
        // Given back at 10: not used again before 10 + REST.
        let first = taken[0];
        pool.give(first, 10);
        let (p, _, _) = pool.take(first.len, 65536, 10 + REST - 1, make).unwrap();
        assert_ne!((p.block, p.start), (first.block, first.start));
        let (q, _, again) = pool.take(first.len, 65536, 10 + REST, make).unwrap();
        assert_eq!((q.block, q.start, again), (first.block, first.start, true));
        // Everything back: the empty blocks past the spare ones go.
        for p in taken.drain(1..).chain([p, q]) {
            pool.give(p, 20);
        }
        pool.rested(20 + REST);
        assert_eq!(pool.blocks(), blocks.min(SPARE));
        // Too big for a block, and a block that cannot be made.
        assert!(pool.take(BLOCK, 65536, 30, make).is_none());
        let mut none: Pool<u32> = Pool::new(SPARE);
        assert!(none.take(65536, 65536, 0, || None).is_none());
    }

    /// A texture placed in a heap holds no reference to it that its count
    /// shows (this host, 2026-11-25: 1 before placing, 1 with the texture):
    /// the pool must not count on one, and does not (a block goes only with
    /// every piece back and rested, [`Pool::rested`]). Said here, and the
    /// count is the same again once the texture went.
    #[test]
    fn a_placed_texture_holds_its_heap() {
        let Some(host) = crate::host::host() else {
            return;
        };
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: 1 << 20,
            Properties: D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            },
            Alignment: 0,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        unsafe { host.device.CreateHeap(&desc, &mut heap) }.unwrap();
        let heap = heap.unwrap();
        let before = crate::host::references(&heap);
        let texture_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 256,
            Height: 256,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: a live heap, a valid description.
        unsafe {
            host.device.CreatePlacedResource(
                &heap,
                0,
                &texture_desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut made,
            )
        }
        .unwrap();
        let made = made.unwrap();
        let held = crate::host::references(&heap);
        println!("heap references: {before} before placing, {held} with a texture in it");
        assert!(held >= before);
        drop(made);
        assert_eq!(crate::host::references(&heap), before);
    }
}
