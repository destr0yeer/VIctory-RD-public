//! Textures shaders write that the title's own code then reads on the CPU.
//! On the console the CPU and the GPU share memory, so what a compute pass
//! stores into a texture is in title memory for the CPU to read. Here it stays
//! in the texture's host copy. The title's ocean is one: its wave passes write
//! a 256x256 height map (R32_FLOAT) and a displacement map (R32G32_FLOAT), and
//! its CPU code samples both, which is what boats float on; it read memory
//! nothing had written (run rw1, `VICTORY_READ_WATCH=1`: about 30 places in
//! the title read those two kinds), and boats sank.
//!
//! For textures of the kinds in `VICTORY_TEXTURE_BACK` (comma-separated
//! `<width>x<height>f<format>`; unset or `1`: the four water formats found by
//! the upstream trace; `0`: none), a list in which shaders write one copies it
//! into a read-back buffer of ours when it closes, and once the list has run
//! the texels are tiled into the texture's title memory in the console's
//! layout, as the console's GPU would have left them.
//!
//! shortcut: by kind, not by texture: textures of those kinds the title never
//! reads are copied back too (about a megabyte per such list). The copy shows
//! what the list's last write left; a title read in between sees the frame
//! before, as it would before the console's GPU has run.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;

use crate::object::This;

static READBACK_POOL: crate::host::BufferPool = crate::host::BufferPool::new();

pub(crate) fn trim_idle() -> u64 {
    READBACK_POOL.trim()
}

fn take_readback(pool: &crate::host::BufferPool, host: &crate::host::Host, bytes: u64) -> Option<crate::host::MappedBuffer> {
    pool.take(bytes, false, |size| {
        let buffer = host.read_back_buffer(size)?;
        let mut data = std::ptr::null_mut();
        // SAFETY: the mapping belongs to this readback buffer and stays live with it.
        unsafe { buffer.Map(0, None, Some(&mut data)) }.ok()?;
        Some((buffer, data.cast()))
    })
}

/// The kinds copied back: (width, height, format).
fn kinds() -> &'static [(u64, u32, u32)] {
    static KINDS: OnceLock<Vec<(u64, u32, u32)>> = OnceLock::new();
    KINDS.get_or_init(|| {
        const DEFAULT: &str = "256x256f41,256x256f16,64x64f16,128x128f36";
        let list = match std::env::var("VICTORY_TEXTURE_BACK").as_deref() {
            Ok("1") | Err(_) => DEFAULT.to_owned(),
            Ok(spec) => spec.to_owned(),
        };
        let kinds: Vec<(u64, u32, u32)> = list
            .split(',')
            .filter_map(|k| {
                let (size, format) = k.trim().split_once('f')?;
                let (w, h) = size.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?, format.parse().ok()?))
            })
            .collect();
        if !kinds.is_empty() {
            tracing::info!(?kinds, "textures of these kinds that shaders write are copied back into title memory (VICTORY_TEXTURE_BACK)");
        }
        kinds
    })
}

/// Whether title texture `resource` is of a kind copied back.
pub(crate) fn wanted(resource: This) -> bool {
    let kinds = kinds();
    !kinds.is_empty()
        && crate::resource::texture_kind(resource).is_some_and(|k| kinds.contains(&k))
}

/// An outstanding write to a specific allocation. Mapping and resource
/// changes invalidate only the writes that could touch the replaced memory.
struct Ticket {
    owner: usize,
    at: usize,
    end: usize,
    valid: AtomicBool,
    snapshot: Mutex<Option<Snapshot>>,
}

struct Snapshot {
    order: u64,
    bytes: Vec<u8>,
}

static TICKETS: Mutex<Vec<Weak<Ticket>>> = Mutex::new(Vec::new());
static TRACKING: AtomicBool = AtomicBool::new(false);
static NEXT_PUBLICATION: AtomicU64 = AtomicU64::new(1);

pub(crate) fn tracked() -> bool {
    TRACKING.load(Ordering::Acquire)
}

fn track(owner: usize, at: usize, end: usize) -> Arc<Ticket> {
    let ticket = Arc::new(Ticket {
        owner, at, end, valid: AtomicBool::new(true), snapshot: Mutex::new(None),
    });
    let mut tickets = TICKETS.lock().unwrap_or_else(|e| e.into_inner());
    tickets.retain(|weak| weak.strong_count() != 0);
    tickets.push(Arc::downgrade(&ticket));
    TRACKING.store(true, Ordering::Release);
    ticket
}

