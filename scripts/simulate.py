#!/usr/bin/env python3
"""
Flash Loan Arbitrage Simulator
===============================

Queries real-time reserves from Uniswap-V2-style DEX pairs on Arbitrum
and calculates expected profit for a multi-hop route **before** sending
any on-chain transaction.

Usage:
    python scripts/simulate.py --rpc <ARBITRUM_RPC_URL>

Dependencies:
    pip install web3 rich
"""

from __future__ import annotations

import argparse
import json
import sys
from dataclasses import dataclass
from typing import Optional

from web3 import Web3
from rich.console import Console
from rich.table import Table

console = Console()

# ---------------------------------------------------------------------------
# ABI fragments (only what we need)
# ---------------------------------------------------------------------------

PAIR_ABI = json.loads(
    """[
    {
        "inputs": [],
        "name": "getReserves",
        "outputs": [
            {"internalType": "uint112", "name": "reserve0", "type": "uint112"},
            {"internalType": "uint112", "name": "reserve1", "type": "uint112"},
            {"internalType": "uint32",  "name": "blockTimestampLast", "type": "uint32"}
        ],
        "stateMutability": "view",
        "type": "function"
    },
    {
        "inputs": [],
        "name": "token0",
        "outputs": [{"internalType": "address", "name": "", "type": "address"}],
        "stateMutability": "view",
        "type": "function"
    },
    {
        "inputs": [],
        "name": "token1",
        "outputs": [{"internalType": "address", "name": "", "type": "address"}],
        "stateMutability": "view",
        "type": "function"
    }
]"""
)

ERC20_ABI = json.loads(
    """[
    {
        "inputs": [],
        "name": "decimals",
        "outputs": [{"internalType": "uint8", "name": "", "type": "uint8"}],
        "stateMutability": "view",
        "type": "function"
    },
    {
        "inputs": [],
        "name": "symbol",
        "outputs": [{"internalType": "string", "name": "", "type": "string"}],
        "stateMutability": "view",
        "type": "function"
    }
]"""
)

# ---------------------------------------------------------------------------
# Known Arbitrum addresses (mainnet)
# ---------------------------------------------------------------------------

# Sushiswap & Camelot pair examples on Arbitrum
WELL_KNOWN_PAIRS = {
    "SushiSwap WETH/USDC": "0x905dfCD5649217c42684f23958568e533C711Aa3",
    "Camelot  WETH/USDC": "0x84652bb2539513BAf36e225c930Fdd8eaa63CE27",
}

AAVE_V3_FLASH_FEE_BPS = 5
BALANCER_FLASH_FEE_BPS = 0
BPS_DENOM = 10_000

# ---------------------------------------------------------------------------
# Core math (mirrors src/math.rs)
# ---------------------------------------------------------------------------


def get_amount_out(amount_in: int, reserve_in: int, reserve_out: int) -> int:
    """Uniswap V2 constant-product output after 0.3% fee."""
    amount_in_with_fee = amount_in * 997
    numerator = amount_in_with_fee * reserve_out
    denominator = reserve_in * 1000 + amount_in_with_fee
    return numerator // denominator


def flash_fee(amount: int, bps: int) -> int:
    return amount * bps // BPS_DENOM


def simulate_route(amount_in: int, reserves: list[tuple[int, int]]) -> int:
    current = amount_in
    for r_in, r_out in reserves:
        current = get_amount_out(current, r_in, r_out)
    return current


# ---------------------------------------------------------------------------
# Data classes
# ---------------------------------------------------------------------------


@dataclass
class PairSnapshot:
    name: str
    address: str
    token0: str
    token1: str
    reserve0: int
    reserve1: int


@dataclass
class SimResult:
    borrow_amount: int
    flash_fee: int
    final_amount: int
    net_profit: int
    profitable: bool


# ---------------------------------------------------------------------------
# Chain queries
# ---------------------------------------------------------------------------


def fetch_pair_snapshot(w3: Web3, name: str, pair_addr: str) -> PairSnapshot:
    pair = w3.eth.contract(address=Web3.to_checksum_address(pair_addr), abi=PAIR_ABI)
    reserves = pair.functions.getReserves().call()
    t0 = pair.functions.token0().call()
    t1 = pair.functions.token1().call()
    return PairSnapshot(
        name=name,
        address=pair_addr,
        token0=t0,
        token1=t1,
        reserve0=reserves[0],
        reserve1=reserves[1],
    )


