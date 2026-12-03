//! End-to-end tests of what a program tells about a view by how it uses it:
//! descriptors read for sizes (the dwords of a view no instruction uses) and
//! counters, lowered to DXIL, validated by `dxil.dll` when present, and run
//! on the host GPU and WARP.

use super::host::{Stride, View};
use super::waterfall_tests::run;
use super::{HostShader, lower, validator};
use crate::native::{
    ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
};
use crate::{ShaderError, io, ir, resource, structure};

/// Lowers a wave32 compute program of one thread with the table of views at
/// s0 and the view heap at s1; `srv`: the dwords and the stride of the used
/// resource at the table's first entry (the third is a raw UAV).
fn build(words: &[u32], srv: (u8, u32)) -> Result<HostShader, ShaderError> {
    build_with_first_view(words, ResourceType::Srv, 0, srv)
}

fn build_with_first_view(
    words: &[u32], kind: ResourceType, offset: u32, shape: (u8, u32),
) -> Result<HostShader, ShaderError> {
    build_with_second_param(words, kind, offset, shape, RootType::ResourceHeap)
}

fn build_with_second_param(
    words: &[u32],
    kind: ResourceType,
    offset: u32,
    shape: (u8, u32),
    second: RootType,
) -> Result<HostShader, ShaderError> {
    let param = |root, user_data, slot| RootParam {
        root,
        table_offset_dwords: 0,
        sgprs: 1,
        base_register: 0,
        user_data,
        slot,
    };
    let range = |kind, table_offset_dwords, dwords, stride| UsedResource {
        kind,
        root: RootType::Table,
        table_offset_dwords,
        lower_bound: 0,
        stride,
        dwords,
        user_data: 0,
        slot: 0,
    };
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 32,
        layout: vec![
            param(RootType::Table, 0, 0),
            param(second, 1, u8::from(second == RootType::Constants)),
        ],
        used: vec![
            range(kind, offset, shape.0, shape.1),
            range(ResourceType::Uav, 16, 4, 0),
        ],
        io: StageIo::Cs(ComputeIo {
            rsrc2: 2 << 1,
            threads: [1, 1, 1],
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    emit_native(&native)
}

fn emit_native(native: &NativeProgram) -> Result<HostShader, ShaderError> {
    let p = ir::build(&native.code, native.wave64, native.vgprs)?;
    let st = structure::structure(&p)?;
    let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
    let io = io::raise(&p, native)?;
    let lowered = lower::lower(&lower::Parts {
        native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
    })?;
    let shader = HostShader {
        stage: HwStage::Cs,
        dxil: lowered.dxil,
        user_data: lowered.user_data,
        samplers: lowered.samplers,
        static_samplers: Vec::new(),
        root_cbvs: lowered.root_cbvs,
        root_srvs: lowered.root_srvs,
        root_uavs: lowered.root_uavs,
        root_indexed_views: res.root_indexed_views,
    };
    if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        v.validate(&mut shader.dxil.clone())
            .expect("DXIL validation failed");
    } else {
        eprintln!("no dxil.dll; validation skipped");
    }
    Ok(shader)
}

/// The table at s[2:3], its raw UAV's descriptor in s[20:23].
const TABLE: &[u32] = &[
    0xBE82_0300, // s_mov_b32 s2, s0
    0xBE83_0380, // s_mov_b32 s3, 0
    0xF408_0501, // s_load_dwordx4 s[20:23], s[2:3], 64
    0xFA00_0040,
];

/// Stores s4 and s5 at bytes 0 and 4 of the UAV.
const STORE: &[u32] = &[
    0x7E08_0204, // v_mov_b32 v4, s4
    0x7E0A_0205, // v_mov_b32 v5, s5
    0xE070_0000, // buffer_store_dword v4, off, s[20:23], 0
    0x8005_0400,
    0xE070_0004, // buffer_store_dword v5, off, s[20:23], 0 offset:4
    0x8005_0500,
    0xBF81_0000, // s_endpgm
];

const SPARSE_CBV: &[u32] = &[
    0xF408_0201, 0xFA00_0160, // s_load_dwordx4 s[8:11], s[2:3], 0x160
    0xF420_0104, 0xFA00_0000, // s_buffer_load_dword s4, s[8:11], 0
    0xBE85_0380, // s_mov_b32 s5, 0
];

fn run_mixed_table(shader: HostShader, kind: RootType, uav: usize, cbv: usize, index: Option<u32>) {
    use super::host::{Dispatch, Host, Root};

    let _one = super::valu_tests::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let host = Host::new(false).or_else(|_| Host::new(true)).expect("D3D12 host");
    let guard = [0xdead; 64];
    let values = [0x1234; 64];
    let base = shader.user_data.iter().find(|u| u.root == kind).unwrap();
    let mut constants = vec![0; shader.user_data_dwords() as usize];
    constants[base.index as usize] = 32;
    if let Some(value) = index {
        let word = shader.user_data.iter().find(|u| u.root == RootType::Constants).unwrap();
        constants[word.index as usize] = value;
    }
    let mut views: Vec<_> = (0..=cbv.max(uav)).map(|_| View::Cbv(&guard)).collect();
    views[uav] = View::RawUav(2);
    views[cbv] = View::Cbv(&values);
    let (root, pso) = host.compute_pipeline(&shader).unwrap();
    let output = host.dispatch(&root, &pso, &Dispatch {
        roots: vec![(0, Root::Constants(constants))],
        views: &views,
        samplers: &[],
        groups: [1, 1, 1],
    }).unwrap();
    assert_eq!(output[0], [0x1234, 0], "{kind:?}");
}

#[test]
fn compact_mixed_table_reads_its_cbv_and_writes_its_uav_on_d3d12() {
    let words = [TABLE, SPARSE_CBV, STORE].concat();
    let build = || build_with_first_view(&words, ResourceType::Cbv, 0x160 / 4, (4, 0)).unwrap();
    run_mixed_table(lower::with_guest_table_offsets(build), RootType::Table, 3, 12, None);
    run_mixed_table(build(), RootType::Other(super::USER_COMPACT_TABLE), 1, 2, None);
}

#[test]
fn compact_mixed_table_writes_through_a_root_selected_uav_on_d3d12() {
    let dynamic_uav = [
        0x8F06_8501, // s_lshl_b32 s6, s1, 5
        0xF408_0501, 0x0C00_0000, // s_load_dwordx4 s[20:23], s[2:3], s6
    ];
    let words = [&TABLE[..2], &dynamic_uav, SPARSE_CBV, STORE].concat();
    let build = || {
        build_with_second_param(&words, ResourceType::Cbv, 0x160 / 4, (4, 0), RootType::Constants).unwrap()
    };
    run_mixed_table(lower::with_guest_table_offsets(build), RootType::Table, 20, 12, Some(19));
    let before = lower::TEST_COMPACT_ROOT_INDEXED.replace(true);
    let compact = build();
    lower::TEST_COMPACT_ROOT_INDEXED.set(before);
    assert_eq!(compact.root_indexed_views.len(), 1);
    assert_eq!(compact.root_indexed_views[0].constant_slot, 1);
    run_mixed_table(compact, RootType::Other(super::USER_COMPACT_TABLE), 3, 2, None);
}

#[test]
fn compact_selected_only_table_keeps_its_direct_and_packed_bindings_on_d3d12() {
    use super::host::{Dispatch, Host, Root};
    use super::{COMPACT_TABLE_ACTIVE, USER_OPTIONAL_COMPACT_TABLE};

    let words = [
        &[0x8F06_8501, 0x8F07_8502][..], // s6 and s7 = root constants << 5
        &TABLE[..2],
        &[
            0xF408_0501, 0x0C00_0000, // s[20:23] = table[s6]
            0xF408_0201, 0x0E00_0000, // s[8:11] = table[s7]
            0x7E08_0291,             // v4 = 17
            0xE070_0000, 0x8005_0400, // store into the first UAV
            0x7E08_02A2,             // v4 = 34
            0xE070_0000, 0x8002_0400, // store into the second UAV
            0xBF81_0000,
        ],
    ].concat();
    let param = |root, slot, user_data, sgprs| RootParam {
        root, slot, user_data, sgprs, table_offset_dwords: 0, base_register: 0,
    };
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 32,
        layout: vec![param(RootType::Table, 0, 0, 1), param(RootType::Constants, 1, 1, 2)],
        used: Vec::new(),
        io: StageIo::Cs(ComputeIo { rsrc2: 3 << 1, threads: [1, 1, 1] }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let before = lower::TEST_COMPACT_ROOT_INDEXED.replace(true);
    let result = emit_native(&native);
    lower::TEST_COMPACT_ROOT_INDEXED.set(before);
    let shader = result.unwrap();
    assert_eq!(shader.root_indexed_views.len(), 2);
    let _one = super::valu_tests::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let host = Host::new(false).or_else(|_| Host::new(true)).expect("D3D12 host");
    let (root, pso) = host.compute_pipeline(&shader).unwrap();
    for (base, a, b) in [(32, 7, 3), (32 | COMPACT_TABLE_ACTIVE, 1, 2)] {
        let mut constants = vec![0; shader.user_data_dwords() as usize];
        for u in &shader.user_data {
            constants[u.index as usize] = match u.root {
                RootType::Other(USER_OPTIONAL_COMPACT_TABLE) => base,
                RootType::Constants => [6, 2][u.dword as usize],
                _ => panic!("unexpected root word {u:?}"),
            };
        }
        let guard = [0; 64];
        let mut views: Vec<_> = (0..=a.max(b)).map(|_| View::Cbv(&guard)).collect();
        views[a] = View::RawUav(1);
        views[b] = View::RawUav(1);
        let output = host.dispatch(&root, &pso, &Dispatch {
            roots: vec![(0, Root::Constants(constants))],
            views: &views,
            samplers: &[],
            groups: [1, 1, 1],
        }).unwrap();
        let expected = if a < b { [vec![17], vec![34]] } else { [vec![34], vec![17]] };
        assert_eq!(output, expected);
    }
}

#[test]
fn a_guest_texture_index_cannot_read_the_snapshot_at_the_same_physical_index() {
    use super::host::{Dispatch, Host, Root};

    let active = [[0.5, 0.0, 0.0, 1.0]];
    let snapshot = [[1.0, 0.0, 0.0, 1.0]];
    let null = [[0.0; 4]];
    let _one = super::valu_tests::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let host = Host::new(false).or_else(|_| Host::new(true)).expect("D3D12 host");
    for (offset, expected) in [(0, 0.5f32), (32, 0.0)] {
        let words = [
            0xBE86_0301, 0xBE87_0380, // s[6:7] = resource heap base
            0xF40C_0203, 0xFA00_0000 | offset, // s_load_dwordx8 s[8:15]
            0x7E00_0280, 0x7E02_0280, // v[0:1] = (0, 0)
            0xF000_1108, 0x0002_0300, // image_load v3, v[0:1], s[8:15], 2D
            0xE070_0000, 0x8005_0300, // buffer_store_dword v3, s[20:23]
            0xBF81_0000,
        ];
        let before = lower::TEST_GUEST_NULL_SLOT.replace(3);
        let shader = build(&[TABLE, &words].concat(), (8, 0));
        lower::TEST_GUEST_NULL_SLOT.set(before);
        let shader = shader.unwrap();
        let bound = shader.user_data.iter().find(|u| u.root == RootType::Other(super::USER_GUEST_VIEW_LIMIT)).unwrap();
        let mut constants = vec![0; shader.user_data_dwords() as usize];
        constants[bound.index as usize] = 1;
        let (root, pso) = host.compute_pipeline(&shader).unwrap();
        let output = host.dispatch(&root, &pso, &Dispatch {
            roots: vec![(0, Root::Constants(constants))],
            views: &[View::Texture(1, 1, &active), View::Texture(1, 1, &snapshot), View::RawUav(1), View::Texture(1, 1, &null)],
            samplers: &[],
            groups: [1, 1, 1],
        }).unwrap();
        assert_eq!(output[0][0], expected.to_bits());
    }
}

/// `GetDimensions` of a texture as the console compiler expands it, from
/// the descriptor in s[8:15]: width in s4, height in s5, base level in s6.
const SIZES: &[u32] = &[
    0x9004_9E09, // s_lshr_b32 s4, s9, 30
    0x8F05_820A, // s_lshl_b32 s5, s10, 2
    0x8804_0504, // s_or_b32 s4, s4, s5
    0x8704_FF04, // s_and_b32 s4, s4, 0xffff
    0x0000_FFFF,
    0x9385_FF0A, // s_bfe_u32 s5, s10, 0x10000e
    0x0010_000E,
    0x9386_FF0B, // s_bfe_u32 s6, s11, 0x4000c
    0x0004_000C,
    0x8104_8104, // s_add_i32 s4, s4, 1
    0x8105_8105, // s_add_i32 s5, s5, 1
    0x9004_0604, // s_lshr_b32 s4, s4, s6
    0x9005_0605, // s_lshr_b32 s5, s5, s6
];

/// s_load_dwordx8 s[8:15], s[6:7], s12: entry 1 of the view heap.
const FROM_HEAP: &[u32] = &[
    0xBE86_0301, // s_mov_b32 s6, s1
    0xBE87_0380, // s_mov_b32 s7, 0
    0xBE8C_03A0, // s_mov_b32 s12, 32
    0xF40C_0203,
    0x1800_0000,
];

/// `s_load_dwordx4 s[8:11], s[2:3], 0`, then the record count in s4 and 0
/// in s5.
const COUNT: &[u32] = &[
    0xF408_0201,
    0xFA00_0000,
    0xBE84_030A, // s_mov_b32 s4, s10
    0xBE85_0380, // s_mov_b32 s5, 0
];

/// A puddle pass of the title picks three textures from the view heap,
/// reads the first one's size and samples the other two.
#[test]
fn the_size_of_a_heap_texture_nothing_reads() {
    let words = [TABLE, FROM_HEAP, SIZES, STORE].concat();
    let shader = build(&words, (8, 0)).expect("translates");
    let (one, texels) = ([[0.0; 4]; 1], [[0.0; 4]; 15]);
    let views = [
        View::Texture(1, 1, &one),
        View::Texture(5, 3, &texels),
        View::RawUav(2),
    ];
    for (label, got) in run(&shader, &views) {
        assert_eq!(got[..2], [5, 3], "{label}");
    }
}

/// Without the height nothing tells a 2D texture from the others: taken for
/// one, as most are. A volume's depth or an array's layers are no 2D
/// texture's.
#[test]
fn sizes_of_a_volume_or_an_array_stay_untranslated() {
    let width = [
        0x9004_9E09, // s_lshr_b32 s4, s9, 30
        0x8F05_820A, // s_lshl_b32 s5, s10, 2
        0x8804_0504, // s_or_b32 s4, s4, s5
    ];
    let words = [TABLE, FROM_HEAP, &width, STORE].concat();
    assert!(build(&words, (8, 0)).is_ok());
    let depth = [
        0x8805_0C05, // s_or_b32 s5, s5, s12
    ];
    let words = [TABLE, FROM_HEAP, SIZES, &depth, STORE].concat();
    assert!(build(&words, (8, 0)).is_err());
}

/// A water simulation step runs only while a structured buffer is bound:
/// it tests the record count of a view it never reads.
#[test]
fn the_record_count_of_a_structured_buffer_nothing_reads() {
    let words = [TABLE, COUNT, STORE].concat();
    let shader = build(&words, (4, 16)).expect("translates");
    let (data, texel) = ([0u32; 12], [[0.0; 4]; 1]);
    // The runtime makes structured views raw.
    let views = [
        View::Buffer {
            data: &data,
            stride: Stride::Raw,
        },
        View::Texture(1, 1, &texel),
        View::RawUav(2),
    ];
    for (label, got) in run(&shader, &views) {
        assert_eq!(got[..2], [3, 0], "{label}");
    }
    // A stride of 4 or less may be a typed view's component count.
    assert!(build(&words, (4, 4)).is_err());
    assert!(build(&words, (4, 0)).is_err());
}

/// As [`the_record_count_of_a_structured_buffer_nothing_reads`], of one the
/// program also reads by index.
#[test]
fn the_record_count_of_a_structured_buffer_read_by_index() {
    let load = [
        0x7E06_0280, // v_mov_b32 v3, 0
        0xE030_2000, // buffer_load_dword v5, v3, s[8:11], 0 idxen
        0x8002_0503,
        0x7E0A_0505, // v_readfirstlane_b32 s5, v5
    ];
    let words = [TABLE, COUNT, &load, STORE].concat();
    let shader = build(&words, (4, 16)).expect("translates");
    let (mut data, texel) = ([0u32; 12], [[0.0; 4]; 1]);
    data[0] = 77;
    let views = [
        View::Buffer {
            data: &data,
            stride: Stride::Raw,
        },
        View::Texture(1, 1, &texel),
        View::RawUav(2),
    ];
    for (label, got) in run(&shader, &views) {
        assert_eq!(got[..2], [3, 77], "{label}");
    }
}

#[test]
fn a_table_atomic_uses_the_bound_stride_without_wrapping_its_address() {
    use super::host::{Dispatch, Host, Root};

    let make = |index| {
        let words = [
            0xF408_0201, 0xFA00_0000, // s_load_dwordx4 s[8:11], s[2:3], 0
            0x7E00_02FF, index, // v_mov_b32 v0, index
            0x7E02_0283, // v_mov_b32 v1, 3
            0xE0C8_2000, 0x8002_0100, // buffer_atomic_add v1, v0, s[8:11], 0 idxen
            0xBF81_0000,
        ];
        build_with_first_view(&[TABLE, &words].concat(), ResourceType::Uav, 0, (4, 0))
            .expect("an indexed atomic with a runtime stride translates")
    };
    let normal = make(1);
    let overflow = make(0x4000_0000);
    let _one = super::valu_tests::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut ran = 0;
    for warp in [false, true] {
        let Ok(host) = Host::new(warp) else { continue };
        for (shader, stride, touched) in [(&normal, 8, 3), (&normal, 0, 0), (&normal, 7, 0), (&overflow, 8, 0)] {
            let (root, pso) = host.compute_pipeline(shader).unwrap();
            let result = host.dispatch(&root, &pso, &Dispatch {
                roots: vec![
                    (0, Root::Constants(vec![0; shader.user_data_dwords().max(1) as usize])),
                    (1, Root::View { srv: true, data: vec![stride] }),
                ],
                views: &[View::RawUav(4)],
                samplers: &[],
                groups: [1, 1, 1],
            }).unwrap();
            assert_eq!(result[0], [0, 0, touched, 0], "WARP {warp}, stride {stride}");
        }
        ran += 1;
    }
    assert!(ran > 0, "no SM 6.6 device available");
}

/// An upscaler counts its groups in a texture with atomics and sets the
/// counter back with a store of one channel, 16 bits wide.
#[test]
fn a_counter_texture_is_set_by_a_store_of_one_channel() {
    let program = |store: [u32; 2], value: u32| {
        let words = [
            0xF40C_0201u32, // s_load_dwordx8 s[8:15], s[2:3], 0
            0xFA00_0000,
            0x7E00_0280, // v_mov_b32 v0, 0
            0x7E02_0280, // v_mov_b32 v1, 0
            0x7E04_0283, // v_mov_b32 v2, 3
            0xF044_3108, // image_atomic_add v2, v[0:1], s[8:15] dmask:0x1 2D glc
            0x0002_0200,
            value, // v_mov_b32 v3, ..
            store[0],
            store[1],
            0x7E08_0281, // v_mov_b32 v4, 1
            0xF044_3108, // image_atomic_add v4, v[0:1], s[8:15] dmask:0x1 2D glc
            0x0002_0400,
            0xBE84_0380, // s_mov_b32 s4, 0
            0xBE85_0380, // s_mov_b32 s5, 0
        ];
        build(&[TABLE, &words, STORE].concat(), (8, 0))
    };
    // image_store v3, v[0:1], s[8:15] dmask:0x1 2D, with and without d16
    for store in [[0xF020_1108, 0x0002_0300], [0xF020_1108, 0x8002_0300]] {
        let shader = program(store, 0x7E06_0289).expect("translates"); // v3 = 9
        let texel = [[0.0; 4]; 1];
        let views = [
            View::UintTextureUav(1, 1),
            View::Texture(1, 1, &texel),
            View::RawUav(2),
        ];
        for (label, got) in run(&shader, &views) {
            assert_eq!(got[0], 10, "{label}");
        }
    }
    // Sixteen bits of a number only the card knows may be signed.
    assert!(program([0xF020_1108, 0x8002_0300], 0x7E06_0302).is_err()); // v3 = v2
    // A store of two channels says nothing about the view.
    assert!(program([0xF020_1308, 0x0002_0300], 0x7E06_0289).is_err());
}

#[test]
fn a_partial_d16_image_store_zero_fills_and_uses_the_bound_format() {
    use super::host::{Dispatch, Host, Root};
    use super::{VIEW_INTEGER, VIEW_SIGNED};

    let make = |mask: u32, pair: u32| {
        let words = [
            0xF40C_0201, 0xFA00_0000, // s_load_dwordx8 s[8:15], s[2:3], 0
            0x7E00_0280, // v_mov_b32 v0, 0
            0x7E02_0280, // v_mov_b32 v1, 0
            0x7E06_02FF, pair, // v_mov_b32 v3, packed channels
            0xF020_1008 | (mask << 8), 0x8002_0300, // image_store_d16, 2D
            0xBF81_0000, // s_endpgm
        ];
        build_with_first_view(&[TABLE, &words].concat(), ResourceType::Uav, 0, (8, 0))
            .expect("partial image store translates and validates")
    };
    let float = make(0xA, 0xC000_3C00); // G=1 and A=-2, packed in v3
    let int = make(1, 0x0000_8001);
    let _one = super::valu_tests::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut ran = 0;
    for warp in [false, true] {
        let Ok(host) = Host::new(warp) else { continue };
        for (shader, target, flags, expected) in [
            (&float, View::TextureUav(1, 1), 0, &[0, 0x3f80_0000, 0, 0xc000_0000][..]),
            (&int, View::UintTextureUav(1, 1), VIEW_INTEGER, &[0x8001][..]),
            (&int, View::SintTextureUav(1, 1), VIEW_INTEGER | VIEW_SIGNED, &[0xffff_8001][..]),
        ] {
            let (root, pso) = host.compute_pipeline(shader).unwrap();
            let result = host.dispatch(&root, &pso, &Dispatch {
                roots: vec![
                    (0, Root::Constants(vec![0; shader.user_data_dwords().max(1) as usize])),
                    (1, Root::View { srv: true, data: vec![flags] }),
                ],
                views: &[target],
                samplers: &[],
                groups: [1, 1, 1],
            }).unwrap();
            assert_eq!(result[0], expected, "WARP {warp}, format bits {flags:#x}");
        }
        ran += 1;
    }
    assert!(ran > 0, "no SM 6.6 device available");
}

/// A word put together from bit fields and stored to all four channels (a
/// packed texel, as the TAA resolve packs R9G9B9E5 into R32_UINT) reaches a
/// uint texture bit for bit, also when its bits read as a float NaN: through
/// a float store such words came out 0 on NVIDIA (2026-11-30).
#[test]
fn a_packed_word_is_stored_bit_for_bit() {
    use super::host::{Dispatch, Host, Root};

    let mut words = [
        0xF40C_0201u32, // s_load_dwordx8 s[8:15], s[2:3], 0
        0xFA00_0000,
        0x7E00_0280, // v_mov_b32 v0, 0
        0x7E02_0280, // v_mov_b32 v1, 0
        0x7E0C_02FF, // v_mov_b32 v6, 0x7f800000
        0x7F80_0000,
        0x3806_0C81, // v_or_b32 v3, 1, v6
        0x7E08_0303, // v_mov_b32 v4, v3
        0x7E0A_0303, // v_mov_b32 v5, v3
        0x7E0C_0303, // v_mov_b32 v6, v3
        0xF020_1F08, // image_store v[3:6], v[0:1], s[8:15] dmask:0xf 2D
        0x0002_0300,
        0xBE84_0380, // s_mov_b32 s4, 0
        0xBE85_0380, // s_mov_b32 s5, 0
    ];
    let texel = [[0.0; 4]; 1];
    let _one = super::valu_tests::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut ran = 0;
    for warp in [false, true] {
        let Ok(host) = Host::new(warp) else { continue };
        for (integer, bits) in [(true, 0x7F80_0000), (false, 0x3F80_0000)] {
            words[5] = bits;
            let before = lower::TEST_PACKED_IMAGE_STORE.replace(true);
            let shader = build(&[TABLE, &words, STORE].concat(), (8, 0));
            lower::TEST_PACKED_IMAGE_STORE.set(before);
            let shader = shader.expect("translates");
            assert!(shader.root_srvs.contains(&super::SLOT_TABLE_STRIDES));
            let (root, pso) = host.compute_pipeline(&shader).unwrap();
            let target = if integer { View::UintTextureUav(1, 1) } else { View::TextureUav(1, 1) };
            let word = if integer { super::VIEW_R32_UINT_UAV } else { 0 };
            let output = host.dispatch(&root, &pso, &Dispatch {
                roots: vec![
                    (0, Root::Constants(vec![0; shader.user_data_dwords().max(1) as usize])),
                    (1, Root::View { srv: true, data: vec![word, 0, 1] }),
                ],
                views: &[target, View::Texture(1, 1, &texel), View::RawUav(2)],
                samplers: &[],
                groups: [1, 1, 1],
            }).unwrap();
            if integer {
                assert_eq!(output[0][0], bits | 1, "WARP {warp}");
            } else {
                assert_eq!(&output[0][..4], &[bits | 1; 4], "WARP {warp}");
            }
        }
        ran += 1;
    }
    assert!(ran > 0, "no SM 6.6 device available");
}

/// A load past the wave's cache (GLC) of a buffer other groups write: its
/// view is globally coherent on the host, as is every access to it.
#[test]
fn a_buffer_loaded_past_the_cache_is_coherent() {
    let program = |load: u32| {
        let words = [
            0x7E04_028Bu32, // v_mov_b32 v2, 11
            0xE070_0008,    // buffer_store_dword v2, off, s[20:23], 0 offset:8
            0x8005_0200,
            load, // buffer_load_dword v3, off, s[20:23], 0 offset:8
            0x8005_0300,
            0x7E08_0503, // v_readfirstlane_b32 s4, v3
            0xBE85_0380, // s_mov_b32 s5, 0
        ];
        build(&[TABLE, &words, STORE].concat(), (8, 0)).expect("translates")
    };
    let (plain, coherent) = (program(0xE030_0008), program(0xE030_C008));
    // the annotations of the store's and the load's handles
    assert_ne!(plain.dxil, coherent.dxil);
    let texel = [[0.0; 4]; 1];
    let views = [
        View::Texture(1, 1, &texel),
        View::Texture(1, 1, &texel),
        View::RawUav(3),
    ];
    for shader in [&plain, &coherent] {
        for (label, got) in run(shader, &views) {
            assert_eq!(got[..3], [11, 0, 11], "{label}");
        }
    }
}

/// A buffer picked from the view heap and read as raw bytes is read at the
/// host's raw twin of its slot, when the host keeps some; an index past the
/// title's slots reads the last twin, not a slot of something else.
#[test]
fn a_picked_buffer_is_read_at_its_raw_twin() {
    let program = |at: u32| {
        let words = [
            0xBE86_0301, // s_mov_b32 s6, s1
            0xBE87_0380, // s_mov_b32 s7, 0
            0xBE8C_03FF, // s_mov_b32 s12, at
            at,
            0xF408_0203, // s_load_dwordx4 s[8:11], s[6:7], s12
            0x1800_0000,
            0xE030_0004, // buffer_load_dword v5, off, s[8:11], 0 offset:4
            0x8002_0500,
            0x7E0A_0505, // v_readfirstlane_b32 s5, v5
            0xBE84_0380, // s_mov_b32 s4, 0
        ];
        [TABLE, &words, STORE].concat()
    };
    let (title, twin, last, texel) = ([1u32, 2, 3, 4], [5u32, 6, 7, 8], [9u32, 10, 11, 12], [[0.0; 4]; 1]);
    let raw = |data| View::Buffer { data, stride: Stride::Raw };
    // (The store goes through the table's third entry: its twin, too.)
    let views = |twins: bool| {
        let uav = |here: bool| if here { View::RawUav(2) } else { View::Texture(1, 1, &texel) };
        [
            View::Texture(1, 1, &texel),
            raw(&title),
            uav(!twins),
            View::Texture(1, 1, &texel),
            View::Texture(1, 1, &texel),
            raw(&twin),
            uav(twins),
            raw(&last),
        ]
    };
    for (first, at, expected) in [(0, 32, 2), (4, 32, 6), (4, 32 * 1000, 10)] {
        super::shader::RAW_VIEWS_HERE.set(Some(first));
        let shader = build(&program(at), (8, 0)).expect("translates");
        super::shader::RAW_VIEWS_HERE.set(None);
        for (label, got) in run(&shader, &views(first != 0)) {
            assert_eq!(got[..2], [0, expected], "{label}: twins from {first}, byte {at}");
        }
    }
}

/// A table's buffer read as raw bytes is read at its raw twin too.
#[test]
fn a_tables_raw_buffer_is_read_at_its_raw_twin() {
    let load = [
        0xF408_0201u32, // s_load_dwordx4 s[8:11], s[2:3], 0
        0xFA00_0000,
        0xE030_0004, // buffer_load_dword v5, off, s[8:11], 0 offset:4
        0x8002_0500,
        0x7E0A_0505, // v_readfirstlane_b32 s5, v5
        0xBE84_0380, // s_mov_b32 s4, 0
    ];
    let words = [TABLE, &load, STORE].concat();
    let (title, twin, texel) = ([1u32, 2, 3, 4], [5u32, 6, 7, 8], [[0.0; 4]; 1]);
    let raw = |data| View::Buffer { data, stride: Stride::Raw };
    super::shader::RAW_VIEWS_HERE.set(Some(4));
    let shader = build(&words, (4, 0)).expect("translates");
    super::shader::RAW_VIEWS_HERE.set(None);
    let other = || View::Texture(1, 1, &texel);
    let views = [raw(&title), other(), other(), other(), raw(&twin), other(), View::RawUav(2)];
    for (label, got) in run(&shader, &views) {
        assert_eq!(got[..2], [0, 6], "{label}");
    }
}
