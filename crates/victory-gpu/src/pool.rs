//! Host memory for the textures the title fills, and for their staging
//! buffers, cut from blocks made once.
//!
//! Each such texture had an allocation of its own and its staging buffer
//! another. On an RX 7900 XTX an allocation takes about 310 microseconds
//! whatever its size, on one thread (`texture::allocation_costs`), and a
//! texture cut from a block 6: the pass that makes the textures shaders
//! pick by index (`draw.rs` `heap_textures`) got through 350-500 of the
//! 24,000 queued when the world loads in each of its 250 ms turns, some
//! forty seconds of a world without its textures.
//! `VICTORY_TEXTURE_POOL=0` makes every one an allocation of its own again.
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
use crate::rd_residency::{Phase, Site, refusal, timed};

/// Bytes of a block; pieces of more than half of one are not pooled (with
/// blocks made ahead, [`ahead`]: of more than one).
const BLOCK: u64 = 64 << 20;
/// Blocks with nothing in them that are kept.
const SPARE: usize = 2;
/// The legacy spare limit while the card has room.
const SPARE_KEPT: usize = 64;
const SPARE_BOUNDED_MAX: usize = 8;
/// The same of blocks of staging buffers, which are the PC's memory: run
/// crash-1 held 5.2 GB of them.
const STAGING_KEPT: usize = 8;
/// How many are kept now.
static SPARES: AtomicUsize = AtomicUsize::new(SPARE);

/// Sets how many empty blocks stay, by the card's memory (budget and use):
/// A small share of the budget below 85%, and no empty GPU blocks at the budget.
/// `VICTORY_POOL_IDLE_BUDGET=0` restores the previous retention limits.
/// Asked once a second.
pub(crate) fn room(memory: Option<[u64; 4]>) {
    let pressure = crate::residency::pressured();
    let bounded = crate::toggled!("VICTORY_POOL_IDLE_BUDGET");
    let limit = spares(memory, crate::host::keep_freed() && !pressure, bounded);
    if bounded && (limit == 0 || pressure) {
        crate::tiles::trim_idle_heaps();
    }
    SPARES.store(limit, Ordering::Relaxed);
    let tick = now();
    // A full pool can become idle while another subsystem needs the VRAM.
    // A busy allocator observes the new limit on its next allocation or tick.
    if let Ok(mut pool) = TEXTURES.try_lock() {
        pool.pack = crate::residency::rd_enabled() && packing_pressure(memory, pressure);
        pool.reclaim(tick, limit, true);
    }
    if let Ok(mut pool) = STAGING.try_lock() {
        let staging_limit = if crate::residency::critical_commit() {
            0
        } else if pressure {
            1
        } else if bounded {
            limit.min(STAGING_KEPT)
        } else {
            limit
        };
        pool.reclaim(tick, staging_limit, true);
    }
}

fn packing_pressure(memory: Option<[u64; 4]>, host_pressure: bool) -> bool {
    host_pressure
        || memory.is_some_and(|[budget, used, ..]| {
            budget != 0 && u128::from(used) * 100 >= u128::from(budget) * 85
        })
}

fn spares(memory: Option<[u64; 4]>, keep: bool, bounded: bool) -> usize {
    match memory {
        Some([budget, used, ..]) if bounded && budget != 0 && used >= budget => 0,
        Some([budget, used, ..]) if keep && bounded && u128::from(used) * 100 < u128::from(budget) * 85 =>
            ((budget / (20 * BLOCK)) as usize).clamp(SPARE, SPARE_BOUNDED_MAX),
        Some([budget, used, ..]) if keep && u128::from(used) * 100 < u128::from(budget) * 85 => SPARE_KEPT,
        _ => SPARE,
    }
}

/// Milliseconds until a piece given back is used again. (It was three
/// frames, a tenth of a second while the title shows a loading screen at 30
/// a second, with up to 18 submissions in the air.)
const REST: u64 = 2500;

fn now() -> u64 {
    crate::host::now_ms()
}

pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TEXTURE_POOL").is_none_or(|v| v != "0"))
}

