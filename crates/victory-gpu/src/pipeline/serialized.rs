//! Compute PSOs serialized as loose FSPX parts by the console driver.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{PIPELINE_IIDS, make, object, publish, shader};
use crate::object::{E_INVALIDARG, E_NOTIMPL, HRESULT, Iid, This};
use victory_shader::dxbc::{Container, FourCC};
use victory_shader::native::{FSPX_ROOT_SIGNATURE, fspx_root_has_direct_heaps};

const PARTS: [u32; 4] = [0, 1, 6, 7];
const DXBC_PAYLOAD: usize = 0x2c;
const PACKET_LENGTH: usize = 0x1c;
const PIPELINE_METADATA_LENGTH: usize = 0x14;
const MAX_STAGE_BYTES: usize = 4 << 20;

/// Recreates the wrapper read by the same FSPX parser as regular compute shaders.
/// The digest is derived from the reconstructed FSPX, so equal parts reuse a cache key.
fn container(parts: [&[u8]; 4], root: Option<&[u8]>) -> Vec<u8> {
    let count = PARTS.len() + usize::from(root.is_some());
    let mut blob = vec![0u8; 16 + 16 * count];
    let entries = PARTS.into_iter().zip(parts).chain(root.map(|r| (FSPX_ROOT_SIGNATURE, r)));
    for (i, (kind, part)) in entries.enumerate() {
        let offset = blob.len() as u32;
        let size = part.len() as u32;
        let entry = 16 + i * 16;
        blob[entry..entry + 4].copy_from_slice(&kind.to_le_bytes());
        blob[entry + 4..entry + 8].copy_from_slice(&offset.to_le_bytes());
        blob[entry + 8..entry + 12].copy_from_slice(&size.to_le_bytes());
        blob.extend_from_slice(part);
        blob.resize(blob.len().next_multiple_of(16), 0);
    }
    let size = blob.len() as u32;
    blob[..4].copy_from_slice(b"FSPX");
    blob[4..8].copy_from_slice(&1u32.to_le_bytes());
    blob[8..12].copy_from_slice(&(count as u32).to_le_bytes());
    blob[12..16].copy_from_slice(&size.to_le_bytes());

    let mut dxbc = Vec::with_capacity(DXBC_PAYLOAD + blob.len());
    dxbc.extend_from_slice(b"DXBC");
    dxbc.extend_from_slice(&blake3::hash(&blob).as_bytes()[..16]);
    dxbc.extend_from_slice(&1u32.to_le_bytes());
    dxbc.extend_from_slice(&(DXBC_PAYLOAD as u32 + size).to_le_bytes());
    dxbc.extend_from_slice(&1u32.to_le_bytes());
    dxbc.extend_from_slice(&0x24u32.to_le_bytes());
    dxbc.extend_from_slice(b"ACCC");
    dxbc.extend_from_slice(&size.to_le_bytes());
    dxbc.extend_from_slice(&blob);
    dxbc
}

/// The title passes a root signature followed by four (pointer, size) pairs.
/// Pass the root parameter layout to the shader parser. The host still derives
/// its own root signature from the translated resource bindings.
fn read_description(desc: *const u8) -> Option<Vec<u8>> {
    let mut description = [0u8; 8 + 4 * 16];
    if desc.is_null() || !crate::host::read_into(desc, &mut description) {
        return None;
    }
    let mut parts = [const { Vec::new() }; 4];
    for (i, (part, pair)) in parts
        .iter_mut()
        .zip(description[8..].as_chunks::<16>().0)
        .enumerate()
    {
        let (words, _) = pair.as_chunks::<8>();
        let at = usize::from_le_bytes(words[0]);
        let size = usize::from_le_bytes(words[1]);
        let valid = match i {
            0 => size == PACKET_LENGTH,
            1 => size == PIPELINE_METADATA_LENGTH,
            2 => (4..=MAX_STAGE_BYTES).contains(&size) && size.is_multiple_of(4),
            _ => (0x18..=MAX_STAGE_BYTES).contains(&size),
        };
        if at == 0 || !valid {
            return None;
        }
        part.resize(size, 0);
        if !crate::host::read_into(at as *const u8, part) {
            return None;
        }
    }
    let parts = parts.each_ref().map(Vec::as_slice);
    let root = usize::from_le_bytes(description[..8].try_into().ok()?) as This;
    // The title retains its root signature for this call. Synthetic descriptions may omit it.
    let wrapped = unsafe {
        crate::root::with_blob(root, |blob| {
            let signature = Container::parse(blob).ok()?;
            let payload = signature.part(FourCC::RTS0)?.data;
            fspx_root_has_direct_heaps(payload).then(|| container(parts, Some(payload)))
        })
    }
    .flatten();
    Some(wrapped.unwrap_or_else(|| container(parts, None)))
}

