#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != Linux ]]; then
  echo "tc netem requires Linux" >&2
  exit 1
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cargo build --manifest-path "$ROOT/Cargo.toml" --release --bin netem_roundtrip

losses=("$@")
if [[ ${#losses[@]} -eq 0 ]]; then
  losses=(0 25 50 65)
fi

for loss in "${losses[@]}"; do
  echo "loss=${loss}%"
  sudo unshare --net -- bash -euc '
    ip link set lo up
    tc qdisc add dev lo root netem loss "$1%"
    "$2"
  ' -- "$loss" "$ROOT/target/release/netem_roundtrip"
done