/// How many blocks of textures are made ahead, so that one has been there
/// for a while when its first piece is taken (`VICTORY_RIPE_BLOCKS`, 12;
/// 0: none, and new blocks are used at once, as before).
///
/// A page fault of lists already on the card, in a texture made the same
/// tenth of a second as the first piece of a block made for it, lost the
/// device in runs n08 and n11 (2026-11-25): the title gives a slot that
/// those lists read by index a new texture. Why the card does not have the
/// new block's addresses yet is not known (n11 waited for `MakeResident`;
/// `indirect::tests::new_blocks_under_readers` never loses it). A block that
/// every submission begun before its making has left behind ([`Ripe`]) has
/// no such lists: pieces are cut from those first.
fn ahead() -> usize {
    static AHEAD: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *AHEAD.get_or_init(|| std::env::var("VICTORY_RIPE_BLOCKS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(12))
}

/// Submissions begun and finished ([`crate::host::submissions`]), and how
/// many blocks to make ahead (0: every block is ripe at once).
#[derive(Clone, Copy)]
struct Ripe {
    started: u64,
    finished: u64,
    ahead: usize,
}

impl Ripe {
    const ALL: Ripe = Ripe { started: 0, finished: 0, ahead: 0 };

    fn accepts_size(self, len: u64) -> bool {
        len != 0 && len <= if self.ahead > 0 { BLOCK } else { BLOCK / 2 }
    }

    fn now() -> Ripe {
        let (started, finished) = crate::host::submissions();
        // Not more than are kept ([`room`]): they would go and be made again.
        Ripe { started, finished, ahead: ahead().min(SPARES.load(Ordering::Relaxed)) }
    }

    fn is<B>(self, block: &Block<B>) -> bool {
        self.ahead == 0 || block.made <= self.finished
    }
}

/// Pieces cut from blocks that were not ripe, for want of a ripe one.
static UNRIPE: AtomicU64 = AtomicU64::new(0);

/// The free ranges of a block: start and length, never two that touch.
struct Ranges(BTreeMap<u64, u64>, u64);

impl Ranges {
    fn new(size: u64) -> Ranges {
        Ranges(BTreeMap::from([(0, size)]), size)
    }

    /// The lowest place for `len` bytes at a multiple of `align`.
    fn fit(&self, len: u64, align: u64) -> Option<(u64, u64, u64)> {
        self.0.iter().find_map(|(&start, &size)| {
            let at = start.next_multiple_of(align);
            (at + len <= start + size).then_some((start, size, at))
        })
    }

    fn tight_fit(&self, len: u64, align: u64) -> Option<(u64, u64, u64)> {
        let mut best: Option<(u64, u64, u64)> = None;
        for (&start, &size) in &self.0 {
            let at = start.next_multiple_of(align);
            if at + len > start + size {
                continue;
            }
            if size == len {
                return Some((start, size, at));
            }
            if best.is_none_or(|(_, smallest, _)| size < smallest) {
                best = Some((start, size, at));
            }
        }
        best
    }

    fn take(&mut self, len: u64, align: u64) -> Option<u64> {
        self.take_matching(len, align, false)
    }

    fn take_matching(&mut self, len: u64, align: u64, tight: bool) -> Option<u64> {
        let (start, size, at) = if tight { self.tight_fit(len, align) } else { self.fit(len, align) }?;
        self.0.remove(&start);
        if at > start {
            self.0.insert(start, at - start);
        }
        if at + len < start + size {
            self.0.insert(at + len, start + size - at - len);
        }
        self.1 -= len;
        Some(at)
    }

    fn give(&mut self, mut start: u64, mut len: u64) {
        self.1 += len;
        if let Some((&before, &size)) = self.0.range(..start).next_back()
            && before + size == start
        {
            self.0.remove(&before);
            (start, len) = (before, len + size);
        }
        if let Some(size) = self.0.remove(&(start + len)) {
            len += size;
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
}

struct Pool<B> {
    /// `None`: a block let go, its place to be used again.
    blocks: Vec<Option<Block<B>>>,
    /// Pieces given back, and when each may be used again.
    resting: VecDeque<(u64, Piece)>,
    /// The empty blocks it was last told to keep, and the most it keeps.
    spare: usize,
    most: usize,
    retry_growth_at: u64,
    growing: bool,
    /// Active only in the texture pool, as sampled by the existing sweep.
    pack: bool,
    site: Site,
}

impl<B: Clone> Pool<B> {
    const fn new(most: usize) -> Pool<B> {
        Pool {
            blocks: Vec::new(), resting: VecDeque::new(), spare: 0, most,
            retry_growth_at: 0, growing: false, pack: false, site: Site::TextureHeap,
        }
    }

    /// First fit is always a candidate. Looking ahead a few blocks bounds
    /// the extra CPU work during submission. Prefer a fuller ripe heap so
    /// the emptier heaps can coalesce and eventually be reclaimed.
    /// Inspired by fxceless, victory-fork 2eade68cade9b2f8cd2511cc97328e83f58508c3.
    fn take_existing(&mut self, len: u64, align: u64, ripe: Ripe) -> Option<(usize, u64)> {
        let tight = matches!(self.site, Site::TextureHeap) && tight_texture_fit();
        if !self.pack {
            return self.blocks.iter_mut().enumerate().find_map(|(i, block)| {
                let block = block.as_mut().filter(|b| ripe.is(b))?;
                Some((i, block.free.take_matching(len, align, tight)?))
            });
        }
        const LOOKAHEAD: usize = 8;
        let mut blocks = self.blocks.iter().enumerate();
        let (mut selected, mut free) = blocks.find_map(|(i, block)| {
            let block = block.as_ref().filter(|b| ripe.is(b))?;
            block.free.fit(len, align)?;
            Some((i, block.free.1))
        })?;
        let first_fit = selected;
        for (i, block) in blocks.take(LOOKAHEAD) {
            if let Some(block) = block
                && block.free.1 < free
                && block.free.1 >= len
                && ripe.is(block)
                && block.free.fit(len, align).is_some()
            {
                (selected, free) = (i, block.free.1);
            }
        }
        let start = self.blocks[selected].as_mut()?.free.take_matching(len, align, tight)?;
        if selected != first_fit {
            PACK_REDIRECTS.fetch_add(1, Ordering::Relaxed);
        }
        Some((selected, start))
    }

    /// A piece of `len` bytes and the memory it lies in, and whether that
    /// part was ever used before; `make` makes a block when none has room.
    #[cfg(test)]
    fn take(&mut self, len: u64, align: u64, now: u64, make: impl FnMut() -> Option<B>) -> Option<(Piece, B, bool)> {
        self.take_ripe(len, align, now, Ripe::ALL, make)
    }

    /// The same from a block that is ripe, if one has room; `make` makes one
    /// ahead too, when few are empty.
    fn take_ripe(
        &mut self,
        len: u64,
        align: u64,
        now: u64,
        ripe: Ripe,
        mut make: impl FnMut() -> Option<B>,
    ) -> Option<(Piece, B, bool)> {
        // With blocks made ahead, what would be an allocation of its own (and
        // new when the card first reads it) lies in one of those too.
        if !ripe.accepts_size(len) {
            return None;
        }
        self.rested(now);
        let mut found = self.take_existing(len, align, ripe);
        if found.is_none() && ripe.ahead > 0 {
            // The one that has been there the longest.
            let mut unripe: Vec<(u64, usize)> =
                self.blocks.iter().enumerate().filter_map(|(i, b)| Some((b.as_ref()?.made, i))).collect();
            unripe.sort_unstable();
            found = unripe.into_iter().find_map(|(_, i)| Some((i, self.blocks[i].as_mut()?.free.take(len, align)?)));
        }
        // A failed 64 MiB block must not trigger another driver call for each
        // small texture. Existing free ranges remain usable during backoff.
        let (i, start) = match found {
            Some(found) => found,
            None => {
                let memory = self.grow(now, &mut make)?;
                let i = self.add(memory, ripe.started);
                (i, self.blocks[i].as_mut()?.free.take(len, align)?)
            }
        };
        if ripe.ahead > 0 {
            if !ripe.is(self.blocks[i].as_ref()?) {
                let n = UNRIPE.fetch_add(1, Ordering::Relaxed) + 1;
                if n.is_power_of_two() {
                    tracing::info!("textures cut from blocks made while lists ran that still run: {n}");
                }
            }
            let empty = self.blocks.iter().flatten().filter(|b| b.free.whole(BLOCK)).count();
            if empty < ripe.ahead
                && let Some(memory) = self.grow(now, &mut make)
            {
                self.add(memory, ripe.started);
            }
        }
        self.claim(i, start, len)
    }

    fn claim(&mut self, i: usize, start: u64, len: u64) -> Option<(Piece, B, bool)> {
        let block = self.blocks[i].as_mut()?;
        let again = start < block.used_to;
        block.used_to = block.used_to.max(start + len);
        Some((Piece { block: i, start, len }, block.memory.clone(), again))
    }

    fn grow(&mut self, now: u64, make: &mut impl FnMut() -> Option<B>) -> Option<B> {
        if now < self.retry_growth_at {
            refusal(self.site, Phase::PoolGrowthBackoff);
            return None;
        }
        let block = make();
        if block.is_none() {
            self.retry_growth_at = now.saturating_add(500);
        }
        block
    }

    fn add(&mut self, memory: B, made: u64) -> usize {
        let i = match self.blocks.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                self.blocks.push(None);
                self.blocks.len() - 1
            }
        };
        self.blocks[i] = Some(Block { memory, free: Ranges::new(BLOCK), used_to: 0, made, since: crate::host::now_ms() });
        i
    }

    fn give(&mut self, piece: Piece, now: u64) {
        self.resting.push_back((now + REST, piece));
    }

    /// Makes the pieces that rested long enough free, and lets go of empty
    /// blocks past [`SPARE`].
    fn rested(&mut self, now: u64) {
        self.reclaim(now, SPARES.load(Ordering::Relaxed), false);
    }

    fn reclaim(&mut self, now: u64, limit: usize, sweep: bool) {
        let mut any = false;
        while let Some(&(ready, piece)) = self.resting.front()
            && ready <= now
        {
            self.resting.pop_front();
            if let Some(block) = self.blocks[piece.block].as_mut() {
                block.free.give(piece.start, piece.len);
                any |= block.free.whole(BLOCK);
            }
        }
        // (Without a piece given back too, once there is less room.)
        let most = limit.min(self.most);
        let previous = std::mem::replace(&mut self.spare, most);
        if sweep || any || most < previous {
            let mut spare = 0;
            for block in &mut self.blocks {
                if block.as_ref().is_some_and(|b| b.free.whole(BLOCK)) {
                    spare += 1;
                    if spare > most {
                        *block = None;
                    }
                }
            }
        }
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

static TEXTURES: Mutex<Pool<ID3D12Heap>> = Mutex::new(Pool::new(SPARE_KEPT));
static TEXTURE_GROWTH: std::sync::Condvar = std::sync::Condvar::new();
static STAGING_GROWTH: std::sync::Condvar = std::sync::Condvar::new();
static STAGING: Mutex<Pool<Upload>> = Mutex::new({
    let mut pool = Pool::new(STAGING_KEPT);
    pool.site = Site::Staging;
    pool
});

fn lock<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Allocate on demand outside the pool mutex. Only callers that need a
/// new block wait for a grower. Existing ranges stay available during
/// CreateHeap, residency waits and mapping.
fn take_pool<B: Clone>(
    pool_ref: &'static Mutex<Pool<B>>,
    growth: &std::sync::Condvar,
    len: u64,
    align: u64,
    ripe: Ripe,
    mut make: impl FnMut() -> Option<B>,
) -> Option<(Piece, B, bool)> {
    let mut pool = lock(pool_ref);
    if ripe.ahead != 0 {
        return pool.take_ripe(len, align, now(), ripe, make);
    }
    if !ripe.accepts_size(len) {
        return None;
    }
    loop {
        let tick = now();
        pool.rested(tick);
        if let Some((block, start)) = pool.take_existing(len, align, ripe) {
            return pool.claim(block, start, len);
        }
        if !pool.growing {
            if tick < pool.retry_growth_at {
                refusal(pool.site, Phase::PoolGrowthBackoff);
                return None;
            }
            pool.growing = true;
            break;
        }
        pool = growth.wait(pool).unwrap_or_else(|e| e.into_inner());
    }
    drop(pool);
    let allocation = make();
    // See the block from the submissions that begin after it is resident.
    let submitted = crate::host::submissions().0;
    let mut pool = lock(pool_ref);
    pool.growing = false;
    growth.notify_all();
    let Some(allocation) = allocation else {
        pool.retry_growth_at = now().saturating_add(500);
        return None;
    };
    let block = pool.add(allocation, submitted);
    let start = pool.blocks[block].as_mut()?.free.take(len, align)?;
    pool.claim(block, start, len)
}

/// Bytes of the pieces textures hold now.
static HELD: AtomicU64 = AtomicU64::new(0);

fn tight_texture_fit() -> bool {
    static TIGHT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TIGHT.get_or_init(|| crate::switch::on("VICTORY_TEXTURE_TIGHT_FIT"))
}

/// Bytes of the texture blocks no texture holds: the card's memory in use
/// by us that new textures take first.
pub(crate) fn texture_room() -> u64 {
    let pool = lock(&TEXTURES);
    if tight_texture_fit() {
        // Only ranges the allocator can take now. A released piece is
        // excluded until it leaves the resting queue.
        pool.blocks.iter().flatten().map(|block| block.free.1).sum()
    } else {
        (pool.blocks() as u64 * BLOCK).saturating_sub(HELD.load(Ordering::Relaxed))
    }
}

/// Allocator state at one instant, excluding pieces that still rest.
#[derive(Default)]
pub(crate) struct PoolSnapshot {
    pub blocks: usize,
    pub free_bytes: u64,
    pub largest_free_bytes: u64,
    pub resting_bytes: u64,
    pub packing_active: bool,
}

fn snapshot<B>(pool: &Mutex<Pool<B>>) -> Option<PoolSnapshot> {
    let pool = pool.try_lock().ok()?;
    let mut result = PoolSnapshot {
        resting_bytes: pool.resting.iter().map(|(_, p)| p.len).sum(),
        packing_active: pool.pack,
        ..Default::default()
    };
    for block in pool.blocks.iter().flatten() {
        result.blocks += 1;
        result.free_bytes += block.free.1;
        if let Some(size) = block.free.0.values().copied().max() {
            result.largest_free_bytes = result.largest_free_bytes.max(size);
        }
    }
    Some(result)
}

pub(crate) fn snapshots() -> [Option<PoolSnapshot>; 2] {
    [snapshot(&TEXTURES), snapshot(&STAGING)]
}

static PACK_REDIRECTS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn take_packing_redirects() -> u64 {
    PACK_REDIRECTS.swap(0, Ordering::Relaxed)
}

/// For the memory line: blocks of textures and of staging buffers, in MiB.
#[cfg(feature = "diagnostics")]
pub(crate) fn memory() -> [u64; 2] {
    [lock(&TEXTURES).blocks() as u64 * (BLOCK >> 20), lock(&STAGING).blocks() as u64 * (BLOCK >> 20)]
}

/// Part of a block of mapped upload memory, back in the pool when dropped.
pub(crate) struct StagingPiece(Piece);

impl Drop for StagingPiece {
    fn drop(&mut self) {
        lock(&STAGING).give(self.0, now());
    }
}

/// `bytes` of upload memory, all zeros: the buffer it lies in, where in
/// that buffer, and its mapping. `None`: not pooled.
pub(crate) fn staging(host: &crate::host::Host, bytes: u64) -> Option<(StagingPiece, ID3D12Resource, u64, *mut u8)> {
    if !on() {
        return None;
    }
    // Copies from a buffer begin at multiples of 512.
    let bytes = bytes.next_multiple_of(512);
    let (piece, memory, again) = take_pool(&STAGING, &STAGING_GROWTH, bytes, 512, Ripe::ALL, || {
        // Only gate speculative bindless prefetch on staging-pool growth
        // headroom; table-bound textures and decoration bakes are sampled
        // immediately and would otherwise read uninitialized/reused VRAM.
        let speculative = crate::texture::PICKING.get().is_some() && !crate::texture::BAKING.get();
        if speculative && !crate::residency::allow_staging_growth(false) {
            return None;
        }
        let (buffer, data) = host.upload_buffer(BLOCK)?;
        crate::host::name(&buffer, || "staging of textures (a block)".into());
        Some(Upload(buffer, data))
    })?;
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
}

struct Methods([*const (); 3]);
// SAFETY: function addresses only.
unsafe impl Sync for Methods {}

static RECLAIM: Methods = Methods([query as *const (), add_ref as *const (), release as *const ()]);

unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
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
    unsafe { (*this.cast::<Reclaim>()).references.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: as above; the last reference frees the box it was made as.
    unsafe {
        let left = (*this.cast::<Reclaim>()).references.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            let gone = Box::from_raw(this.cast::<Reclaim>());
            HELD.fetch_sub(gone.piece.len, Ordering::Relaxed);
            lock(&TEXTURES).give(gone.piece, now());
        }
        left
    }
}

/// Whether the host's card is a discrete NVIDIA one ([`note_card`]): what
/// `VICTORY_POOL_SMALL=auto` follows.
static NVIDIA_CARD: AtomicBool = AtomicBool::new(false);

/// Notes the host's card for [`small_placement`] when the host is made, before
/// any texture is placed.
pub(crate) fn note_card(discrete_nvidia: bool) {
    NVIDIA_CARD.store(discrete_nvidia, Ordering::Relaxed);
}

/// What a value of `VICTORY_POOL_SMALL` asks for: `0` off, `auto` (or nothing)
/// by the card, anything else on.
fn small_wanted(set: &str, discrete_nvidia: bool) -> bool {
    match set.trim() {
        "0" => false,
        "" | "auto" => discrete_nvidia,
        _ => true,
    }
}

/// Whether textures of 64 KiB and less are placed at multiples of 4 KiB in
/// their block, where the host allows it (`VICTORY_POOL_SMALL=auto`: on with a
/// discrete NVIDIA card, else 64 KiB steps; `1` on any card; `0` off).
fn small_placement() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_POOL_SMALL") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let set = std::env::var("VICTORY_POOL_SMALL").unwrap_or_default();
        let set = match set.trim() {
            "" => "auto",
            v => v,
        };
        let on = small_wanted(set, NVIDIA_CARD.load(Ordering::Relaxed));
        tracing::info!(
            "small textures at 4 KiB steps: {} (VICTORY_POOL_SMALL={set})",
            if on { "on" } else { "off" }
        );
        on
    })
}

