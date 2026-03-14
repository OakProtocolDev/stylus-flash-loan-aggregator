//! Multi-hop swap execution engine.
//!
//! Chains arbitrary DEX swaps while enforcing per-hop slippage
//! guards. Each hop is an external `swapExactTokensForTokens` call
//! through a Uniswap-V2-compatible router.

use alloc::vec;
use alloy_primitives::{Address, U256};
use alloy_sol_types::SolCall;
use stylus_sdk::{block, call::RawCall};

use crate::interfaces::{IERC20, IUniswapV2Router};
use crate::types::SwapHop;

/// Approve `spender` to spend `amount` of `token` from this contract.
///
/// Reverts on failure so callers never proceed with a stale allowance.
fn safe_approve(token: Address, spender: Address, amount: U256) {
    let calldata = IERC20::approveCall { spender, amount }.abi_encode();

    let result = RawCall::new().call(token, &calldata);
    assert!(result.is_ok(), "FlashAggregator: approve failed");
}

/// Execute a single swap leg through a Uniswap-V2-style router.
///
/// Returns the actual amount received for `token_out`.
fn execute_single_swap(hop: &SwapHop, amount_in: U256, recipient: Address) -> U256 {
    safe_approve(hop.token_in, hop.dex_router, amount_in);

    let path = vec![hop.token_in, hop.token_out];
    let deadline = U256::from(block::timestamp()) + U256::from(300u64);

    let calldata = IUniswapV2Router::swapExactTokensForTokensCall {
        amountIn: amount_in,
        amountOutMin: hop.min_amount_out,
        path,
        to: recipient,
        deadline,
    }
    .abi_encode();

    let result = RawCall::new()
        .call(hop.dex_router, &calldata)
        .expect("FlashAggregator: swap failed");

    let amounts =
        IUniswapV2Router::swapExactTokensForTokensCall::abi_decode_returns(&result, true)
            .expect("FlashAggregator: decode swap result failed")
            .amounts;

    *amounts.last().expect("FlashAggregator: empty amounts array")
}

/// Read the current balance of `token` held by `owner`.
pub fn balance_of(token: Address, owner: Address) -> U256 {
    let calldata = IERC20::balanceOfCall { account: owner }.abi_encode();

    let result = RawCall::new()
        .call(token, &calldata)
        .expect("FlashAggregator: balanceOf failed");

    IERC20::balanceOfCall::abi_decode_returns(&result, true)
        .expect("FlashAggregator: decode balanceOf failed")
        ._0
}

/// Transfer `amount` of `token` from this contract to `to`.
pub fn safe_transfer(token: Address, to: Address, amount: U256) {
    let calldata = IERC20::transferCall { to, amount }.abi_encode();

    let result = RawCall::new().call(token, &calldata);
    assert!(result.is_ok(), "FlashAggregator: transfer failed");
}

/// Chain-execute all hops in sequence.
///
/// The output of each hop becomes the input of the next.
/// `self_address` is used as the recipient for all hops;
/// the final output remains in this contract for repayment + profit sweep.
///
/// Returns the final output amount.
pub fn execute_multihop(hops: &[SwapHop], initial_amount: U256, self_address: Address) -> U256 {
    assert!(!hops.is_empty(), "FlashAggregator: empty hop list");

    let mut current_amount = initial_amount;

    for hop in hops.iter() {
        current_amount = execute_single_swap(hop, current_amount, self_address);
    }

    current_amount
}
