# Constellation Reed-Solomon encoder

Parameterised `reed-solomon-erasure` encoder for Constellation pslices and pshreds.

| Geometry | Data | Parity | Total | Recovery threshold |
|---|---:|---:|---:|---:|
| Current Agave FEC set | 32 | 32 | 64 | 32 |
| Constellation default | 64 | 192 | 256 | 64 |

The `ReedSolomonCache` follows Agave's `ledger/src/shredder.rs`: it keys entries by
`(data_shards, parity_shards)`, uses an LRU under `RwLock`, and initializes each
`Arc<ReedSolomon>` once outside the cache lock.

## Correctness

```sh
cargo test --offline
```

Tests encode a pslice, erase mixed data/parity pshreds, decode, and compare every
recovered byte with the original. The boundary test recovers after losing 192 of
256 pshreds; losing 193 is rejected.

## Linux `tc netem` attester-loss run

```sh
./scripts/run-netem.sh
./scripts/run-netem.sh 0 25 50 65
```

The script runs each case in an isolated Linux network namespace, applies loss to
loopback, sends one UDP pshred per attester, decodes received pshreds, and fails if
the recovered pslice differs. It requires `iproute2`, `util-linux`, and `sudo`.

## Benchmarks

```sh
cargo bench --offline --bench encoder
```

The Criterion layout extends PR #5695's encode/recover split with Agave `32+32`,
Constellation `64+192`, and alternative `64+128`, `96+160`, and `128+128`
geometries. Recovery cases erase one, half the parity budget, and the full parity
budget.

