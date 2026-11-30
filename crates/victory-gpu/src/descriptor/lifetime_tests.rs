use super::*;
use windows::Win32::Foundation::HANDLE;
use windows::core::{Interface, s};

#[test]
fn gpu_reads_descriptor_tables_from_multiple_in_flight_recordings() {
    const SUBMISSIONS: u32 = 3;
    const WORKERS: u32 = 4;
    const TABLES: u32 = 128;
    const WIDTH: u32 = 8;
    const WORDS: u32 = TABLES * WIDTH;

    let host = host().expect("D3D12 GPU");
    let device = &host.device;
    let heap = HostHeap::new(false, 16).expect("shader-visible view heap");
    let (upload, upload_ptr) = host.upload_buffer(u64::from(WORDS * SUBMISSIONS) * 16).unwrap();
    let (output, output_ptr) = host.shared_buffer(u64::from(WORDS * SUBMISSIONS) * 4).unwrap();
    let pattern = |i: u32| i.wrapping_mul(0x9e37_79b9) ^ 0x5654_5935;
    // SAFETY: both mappings are live, and the GPU is still idle for these buffers.
    unsafe {
        for i in 0..WORDS * SUBMISSIONS {
            upload_ptr.add(i as usize * 16).cast::<u32>().write(pattern(i));
            output_ptr.add(i as usize * 4).cast::<u32>().write(0);
        }
    }

    let srv = D3D12_DESCRIPTOR_RANGE1 {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: WIDTH,
        OffsetInDescriptorsFromTableStart: 0,
        ..Default::default()
    };
    let params = [
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 { NumDescriptorRanges: 1, pDescriptorRanges: &srv },
            },
            ..Default::default()
        },
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
            Anonymous: D3D12_ROOT_PARAMETER1_0 { Descriptor: D3D12_ROOT_DESCRIPTOR1::default() },
            ..Default::default()
        },
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS { Num32BitValues: 1, ..Default::default() },
            },
            ..Default::default()
        },
    ];
    let (root, _) = crate::pipeline::host::root_signature(device, &params, &[], true).unwrap();
    let source = "
        ByteAddressBuffer inputs[8] : register(t0);
        RWByteAddressBuffer output : register(u0);
        cbuffer Offset : register(b0) { uint base; }
        [numthreads(1, 1, 1)] void main() {
            [unroll] for (uint i = 0; i < 8; ++i) {
                output.Store((base + i) * 4, inputs[i].Load(0));
            }
        }";
    let code = crate::host::compile(source, s!("main"), s!("cs_5_1")).unwrap();
    // SAFETY: the description borrows the live root signature and bytecode.
    let pso: ID3D12PipelineState = unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        }).unwrap()
    };
    let mut recordings = Vec::new();
    for submission in 0..SUBMISSIONS {
        let tables = std::thread::scope(|scope| {
            let writers: Vec<_> = (0..WORKERS).map(|worker| {
                let (heap, upload) = (&heap, &upload);
                scope.spawn(move || {
                    (worker..TABLES).step_by(WORKERS as usize).map(|table| {
                        let range = heap.dynamic(WIDTH).unwrap();
                        let base = submission * WORDS + table * WIDTH;
                        for lane in 0..WIDTH {
                            heap.raw_at(range.first + lane, upload, u64::from(base + lane) * 16, 4);
                        }
                        (range, base)
                    }).collect::<Vec<_>>()
                })
            }).collect();
            writers.into_iter().flat_map(|writer| writer.join().unwrap()).collect::<Vec<_>>()
        });
        // SAFETY: recording uses live allocators, descriptors, and buffers.
        let (allocator, list) = unsafe {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, &pso).unwrap();
            list.SetComputeRootSignature(&root);
            list.SetDescriptorHeaps(&[Some(heap.heap.clone())]);
            list.SetComputeRootUnorderedAccessView(1, output.GetGPUVirtualAddress());
            for &(range, base) in &tables {
                list.SetComputeRootDescriptorTable(0, heap.gpu_handle(range.first));
                list.SetComputeRoot32BitConstant(2, base, 0);
                list.Dispatch(1, 1, 1);
            }
            list.Close().unwrap();
            (allocator, list.cast::<ID3D12CommandList>().unwrap())
        };
        recordings.push((allocator, list, tables));
    }

    let rest = heap.free.load(Ordering::Relaxed);
    let filler = heap.dynamic(rest).unwrap();
    let first = recordings[0].2[0].0;
    // SAFETY: the gate delays real queue work. All recordings and data stay
    // live until the submission fence has signalled.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let done: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        queue.Wait(&gate, 1).unwrap();
        for (i, (_, list, _)) in recordings.iter().enumerate() {
            queue.ExecuteCommandLists(&[Some(list.clone())]);
            queue.Signal(&done, i as u64 + 1).unwrap();
        }
        let pending = done.GetCompletedValue();
        let no_room = heap.dynamic(1).is_none();
        gate.Signal(1).unwrap();
        for (i, (_, _, tables)) in recordings.iter().enumerate() {
            done.SetEventOnCompletion(i as u64 + 1, HANDLE::default()).unwrap();
            let ranges: Vec<_> = tables.iter().map(|(range, _)| *range).collect();
            let mut owners = Vec::new();
            heap.return_slots(heap.id(), &ranges, Some(&mut owners));
            assert_eq!(owners.len(), WORDS as usize);
        }
        assert_eq!(pending, 0);
        assert!(no_room);
        let actual = std::slice::from_raw_parts(output_ptr.cast::<u32>(), (WORDS * SUBMISSIONS) as usize);
        assert!(actual.iter().copied().eq((0..WORDS * SUBMISSIONS).map(pattern)), "GPU descriptor loads differ");
        device.GetDeviceRemovedReason().unwrap();
    }
    let reused = heap.dynamic(WIDTH).unwrap();
    assert!(reused.first <= first.first + WORDS * SUBMISSIONS);
    let left = heap.free.load(Ordering::Relaxed);
    heap.release_many(heap.id(), &[first]);
    assert_eq!(heap.free.load(Ordering::Relaxed), left);
    heap.release_many(heap.id(), &[reused, filler]);
    assert_eq!(heap.free.load(Ordering::Relaxed), heap.dynamic);
}
