# Stylus Flash Loan Aggregator

Gas-optimized flash loan arbitrage aggregator built on **Arbitrum Stylus** in Rust.
Borrows from Aave V3 or Balancer, executes multi-hop DEX swaps, and repays —
all atomically in a single transaction with built-in MEV protection.

## Features

- **Multi-provider flash loans** — Aave V3 (5 bps fee) and Balancer (0 bps)
- **Multi-hop execution** — chain N swaps across any Uniswap-V2-compatible DEX
- **MEV-resilient** — per-hop slippage guards + global `min_profit` revert threshold
- **Gas-efficient** — `no_std` fixed-point math compiled to WASM via Stylus (40-70% cheaper than Solidity)
- **Off-chain simulator** — Python script queries live reserves and predicts profit before submission

## Quick Start

```bash
# Build
cargo build --release --target wasm32-unknown-unknown

# Test
cargo test

# Simulate
cd scripts && pip install -r requirements.txt
python simulate.py --rpc https://arb1.arbitrum.io/rpc --amount 1.0
```

## Project Structure

```
src/
├── lib.rs          Contract entrypoint, flash-loan callbacks, profitability enforcement
├── types.rs        FlashLoanProvider, SwapHop, ArbRoute, fee constants
├── math.rs         WAD arithmetic, constant-product formula, multi-hop simulation
├── interfaces.rs   Solidity ABI bindings (ERC-20, Aave, Balancer, Uniswap V2)
└── executor.rs     Multi-hop swap execution with per-hop approve + swap + log

scripts/
├── simulate.py     Off-chain arbitrage profitability simulator
└── requirements.txt

tests/
└── arb_test.rs     Integration tests: fees, math, encoding, full arb scenarios
```

See [ARCHITECTURE.md](ARCHITECTURE.md) for deep technical details.

## License

MIT