fn create(container: &[u8], iid: *const Iid, out: *mut This) -> HRESULT {
    if victory_shader::native::fspx_program(&container[DXBC_PAYLOAD..]).is_err() {
        return E_NOTIMPL;
    }
    let shaders = vec![shader("compute", container)];
    let host = Arc::new(make::Pending::new(shaders.clone(), None));
    // The title may discard its fallback on success. Only hand out a PSO
    // after translation and native D3D12 creation have both succeeded.
    if !make::now(&host) {
        return E_NOTIMPL;
    }
    publish(shaders, host, iid, out)
}

pub(crate) extern "system" fn compute(
    this: This,
    desc: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ENABLED.get_or_init(|| crate::switch::on("VICTORY_DESERIALIZE_COMPUTE")) {
        return crate::device::unknown_pipeline::<0x218>(this, desc, iid, out);
    }
    if !out.is_null() {
        // SAFETY: the title supplies the out pointer.
        unsafe { *out = std::ptr::null() };
    }
    if !object::is(iid, &PIPELINE_IIDS) {
        return object::answer(crate::object::PIPELINE, iid, None, out);
    }
    let Some(container) = read_description(desc) else {
        return E_INVALIDARG;
    };
    let result = create(&container, iid, out);
    static ACCEPTED: AtomicU32 = AtomicU32::new(0);
    static DECLINED: AtomicU32 = AtomicU32::new(0);
    let count = if result >= 0 { &ACCEPTED } else { &DECLINED }.fetch_add(1, Ordering::Relaxed) + 1;
    if count.is_power_of_two() {
        tracing::info!(count, result, "DeserializeComputePipelineStateX");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{S_OK, slot};

    #[test]
    fn loose_compute_requires_a_readable_description_and_builds_the_native_pso() {
        let mut packet = [0u8; PACKET_LENGTH];
        packet[0x0c..0x12].copy_from_slice(&[1, 0, 1, 0, 1, 0]);
        packet[0x12] = 0x10;
        let metadata = [0u8; PIPELINE_METADATA_LENGTH];
        let code = 0xbf81_0000u32.to_le_bytes();
        let mut stage = [0u8; 0x18 + 32];
        stage[0..4].copy_from_slice(&0x403u32.to_le_bytes());
        let metadata_length = (stage.len() - 0x14) as u32;
        stage[4..8].copy_from_slice(&metadata_length.to_le_bytes());
        stage[8] = 1;
        stage[0x18] = 0x43;

        let mut desc = [0usize; 9];
        for (pair, part) in desc[1..].chunks_exact_mut(2).zip([
            packet.as_slice(),
            metadata.as_slice(),
            code.as_slice(),
            stage.as_slice(),
        ]) {
            pair.copy_from_slice(&[part.as_ptr() as usize, part.len()]);
        }
        assert!(read_description(std::ptr::dangling()).is_none());
        let serialized = read_description(desc.as_ptr().cast()).unwrap();
        desc[6] = 1;
        assert!(read_description(desc.as_ptr().cast()).is_none());
        let p = victory_shader::native::fspx_program(&serialized[DXBC_PAYLOAD..]).unwrap();
        assert_eq!(p.code, code);
        assert!(!p.wave64);
        let mut out = std::ptr::null();
        assert_eq!(create(&serialized, &PIPELINE_IIDS[0], &mut out), S_OK);
        assert_eq!(slot::<extern "system" fn(This) -> u32>(out, 0x10)(out), 0);

        // A live root signature with only ResourceDescriptorHeap enabled.
        // The serialized shader omits it from its used-resource metadata.
        let mut signature = [0u8; 68];
        signature[..4].copy_from_slice(b"DXBC");
        signature[20] = 1;
        signature[24] = 68;
        signature[28] = 1;
        signature[32] = 36;
        signature[36..40].copy_from_slice(b"RTS0");
        signature[40] = 24;
        signature[44] = 2;
        signature[52] = 24;
        signature[64..68].copy_from_slice(&0x400u32.to_le_bytes());
        let root_iid = crate::object::guid(
            0xc54a6b66,
            0x72df,
            0x4ee8,
            [0x8b, 0xe5, 0xa9, 0x46, 0xa1, 0x42, 0x92, 0x14],
        );
        let mut root = std::ptr::null();
        assert_eq!(
            crate::root::create(std::ptr::null(), 0, signature.as_ptr(), signature.len(), &root_iid, &mut root),
            S_OK
        );
        packet[0x18] = 5 << 1;
        desc[0] = root as usize;
        desc[1] = packet.as_ptr() as usize;
        desc[6] = code.len();
        let serialized = read_description(desc.as_ptr().cast()).unwrap();
        let p = victory_shader::native::fspx_program(&serialized[DXBC_PAYLOAD..]).unwrap();
        assert_eq!(p.layout.len(), 1);
        assert_eq!(p.layout[0].root, victory_shader::RootType::ResourceHeap);
        assert_eq!(p.layout[0].user_data, 4);
        assert_eq!(create(&serialized, &PIPELINE_IIDS[0], &mut out), S_OK);
        assert_eq!(slot::<extern "system" fn(This) -> u32>(out, 0x10)(out), 0);
        assert_eq!(slot::<extern "system" fn(This) -> u32>(root, 0x10)(root), 0);
    }
}