def fetch_token_symbol(w3: Web3, addr: str) -> str:
    try:
        tok = w3.eth.contract(address=Web3.to_checksum_address(addr), abi=ERC20_ABI)
        return tok.functions.symbol().call()
    except Exception:
        return addr[:10] + "..."


# ---------------------------------------------------------------------------
# Simulation
# ---------------------------------------------------------------------------


def run_simulation(
    borrow_amount: int,
    reserves_forward: list[tuple[int, int]],
    reserves_reverse: list[tuple[int, int]],
    fee_bps: int,
) -> SimResult:
    """
    Simulate a round-trip arb: borrow → swap forward → swap reverse → repay.
    """
    mid = simulate_route(borrow_amount, reserves_forward)
    final = simulate_route(mid, reserves_reverse)

    fee = flash_fee(borrow_amount, fee_bps)
    total_repay = borrow_amount + fee
    net = final - total_repay if final > total_repay else -(total_repay - final)

    return SimResult(
        borrow_amount=borrow_amount,
        flash_fee=fee,
        final_amount=final,
        net_profit=net,
        profitable=net > 0,
    )


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def main() -> None:
    parser = argparse.ArgumentParser(description="Flash Loan Arbitrage Simulator")
    parser.add_argument(
        "--rpc",
        default="https://arb1.arbitrum.io/rpc",
        help="Arbitrum RPC endpoint",
    )
    parser.add_argument(
        "--amount",
        type=float,
        default=1.0,
        help="Borrow amount in ETH (default: 1.0)",
    )
    parser.add_argument(
        "--fee-bps",
        type=int,
        default=AAVE_V3_FLASH_FEE_BPS,
        help=f"Flash loan fee in bps (default: {AAVE_V3_FLASH_FEE_BPS})",
    )
    args = parser.parse_args()

    w3 = Web3(Web3.HTTPProvider(args.rpc))
    if not w3.is_connected():
        console.print("[bold red]ERROR:[/] Cannot connect to RPC", args.rpc)
        sys.exit(1)

    console.print(f"[bold green]Connected[/] to chain ID {w3.eth.chain_id}")

    borrow_amount_wei = int(args.amount * 1e18)

    snapshots: list[PairSnapshot] = []
    for name, addr in WELL_KNOWN_PAIRS.items():
        try:
            snap = fetch_pair_snapshot(w3, name, addr)
            snapshots.append(snap)
            console.print(f"  [cyan]{name}[/]: r0={snap.reserve0}, r1={snap.reserve1}")
        except Exception as exc:
            console.print(f"  [yellow]WARN[/] {name}: {exc}")

    if len(snapshots) < 2:
        console.print("[bold red]Need at least 2 pair snapshots to simulate arb[/]")
        sys.exit(1)

    p1, p2 = snapshots[0], snapshots[1]

    forward = [(p1.reserve0, p1.reserve1)]
    reverse = [(p2.reserve1, p2.reserve0)]

    result = run_simulation(borrow_amount_wei, forward, reverse, args.fee_bps)

    table = Table(title="Arbitrage Simulation Result")
    table.add_column("Metric", style="cyan")
    table.add_column("Value", style="green")

    table.add_row("Borrow Amount", f"{result.borrow_amount / 1e18:.6f} ETH")
    table.add_row("Flash Fee", f"{result.flash_fee / 1e18:.6f} ETH")
    table.add_row("Final Amount", f"{result.final_amount / 1e18:.6f} ETH")
    table.add_row("Net Profit", f"{result.net_profit / 1e18:.6f} ETH")
    table.add_row(
        "Profitable?",
        "[bold green]YES[/]" if result.profitable else "[bold red]NO[/]",
    )

    console.print(table)

    if result.profitable:
        console.print(
            "\n[bold green]>>> Route is profitable. Safe to submit on-chain.[/]"
        )
    else:
        console.print(
            "\n[bold red]>>> Route is NOT profitable. Transaction would revert.[/]"
        )


if __name__ == "__main__":
    main()