fn invalidate(matches: impl Fn(&Ticket) -> bool) {
    if !tracked() {
        return;
    }
    TICKETS.lock().unwrap_or_else(|e| e.into_inner()).retain(|weak| {
        let Some(ticket) = weak.upgrade() else { return false };
        if matches(&ticket) {
            ticket.valid.store(false, Ordering::Release);
        }
        true
    });
}

pub(crate) fn released(owner: usize) {
    invalidate(|ticket| ticket.owner == owner);
}

pub(crate) fn replaced(at: usize) {
    invalidate(|ticket| ticket.at == at);
}

pub(crate) fn remapped(at: usize, len: usize) {
    let end = at.saturating_add(len);
    invalidate(|ticket| at < ticket.end && ticket.at < end);
}

pub(crate) struct Target {
    pub(crate) copy: Arc<crate::resource::HostTexture>,
    layout: victory_formats::texture::Layout,
    ticket: Arc<Ticket>,
}

impl Target {
    pub(crate) fn new(resource: This) -> Option<Self> {
        // Keep the host copy independently of the title's resource lifetime.
        let copy = crate::resource::host_copy(resource)?;
        let _mapping = crate::watch::title_memory_reading();
        let (layout, at, size) = crate::resource::title_texture(resource)?;
        let end = at.checked_add(size).filter(|&end| at != 0 && end > at)?;
        let ticket = track(resource as usize, at, end);
        Some(Self { copy, layout, ticket })
    }

    pub(crate) fn owner(&self) -> usize { self.ticket.owner }
}

/// The readback resources and the allocation the pixels belong to.
pub(crate) struct Back {
    storage: crate::host::MappedBuffer,
    footprints: Vec<D3D12_PLACED_SUBRESOURCE_FOOTPRINT>,
    rows: Vec<u32>,
    mips: u32,
    layout: victory_formats::texture::Layout,
    ticket: Arc<Ticket>,
}

impl Back {
    pub(crate) fn range(&self) -> (usize, usize) {
        (self.ticket.at, self.ticket.end)
    }

    /// Capture the guest bytes after preparation and before the GPU owns
    /// this submission's writes. Older GPU publications update this
    /// snapshot in fence order when they land.
    pub(crate) fn submitted(&self) {
        let _mapping = crate::watch::title_memory_reading();
        let _tickets = TICKETS.lock().unwrap_or_else(|e| e.into_inner());
        let mut snapshot = self.ticket.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        *snapshot = None;
        if self.ticket.valid.load(Ordering::Acquire) {
            let (at, end) = self.range();
            let mut bytes = vec![0; end - at];
            if crate::host::read_into(at as *const u8, &mut bytes) {
                *snapshot = Some(Snapshot { order: NEXT_PUBLICATION.fetch_add(1, Ordering::Relaxed), bytes });
            }
        }
    }

    /// Called when the list gives up its recording, after any submissions ran.
    pub(crate) fn recycle(self) {
        let limit = if crate::residency::pressured() { 0 } else { 16 << 20 };
        READBACK_POOL.recycle(self.storage, limit);
    }
}

/// Records a host copy from a texture already in COPY_SOURCE.
pub(crate) fn record(list: &ID3D12GraphicsCommandList, target: Target) -> Option<Back> {
    record_texture(list, &target.copy.texture, target.layout, target.ticket)
}

fn record_texture(
    list: &ID3D12GraphicsCommandList, texture: &ID3D12Resource,
    layout: victory_formats::texture::Layout, ticket: Arc<Ticket>,
) -> Option<Back> {
    if !ticket.valid.load(Ordering::Acquire) {
        return None;
    }
    let host = crate::host::host()?;
    // SAFETY: a live texture kept through the command list's state tracking.
    let desc = unsafe { texture.GetDesc() };
    let mips = u32::from(desc.MipLevels.max(1));
    let slices = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        1
    } else {
        u32::from(desc.DepthOrArraySize.max(1))
    };
    let subresources = mips * slices;
    let n = subresources as usize;
    let mut footprints = vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); n];
    let mut rows = vec![0u32; n];
    let mut total = 0u64;
    // SAFETY: out arrays of `n` entries.
    unsafe {
        host.device.GetCopyableFootprints(
            &desc,
            0,
            subresources,
            0,
            Some(footprints.as_mut_ptr()),
            Some(rows.as_mut_ptr()),
            None,
            Some(&mut total),
        )
    };
    // The last footprint's advertised extent can omit row-end padding.
    // The tiler reads a pitched slice, so the mapped buffer must include it.
    for (footprint, &rows) in footprints.iter().zip(&rows) {
        let format = footprint.Footprint;
        let pitched = u64::from(format.RowPitch)
            .checked_mul(u64::from(rows))?
            .checked_mul(u64::from(format.Depth))?;
        total = total.max(footprint.Offset.checked_add(pitched)?);
    }
    let storage = take_readback(&READBACK_POOL, host, total)?;
    for (i, footprint) in footprints.iter().enumerate() {
        let to = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(&storage.buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *footprint },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: i as u32 },
        };
        // SAFETY: an open list; the texture is in the copy-source state.
        unsafe { list.CopyTextureRegion(&to, 0, 0, 0, &from, None) };
    }
    Some(Back { storage, footprints, rows, mips, layout, ticket })
}