/// Diagnostics: whether the card reads a pooled texture inside the piece it
/// was placed in. A block's address is taken as the lowest of its textures'
/// descriptor bases less their pieces' starts (a texture's first level may
/// lie past its piece's start, never before it); a texture whose first level
/// the card would read from past its piece's end is said loudly. (Ported
/// from Belobug/VIctory-Belobug-AMD c278f0d.)
#[cfg(feature = "diagnostics")]
fn where_the_card_reads(heap: &ID3D12Heap, texture: &ID3D12Resource, piece: Piece) {
    static BLOCKS: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());
    static SAID: AtomicU64 = AtomicU64::new(0);
    let Some(base) = crate::book::address(texture) else { return };
    let Some(seen) = base.checked_sub(piece.start) else { return };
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
        unsafe { host.device.GetCopyableFootprints(&desc, 0, 1, 0, None, None, None, Some(&raw mut level)) };
    }
    if into + level > piece.len {
        let n = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 50 || n.is_power_of_two() {
            tracing::error!(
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
    RECENT.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().take_while(|r| r.1 >= since).any(|r| r.0 == raw)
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
    if !crate::descriptor::host::show_new_later() {
        return;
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
/// the submissions begun when each was made (with
/// `crate::descriptor::host::show_new_later` only). Ported from
/// Belobug/VIctory-Belobug-AMD 4cd2d13.
static UNSEEN: std::sync::LazyLock<Mutex<std::collections::HashMap<usize, u64>>> = std::sync::LazyLock::new(Default::default);
/// The newest of those numbers (nothing to look up once it has finished).
static NEWEST_BEGUN: AtomicU64 = AtomicU64::new(0);

/// Whether a texture was made in a block while a submission begun before
/// it may still run ([`begun_before`]).
fn any_unseen() -> bool {
    NEWEST_BEGUN.load(Ordering::Relaxed) > crate::host::submissions().1
}

/// The submissions begun when `texture` was made in a block, if one of
/// those may still be on the card: lists already sent then must not find it
/// in a slot they read by index (`crate::descriptor::host::show_new_later`).
/// Every device loss with the pool in the report of
/// Belobug/VIctory-Belobug-AMD (runs n08, n11, n15, steps-ab2, start-3 and a
/// user's play-1125-2107) was a page fault at the first byte of a texture
/// made that very millisecond, its title slot changed "at once" while lists
/// sent before it read that slot by index.
pub(crate) fn begun_before(texture: &ID3D12Resource) -> Option<u64> {
    if !any_unseen() {
        return None;
    }
    let finished = crate::host::submissions().1;
    let raw = texture.as_raw() as usize;
    let unseen = UNSEEN.lock().unwrap_or_else(|e| e.into_inner());
    unseen.get(&raw).copied().filter(|&begun| begun > finished)
}

/// The private data of a texture cut from a block ([`give_back_with`]).
const KEY: GUID = GUID::from_u128(0x6f0e2f0c_5a59_4b1e_9a3f_7f4d2c9be713);

/// Whether `texture` was cut from a block (a placed resource), not an
/// allocation of its own: only those may get an aliasing barrier.
pub(crate) fn pooled(texture: &ID3D12Resource) -> bool {
    let mut size = 0u32;
    // SAFETY: a size query of private data, nothing written but `size`.
    unsafe { texture.GetPrivateData(&KEY, &mut size, None) }.is_ok()
}

/// Makes `texture` give `piece` back when the last reference to it goes.
fn give_back_with(texture: &ID3D12Resource, piece: Piece) {
    let made = Box::into_raw(Box::new(Reclaim { methods: &RECLAIM.0, references: AtomicU32::new(1), piece }));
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

/// A texture of `desc` (no target, depth or unordered access) in a block;
/// `None`: not pooled, or the host refused.
///
/// # Safety
/// `desc` is a valid description.
pub(crate) unsafe fn texture(
    device: &ID3D12Device,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    if !on() {
        return None;
    }
    // Small textures lie at multiples of 4 KiB where the host allows it
    // (the top mip is 64 KiB at most) and [`small_placement`] says so: 64 KiB
    // each otherwise.
    // SAFETY: the caller's description.
    let mut d = unsafe { *desc };
    d.Alignment = if small_placement() { u64::from(D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT) } else { 0 };
    // SAFETY: plain queries.
    let mut info = unsafe { device.GetResourceAllocationInfo(0, &[d]) };
    if info.SizeInBytes == u64::MAX || info.Alignment != d.Alignment {
        d.Alignment = 0;
        info = unsafe { device.GetResourceAllocationInfo(0, &[d]) };
    }
    if info.SizeInBytes == u64::MAX {
        refusal(Site::PlacedTexture, Phase::InvalidAllocationInfo);
        return None;
    }
    let ripe = Ripe::now();
    if !ripe.accepts_size(info.SizeInBytes) {
        crate::rd_residency::route(Site::PlacedTexture, Phase::PoolSizeLimit);
        return None;
    }
    #[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
    let (piece, heap, again) = take_pool(&TEXTURES, &TEXTURE_GROWTH, info.SizeInBytes, info.Alignment.max(1), ripe, || {
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: BLOCK,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: 0,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES | crate::host::not_resident(),
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        match timed(Site::TextureHeap, Phase::Create, || unsafe { device.CreateHeap(&desc, &mut heap) }) {
            Err(e) => {
                crate::residency::allocation_error(&e);
                tracing::warn!(error = %e, "no block of texture memory");
            }
            Ok(()) if heap.is_none() => refusal(Site::TextureHeap, Phase::NoHandle),
            Ok(()) => {}
        }
        if let Some(h) = &heap
            && let Err(e) = crate::host::resident(device, h, Site::TextureHeap)
                .and_then(|()| crate::host::mapped(device, Site::TextureHeap))
        {
            tracing::warn!(error = %e, "a block of texture memory is not resident");
            return None;
        }
        heap
    })?;
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: the piece is no one else's; the heap lives while a piece of
    // it is taken.
    let result = timed(Site::PlacedTexture, Phase::Create, || unsafe {
        device.CreatePlacedResource(&heap, piece.start, &d, state, None, &mut made)
    });
    if result.is_ok() && made.is_none() {
        refusal(Site::PlacedTexture, Phase::NoHandle);
    }
    match (result, made) {
        (Ok(()), Some(made)) => {
            HELD.fetch_add(piece.len, Ordering::Relaxed);
            give_back_with(&made, piece);
            made_now(&made);
            #[cfg(feature = "diagnostics")]
            {
                crate::book::made(&made, || "a texture in a block".into());
                where_the_card_reads(&heap, &made, piece);
                crate::book::block(&heap, &made, piece.start, BLOCK);
                crate::book::note(made.as_raw() as usize, || {
                    let block = lock(&TEXTURES).blocks.get(piece.block).and_then(Option::as_ref).map(|b| (b.made, b.since));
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
    use super::*;

    #[test]
    fn pool_growth_releases_the_lock_and_preserves_existing_ranges() {
        static POOL: Mutex<Pool<u64>> = Mutex::new(Pool::new(2));
        let growth = std::sync::Condvar::new();
        let (old, _, _) = take_pool(&POOL, &growth, BLOCK / 2, 512, Ripe::ALL, || Some(10)).unwrap();
        let (busy, _, _) = take_pool(&POOL, &growth, BLOCK / 2, 512, Ripe::ALL, || unreachable!()).unwrap();
        let (new, value, _) = take_pool(&POOL, &growth, BLOCK / 2, 512, Ripe::ALL, || {
            let mut pool = POOL.try_lock().expect("growth must run outside the pool mutex");
            pool.give(old, 0);
            pool.rested(u64::MAX);
            drop(pool);
            let (existing, value, _) = take_pool(&POOL, &growth, BLOCK / 2, 512, Ripe::ALL, || unreachable!()).unwrap();
            assert_eq!((existing.block, existing.start, value), (old.block, old.start, 10));
            Some(20)
        }).unwrap();
        assert_ne!(new.block, busy.block);
        assert_eq!(value, 20);
    }

    #[test]
    fn pressure_packing_preserves_a_range_for_a_larger_request() {
        const MIB: u64 = 1 << 20;
        for pack in [false, true] {
            let mut pool = Pool::new(2);
            pool.pack = pack;
            let first = pool.add(0, 0);
            let second = pool.add(1, 0);
            assert_eq!(pool.blocks[first].as_mut().unwrap().free.take(24 * MIB, MIB), Some(0));
            assert_eq!(pool.blocks[second].as_mut().unwrap().free.take(48 * MIB, MIB), Some(0));
            let small = pool.take(16 * MIB, MIB, 0, || panic!("existing space")).unwrap().0;
            assert_eq!(small.block, if pack { second } else { first });
            let large = pool.take(32 * MIB, MIB, 0, || Some(2)).unwrap().0;
            assert_eq!(large.block, if pack { first } else { 2 });
            assert_eq!(pool.blocks(), if pack { 2 } else { 3 });
        }
    }

    #[test]
    fn packing_keeps_alignment_and_submission_eligibility() {
        let mut pool = Pool::new(2);
        pool.pack = true;
        let ready = pool.add(0, 4);
        let busy = pool.add(1, 6);
        pool.blocks[busy].as_mut().unwrap().free.take(BLOCK / 2, 1).unwrap();
        let ripe = Ripe { started: 6, finished: 5, ahead: 1 };
        assert_eq!(pool.take_existing(1024, 65536, ripe), Some((ready, 0)));
        pool.blocks[busy].as_mut().unwrap().free.take(BLOCK / 2 - 65535, 1).unwrap();
        assert_eq!(pool.take_existing(1024, 65536, Ripe::ALL), Some((ready, 65536)));
    }

    #[test]
    fn packing_uses_budget_or_host_pressure() {
        assert!(!packing_pressure(None, false));
        assert!(packing_pressure(None, true));
        assert!(!packing_pressure(Some([0, 800, 0, 0]), false));
        assert!(!packing_pressure(Some([1000, 849, 0, 0]), false));
        assert!(packing_pressure(Some([1000, 850, 0, 0]), false));
    }

    #[test]
    fn concurrent_owners_rest_before_reclaim_and_snapshot_excludes_them() {
        use std::sync::Barrier;

        let pool = Mutex::new(Pool::new(2));
        pool.lock().unwrap().pack = true;
        let barrier = Barrier::new(8);
        let pieces = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8).map(|_| scope.spawn(|| {
                let piece = pool.lock().unwrap().take(65536, 65536, 0, || Some(())).unwrap().0;
                barrier.wait();
                pool.lock().unwrap().give(piece, 0);
                piece
            })).collect();
            workers.into_iter().map(|w| w.join().unwrap()).collect::<Vec<_>>()
        });
        let distinct = pieces.iter().map(|p| (p.block, p.start)).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(distinct.len(), 8);
        let before = snapshot(&pool).unwrap();
        assert_eq!(before.resting_bytes, 8 * 65536);
        assert_eq!(before.free_bytes, BLOCK - before.resting_bytes);
        assert_eq!(before.largest_free_bytes, before.free_bytes);
        pool.lock().unwrap().reclaim(REST - 1, 0, true);
        assert_eq!(snapshot(&pool).unwrap().blocks, 1);
        pool.lock().unwrap().reclaim(REST, 0, true);
        assert_eq!(snapshot(&pool).unwrap().blocks, 0);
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

    #[test]
    fn tight_texture_fit_keeps_the_only_large_hole_available() {
        for tight in [false, true] {
            let mut ranges = Ranges::new(4096);
            assert_eq!(ranges.take(2048, 1), Some(0));
            assert_eq!(ranges.take(1792, 1), Some(2048));
            ranges.give(0, 2048);
            assert_eq!(ranges.take_matching(256, 256, tight), Some(if tight { 3840 } else { 0 }));
            assert_eq!(ranges.take_matching(2048, 256, tight), tight.then_some(0));
        }
    }

    #[test]
    fn pool_small_auto_follows_the_card_and_other_values_do_not() {
        let cases = [
            ("0", false, false),
            ("auto", true, false),
            ("", true, false),
            (" auto ", true, false),
            ("1", true, true),
            ("on", true, true),
        ];
        for (set, nvidia, other) in cases {
            assert_eq!(super::small_wanted(set, true), nvidia, "{set:?} with a discrete NVIDIA card");
            assert_eq!(super::small_wanted(set, false), other, "{set:?} with another card");
        }
    }

    #[test]
    fn empty_blocks_stay_while_the_card_has_room() {
        assert_eq!(spares(Some([100, 84, 0, 0]), true, false), SPARE_KEPT);
        assert_eq!(spares(Some([100, 85, 0, 0]), true, false), SPARE);
        assert_eq!(spares(Some([100, 10, 0, 0]), false, false), SPARE);
        assert_eq!(spares(None, true, true), SPARE);
        assert_eq!(spares(Some([100 * BLOCK, 84 * BLOCK, 0, 0]), true, true), 5);
        assert_eq!(spares(Some([200 * BLOCK, 50 * BLOCK, 0, 0]), true, true), SPARE_BOUNDED_MAX);
        assert_eq!(spares(Some([100 * BLOCK, 100 * BLOCK, 0, 0]), true, true), 0);
    }

    #[test]
    fn a_failed_block_is_not_retried_for_each_small_upload() {
        let mut pool: Pool<u32> = Pool::new(2);
        let calls = std::cell::Cell::new(0);
        let refuse = || { calls.set(calls.get() + 1); None };
        for size in [704008, 179720, 179720, 24080, 48648, 524288, 89616, 351760] {
            assert!(pool.take(size, 512, 12, refuse).is_none());
        }
        assert_eq!(calls.get(), 1);
        assert!(pool.take(24080, 512, 1012, || Some(1)).is_some());
    }

    #[test]
    fn budget_tick_reclaims_idle_blocks_without_reusing_live_or_resting_pieces() {
        let mut pool = Pool::new(STAGING_KEPT);
        let (held, _, _) = pool.take(BLOCK / 2, 1, 0, || Some(1)).unwrap();
        let (resting, _, _) = pool.take(BLOCK / 2, 1, 0, || Some(2)).unwrap();
        pool.give(resting, 0);
        for i in 0..12 {
            pool.add(i, 0);
        }
        pool.reclaim(0, SPARE_KEPT, true);
        assert_eq!(pool.blocks(), STAGING_KEPT + 1);
        pool.reclaim(REST - 1, SPARE, true);
        assert_eq!(pool.blocks(), SPARE + 1);
        assert_eq!(pool.resting.len(), 1);
        pool.reclaim(REST, 0, true);
        assert_eq!(pool.blocks(), 1);
        assert!(pool.resting.is_empty());
        pool.give(held, REST);
        pool.reclaim(2 * REST, 0, true);
        assert_eq!(pool.blocks(), 0);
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
            assert!(taken.iter().all(|q| q.block != p.block || p.start + p.len <= q.start || q.start + q.len <= p.start));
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

    #[test]
    fn pieces_come_from_blocks_older_than_the_lists_that_run() {
        let mut pool: Pool<u64> = Pool::new(SPARE_KEPT);
        let made = std::cell::Cell::new(0);
        let make = || {
            made.set(made.get() + 1);
            Some(made.get())
        };
        let at = |started, finished| Ripe { started, finished, ahead: 2 };
        let take = |pool: &mut Pool<u64>, ripe| pool.take_ripe(BLOCK / 2, 65536, 0, ripe, make).unwrap().1;
        // Nothing runs: at once, and two are made ahead, one a time.
        assert_eq!(take(&mut pool, at(0, 0)), 1);
        assert_eq!(made.get(), 2);
        assert_eq!(take(&mut pool, at(0, 0)), 1);
        assert_eq!(made.get(), 3);
        // 4 is made while submission 5 runs.
        assert_eq!(take(&mut pool, at(5, 4)), 2);
        assert_eq!(made.get(), 4);
        assert_eq!(take(&mut pool, at(5, 4)), 2);
        assert_eq!(take(&mut pool, at(6, 4)), 3);
        assert_eq!(take(&mut pool, at(6, 4)), 3);
        // None is ripe: the oldest; it is ripe once 5 has finished.
        assert_eq!(take(&mut pool, at(7, 4)), 4);
        assert_eq!(take(&mut pool, at(7, 5)), 4);
        // A whole block's worth too.
        assert_eq!(pool.take_ripe(BLOCK, 65536, 0, at(8, 7), make).unwrap().1, 5);
        // Off: the first with room, whatever its age, none ahead.
        let n = made.get();
        assert_eq!(pool.take(BLOCK / 2, 65536, 0, make).unwrap().1, 6);
        assert_eq!(made.get(), n);
        assert!(pool.take(BLOCK, 65536, 0, make).is_none());
    }

    /// A pooled texture's piece comes back when its last reference goes, not
    /// before; its staging piece begins as zeros.
    #[test]
    fn a_texture_gives_its_piece_back_when_it_goes() {
        let Some(host) = crate::host::host() else { return };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 256,
            Height: 256,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        // SAFETY: a valid description.
        let Some(t) = (unsafe { texture(&host.device, &desc, D3D12_RESOURCE_STATE_COMMON) }) else { return };
        assert_eq!(crate::host::references(&t), 1, "what the texture holds is no reference to it");
        assert!(pooled(&t) && crate::host::in_card_heap(&t), "cut from a block: may get an aliasing barrier");
        // An allocation of its own in the card's memory may not (the runtime
        // refuses the barrier: run exp1-vram).
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut own: Option<ID3D12Resource> = None;
        // SAFETY: plain creation.
        unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut own) }.unwrap();
        let own = own.unwrap();
        assert!(!pooled(&own) && !crate::host::in_card_heap(&own), "an allocation of its own");
        let resting = || lock(&TEXTURES).resting.len();
        let before = resting();
        let other = t.clone();
        drop(t);
        assert_eq!(resting(), before);
        drop(other);
        assert_eq!(resting(), before + 1);
        // SAFETY: the piece's mapping, 4096 bytes of it ours.
        unsafe {
            let (piece, _, at, data) = staging(host, 4096).unwrap();
            assert!(at.is_multiple_of(512));
            std::ptr::write_bytes(data, 0xAB, 4096);
            drop(piece);
            lock(&STAGING).rested(u64::MAX);
            let (_piece, _, _, data) = staging(host, 4096).unwrap();
            assert!((0..4096).all(|i| *data.add(i) == 0));
            // SAFETY: plain query.
            assert!(host.device.GetDeviceRemovedReason().is_ok());
        }
    }
}
