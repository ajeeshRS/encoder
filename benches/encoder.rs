use {
    constellation_encoder::{ConstellationEncoder, EncoderParams, ReedSolomonCache},
    criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main},
    std::hint::black_box,
};

fn test_data(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i.wrapping_mul(31) ^ (i >> 3)) as u8)
        .collect()
}

fn geometries() -> [(String, EncoderParams); 5] {
    [
        ("agave-32+32".into(), EncoderParams::AGAVE_FEC),
        ("constellation-64+192".into(), EncoderParams::CONSTELLATION),
        (
            "constellation-64+128".into(),
            EncoderParams {
                parity_pshreds: 128,
                ..EncoderParams::CONSTELLATION
            },
        ),
        (
            "constellation-96+160".into(),
            EncoderParams {
                data_pshreds: 96,
                parity_pshreds: 160,
                ..EncoderParams::CONSTELLATION
            },
        ),
        (
            "constellation-128+128".into(),
            EncoderParams {
                data_pshreds: 128,
                parity_pshreds: 128,
                ..EncoderParams::CONSTELLATION
            },
        ),
    ]
}

fn bench_encode(c: &mut Criterion) {
    let cache = ReedSolomonCache::default();
    let mut group = c.benchmark_group("encode_pslice");
    for (name, params) in geometries() {
        let encoder = ConstellationEncoder::new(params, &cache).unwrap();
        let pslice = test_data(params.max_pslice_size());
        group.throughput(Throughput::Bytes(pslice.len() as u64));
        group.bench_with_input(
            BenchmarkId::new(name, pslice.len()),
            &pslice,
            |b, pslice| {
                b.iter(|| black_box(encoder.encode(black_box(pslice)).unwrap()));
            },
        );
    }
    group.finish();
}

fn bench_recover(c: &mut Criterion) {
    let cache = ReedSolomonCache::default();
    let mut group = c.benchmark_group("recover_pslice");
    for (name, params) in geometries() {
        let encoder = ConstellationEncoder::new(params, &cache).unwrap();
        let encoded = encoder
            .encode(&test_data(params.max_pslice_size()))
            .unwrap();
        for missing in [1, params.parity_pshreds / 2, params.parity_pshreds] {
            let mut pshreds: Vec<_> = encoded.pshreds.iter().cloned().map(Some).collect();
            for i in 0..missing {
                pshreds[i * params.total_pshreds() / missing] = None;
            }
            group.throughput(Throughput::Bytes(encoded.original_len as u64));
            group.bench_function(BenchmarkId::new(&name, format!("missing-{missing}")), |b| {
                b.iter(|| {
                    black_box(
                        encoder
                            .decode(encoded.original_len, pshreds.clone())
                            .unwrap(),
                    )
                });
            });
        }
    }
    group.finish();
}

criterion_group!(benches, bench_encode, bench_recover);
criterion_main!(benches);