/// Once the list has run, tile its texels back into the same title allocation.
pub(crate) fn land(back: &Back) {
    static COPIED: AtomicU64 = AtomicU64::new(0);
    static STALE: AtomicU64 = AtomicU64::new(0);
    // Only the texture's own range: with `VICTORY_RANGE_LOCK=1` the title's
    // mapping calls elsewhere no longer hold up the thread that lands flights here.
    let (at, end) = back.range();
    let _mapping = crate::watch::title_memory_reading_of(at, end - at);
    let tickets = TICKETS.lock().unwrap_or_else(|e| e.into_inner());
    if !back.ticket.valid.load(Ordering::Acquire) {
        let skipped = STALE.fetch_add(1, Ordering::Relaxed) + 1;
        if skipped.is_power_of_two() {
            tracing::info!(skipped, "skipping texture readbacks whose title allocation changed");
        }
        return;
    }
    let size = end - at;
    let Some(snapshot) = back.ticket.snapshot.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    let mut present = vec![0u8; size];
    if !crate::host::read_into(at as *const u8, &mut present) {
        return;
    }
    // Preserve layout padding and uncovered subresources.
    let mut tiled = present.clone();
    let data = back.storage.data as *const u8;
    for (i, (footprint, &rows)) in back.footprints.iter().zip(&back.rows).enumerate() {
        let (mip, slice) = (i as u32 % back.mips, i as u32 / back.mips);
        let f = footprint.Footprint;
        let pitch = f.RowPitch as usize;
        let len = pitch * rows as usize * f.Depth as usize;
        // SAFETY: the subresource's part of the mapped buffer.
        let linear = unsafe { std::slice::from_raw_parts(data.add(footprint.Offset as usize), len) };
        if let Err(e) = back.layout.tile(&mut tiled, mip, slice, linear, pitch, pitch * rows as usize) {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!(?e, mip, slice, "a texture copied back could not be tiled"));
            return;
        }
    }
    let notified = tickets.iter().filter_map(Weak::upgrade)
        .filter(|ticket| ticket.valid.load(Ordering::Acquire) && !Arc::ptr_eq(ticket, &back.ticket))
        .collect::<Vec<_>>();
    for region in publishable(&snapshot.bytes, &present, &tiled) {
        let address = at + region.start;
        crate::host::copy_mapped(address as *mut u8, tiled[region.clone()].as_ptr(), region.len(), true);
        let new = &tiled[region.clone()];
        let old = &present[region];
        for newer in &notified {
            let mut state = newer.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(state) = state.as_mut().filter(|state| state.order > snapshot.order) {
                rebase_aliases(newer.at, &mut state.bytes, address, old, new);
            }
        }
    }
    let copied = COPIED.fetch_add(1, Ordering::Relaxed) + 1;
    if copied == 1 || copied.is_multiple_of(128) {
        tracing::info!(copied, bytes = size, "texture readback landed");
    }
}

/// Changes made since submission belong to the CPU. Neighboring bytes whose
/// value did not change remain available to the GPU publication.
fn publishable<'a>(baseline: &'a [u8], present: &'a [u8], produced: &'a [u8])
    -> impl Iterator<Item = std::ops::Range<usize>> + 'a
{
    let mut next = 0;
    std::iter::from_fn(move || {
        while next < present.len() {
            let start = next;
            while next < present.len() && present[next] == baseline[next] {
                next += 1;
            }
            if present[start..next] != produced[start..next] {
                return Some(start..next);
            }
            next += 1;
        }
        None
    })
}

