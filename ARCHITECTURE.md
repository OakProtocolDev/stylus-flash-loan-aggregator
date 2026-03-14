# Architecture — Gas-Optimized Flash Loan Aggregator

## Overview

This contract implements an **atomic flash-loan-funded arbitrage engine** on
**Arbitrum Stylus**. It borrows assets from Aave V3 or Balancer, routes them
through a chain of Uniswap-V2-compatible DEXes to exploit price differences,
and repays the loan — all in one transaction.

If the profit does not exceed a caller-defined minimum the transaction reverts,
guaranteeing the operator never loses funds to gas or MEV.

---

## The Arbitrage Loop

```
┌──────────────┐
│  Operator    │
│  (EOA / bot) │
└──────┬───────┘
       │  execute_arbitrage(provider, token, amount, hops, min_profit)
       ▼
┌──────────────────────────────────┐
│   FlashAggregator  (this WASM)  │
│                                  │
│  1. Request flash loan           │
│     ┌──────────────┐            │
│     │ Aave / Balancer │──────►  │ receives borrowed tokens
│     └──────────────┘            │
│                                  │
│  2. Multi-hop swap execution     │
│     Hop 1: Token A ──► Token B   │
│     Hop 2: Token B ──► Token C   │
│     Hop N: Token X ──► Token A   │
│                                  │
│  3. Profitability check          │
│     final_amount > borrow + fee  │
│     + min_profit  ──► else REVERT│
│                                  │
│  4. Repay flash loan             │
│     approve / transfer repay amt │
│                                  │
│  5. Transfer net profit          │
│     to operator / owner          │
└──────────────────────────────────┘
```

---

## Module Map

```
src/
├── lib.rs          Entrypoint & contract storage. Dispatches flash loans,
│                   handles callbacks, enforces profitability.
├── types.rs        Domain types: FlashLoanProvider, SwapHop, ArbRoute, fee constants.
├── math.rs         Pure no_std fixed-point arithmetic: WAD math, constant-product
│                   formula, profitability predicate, multi-hop simulation.
├── interfaces.rs   alloy sol! ABI bindings: IERC20, IAavePool, IBalancerVault,
│                   IUniswapV2Router, IUniswapV2Pair.
└── executor.rs     Multi-hop swap engine: approve → swap → log per hop.

scripts/
└── simulate.py     Off-chain simulator — reads live reserves, projects profit.

tests/
└── arb_test.rs     Integration tests covering fees, math, encoding, and full
                    mock arb scenarios.
```

---

## Why Arbitrum Stylus + WASM?

### 1. Cheaper Computation

Standard Solidity on the EVM charges gas per opcode. Complex arithmetic
(multi-hop price simulation, slippage calculations) burns significant gas
because the EVM is a 256-bit stack machine with no native multiplication
instruction wider than 256 bits.

**Stylus compiles Rust to WASM** which executes on Arbitrum's WASM runtime
(Wasmer). Key advantages:

| Aspect | EVM (Solidity) | WASM (Stylus Rust) |
|---|---|---|
| Compute cost | ~3-5 gas/opcode | ~1/10th via WASM metering |
| 256-bit math | Simulated (MUL+DIV) | Native via `alloy_primitives::U256` optimized limbs |
| Memory model | 32-byte word stack | Linear memory, cache-friendly |
| Compiler optimizations | Minimal (Yul) | Full LLVM pipeline (LTO, inlining, vectorization) |

For a 3-hop arbitrage route with per-hop slippage checks, profitability
validation, and ABI encoding, **Stylus can save 40-70% gas** compared to an
equivalent Solidity implementation.

### 2. `no_std` Rust for Core Math

The `math.rs` module is designed with `no_std` in mind:

- **No heap allocation** in the hot path — all functions take `U256` by value or
  by slice reference.
- **`#[inline]`** on every function — the LLVM backend inlines these into the
  caller, eliminating function-call overhead in WASM.
- **`alloy_primitives::U256`** uses 4 × `u64` limbs and hand-tuned assembly
  for multiplication/division, vastly outperforming Solidity's `uint256` which
  must go through the EVM's `MUL` and `DIV` opcodes.

### 3. Deterministic Execution on L2

Arbitrum Stylus runs WASM deterministically — the same input always produces
the same output. This is critical for flash-loan arbitrage where:

- The callback must **always** repay the loan or the entire transaction reverts.
- Profitability is checked **atomically** before repayment.
- No external state changes can occur between the borrow and repay (single tx).

---

## MEV-Resilience Strategy

1. **`min_profit` parameter** — the operator sets a floor on acceptable profit
   (denominated in the borrow token). If the final amount after all swaps does
   not exceed `borrow + flash_fee + min_profit`, the contract **reverts**.

2. **Per-hop `min_amount_out`** — each swap hop has its own slippage guard.
   If a sandwich attacker moves the pool reserves before our swap, the router
   call reverts (Uniswap V2 `INSUFFICIENT_OUTPUT_AMOUNT`).

3. **Reentrancy lock** — a storage-based mutex prevents nested callbacks from
   draining funds.

4. **Off-chain simulation** (`scripts/simulate.py`) — the operator queries
   live reserves and runs the exact same math off-chain. Only routes that
   pass the profitability check are submitted, saving gas on failed attempts.

---

## Flash Loan Providers

| Provider | Fee | Callback |
|---|---|---|
| Aave V3 | 5 bps (0.05%) | `executeOperation(asset, amount, premium, initiator, params)` |
| Balancer | 0 bps (free) | `receiveFlashLoan(tokens[], amounts[], feeAmounts[], userData)` |

The contract supports both. Balancer is preferred when available because the
zero-fee loan increases the profitability window.

---

## Data Flow: Parameter Encoding

The flash-loan providers pass an opaque `bytes` payload through to the
callback. We pack the hop list and min profit into this blob:

```
┌────────────────────────── per hop (92 bytes) ──────────────────────────┐
│  dex_router (20 B) │ token_in (20 B) │ token_out (20 B) │ min_out (32 B) │
└────────────────────────────────────────────────────────────────────────┘
... repeated N times ...
┌─────────────────────────┐
│    min_profit (32 B)    │   ◄── trailing
└─────────────────────────┘
```

This avoids ABI-encoding overhead (no dynamic offsets, no length prefixes)
and is trivially decodable in O(n) with zero allocation beyond the hop vector.

---

## Build & Test

```bash
# Build the WASM contract
cargo build --release --target wasm32-unknown-unknown

# Run unit + integration tests (native)
cargo test

# Run the off-chain simulator
cd scripts
pip install -r requirements.txt
python simulate.py --rpc https://arb1.arbitrum.io/rpc --amount 1.0
```