fn rebase_aliases(base: usize, snapshot: &mut [u8], address: usize, old: &[u8], new: &[u8]) {
    // Each physical page has the same in-page offsets across all views.
    const PAGE: usize = 64 << 10;
    let mut done = 0;
    while done < old.len() {
        let page = (address + done) & !(PAGE - 1);
        let offset = address + done - page;
        let bytes = (PAGE - offset).min(old.len() - done);
        let aliases = crate::inplace::pages_of(page);
        let from = &old[done..done + bytes];
        let to = &new[done..done + bytes];
        if aliases.is_empty() {
            rebase(base, snapshot, page + offset, from, to);
        } else {
            for alias in aliases {
                rebase(base, snapshot, alias + offset, from, to);
            }
        }
        done += bytes;
    }
}

fn rebase(base: usize, snapshot: &mut [u8], address: usize, old: &[u8], new: &[u8]) {
    let start = base.max(address);
    let end = (base + snapshot.len()).min(address + old.len());
    for at in start..end {
        let expected = &mut snapshot[at - base];
        if *expected == old[at - address] {
            *expected = new[at - address];
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_cpu_bytes_and_ordered_gpu_publications_have_separate_ownership() {
        const PAGE: usize = 64 << 10;
        let first = 0x7ffa_31a0_0000;
        let alias = 0x7ffa_31c0_0000;
        let section = 0xff11_1234;
        crate::inplace::title_memory_view(first, PAGE, section, 0);
        crate::inplace::title_memory_view(alias, PAGE, section, 0);
        let baseline = [0; 8];
        let mut present = [0, 0, 65, 0, 0, 0, 0, 0];
        let mut next_baseline = baseline;
        let older_gpu = [7; 8];
        for region in publishable(&baseline, &present, &older_gpu).collect::<Vec<_>>() {
            rebase_aliases(alias, &mut next_baseline, first + region.start, &present[region.clone()], &older_gpu[region.clone()]);
            present[region.clone()].copy_from_slice(&older_gpu[region]);
        }
        assert_eq!(present, [7, 7, 65, 7, 7, 7, 7, 7]);
        assert_eq!(next_baseline, [7, 7, 0, 7, 7, 7, 7, 7]);
        present[5] = 66;
        let later_gpu = [9; 8];
        for region in publishable(&next_baseline, &present, &later_gpu).collect::<Vec<_>>() {
            present[region.clone()].copy_from_slice(&later_gpu[region]);
        }
        assert_eq!(present, [9, 9, 65, 9, 9, 66, 9, 9]);
        crate::inplace::views_gone(alias, PAGE);
        crate::inplace::views_gone(first, PAGE);
    }

    #[test]
    fn hardware_volume_readback_keeps_depth_slices_and_post_submission_cpu_bytes() {
        use victory_formats::texture::{Desc, Dimension, Layout, Swizzle};
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8_UINT, DXGI_SAMPLE_DESC};
        let host = crate::host::host().expect("D3D12 device required");
        let layout = Layout::new(&Desc {
            dimension: Dimension::Tex3d, width: 13, height: 7, depth: 3,
            mips: 2, element_bytes: 1, block: 1, samples: 1, swizzle: Swizzle::LINEAR,
        }).unwrap();
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D, Width: 13, Height: 7,
            DepthOrArraySize: 3, MipLevels: 2, Format: DXGI_FORMAT_R8_UINT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut tex = None;
        // SAFETY: live device and valid one-plane volume description.
        unsafe { host.device.CreateCommittedResource::<ID3D12Resource>(
            &heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut tex,
        ).unwrap() };
        let tex = tex.unwrap();
        let mut footprints = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); 2];
        let mut rows = [0; 2];
        // SAFETY: the output arrays hold two entries.
        unsafe { host.device.GetCopyableFootprints(&desc, 0, 2, 0, Some(footprints.as_mut_ptr()),
            Some(rows.as_mut_ptr()), None, None) };
        let (upload, data) = host.upload_buffer(64 << 10).unwrap();
        let mut guest = vec![0xd5; layout.size as usize];
        let mut expected = guest.clone();
        let list = host.new_list().unwrap();
        for (mip, (f, rows)) in footprints.into_iter().zip(rows).enumerate() {
            for z in 0..f.Footprint.Depth {
                for y in 0..rows {
                    for x in 0..f.Footprint.Width {
                        let value = (19 * mip as u32 + 31 * z + 7 * y + x + 1) as u8;
                        let address = f.Offset as usize
                            + ((z * rows + y) * f.Footprint.RowPitch + x) as usize;
                        // SAFETY: the texture footprints fit the allocated upload.
                        unsafe { data.add(address).write(value) };
                        let logical = layout.offset(mip as u32, x, y, z).unwrap() as usize;
                        expected[logical] = value;
                    }
                }
            }
            let from = D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: upload remains live through execution.
                pResource: unsafe { std::mem::transmute_copy(&upload) },
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: f },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: the texture remains live through execution.
                pResource: unsafe { std::mem::transmute_copy(&tex) },
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: mip as u32 },
            };
            // SAFETY: both resources are in copy states.
            unsafe { list.list.CopyTextureRegion(&to, 0, 0, 0, &from, None) };
        }
        let barrier = crate::host::transition(&tex, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE);
        // SAFETY: recording a transition before the readback.
        unsafe { list.list.ResourceBarrier(&[barrier]) };
        let at = guest.as_mut_ptr() as usize;
        let back = record_texture(&list.list, &tex, layout, track(731, at, at + guest.len())).unwrap();
        assert_eq!(back.footprints.len(), 2);
        list.close();
        back.submitted();
        host.execute_sync_internal(&list);
        for i in [2usize, 19, 128] {
            guest[i] = 0xfe;
            expected[i] = 0xfe;
        }
        land(&back);
        assert_eq!(guest, expected);
        back.recycle();
    }

    #[test]
    fn a_completed_copy_reuses_the_live_readback_mapping() {
        use windows::core::Interface;
        let host = crate::host::host().unwrap();
        let pool = crate::host::BufferPool::new();
        let (source, data) = host.upload_buffer(256).unwrap();
        let mut previous = None;
        for pattern in [0x5a, 0xb6] {
            let storage = take_readback(&pool, host, 256).unwrap();
            let key = (storage.buffer.as_raw(), storage.data);
            if let Some(previous) = previous {
                assert_eq!(key, previous);
            }
            assert!(pool.take(256, false, |_| None).is_none());
            let list = host.new_list().unwrap();
            // SAFETY: each buffer holds 256 bytes, the list is open, and the last copy completed.
            unsafe {
                std::ptr::write_bytes(data, pattern, 256);
                list.list.CopyBufferRegion(&storage.buffer, 0, &source, 0, 256);
            }
            list.close();
            host.execute(&[&list]);
            // SAFETY: the copy completed and the buffer's mapping remains live.
            let copied = unsafe { std::slice::from_raw_parts(storage.data as *const u8, 256) };
            assert_eq!(copied, &[pattern; 256]);
            drop(list);
            pool.recycle(storage, 64 << 10);
            previous = Some(key);
        }
        assert_eq!(pool.trim(), 64 << 10);
    }

    #[test]
    fn only_readbacks_for_changed_allocations_are_invalidated() {
        let first = track(91, 0x1000, 0x2000);
        let next = track(92, 0x2000, 0x3000);
        let far = track(93, 0x4000, 0x5000);

        remapped(0x0f00, 0x200);
        assert!(!first.valid.load(Ordering::Acquire));
        assert!(next.valid.load(Ordering::Acquire));
        replaced(0x2000);
        assert!(!next.valid.load(Ordering::Acquire));
        assert!(far.valid.load(Ordering::Acquire));

        released(93);
        assert!(!far.valid.load(Ordering::Acquire));
        assert!(track(94, 0x2000, 0x3000).valid.load(Ordering::Acquire));
    }

    #[test]
    fn whole_virtual_free_invalidates_readbacks_in_the_middle_of_the_allocation() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        const SIZE: usize = 4 * 65536;
        // SAFETY: reserve and commit a private synthetic allocation.
        let base = unsafe { VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        assert!(!base.is_null());
        let start = base as usize;
        let ticket = track(101, start + 65536, start + 131072);
        let distinct = track(102, start + SIZE, start + SIZE + 4096);
        let _mapping = crate::watch::title_memory_remapping();
        crate::watch::title_memory_freed(start, 0);
        // SAFETY: this test owns the VirtualAlloc region.
        assert_ne!(unsafe { VirtualFree(base, 0, MEM_RELEASE) }, 0);
        assert!(!ticket.valid.load(Ordering::Acquire));
        assert!(distinct.valid.load(Ordering::Acquire));
    }
}
