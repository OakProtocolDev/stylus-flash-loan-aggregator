//! Gas-efficient fixed-point arithmetic for price calculations.
//!
//! All helpers are `#[inline]` and operate purely on `U256` —
//! no heap allocation, no floating point, no std dependency.

use alloy_primitives::U256;

/// 18-decimal fixed-point scaling factor (1e18).
const WAD: U256 = U256::from_limbs([1_000_000_000_000_000_000, 0, 0, 0]);

/// Multiply two WAD-scaled values: `(a * b) / 1e18`.
///
/// Rounds toward zero. Caller must ensure the intermediate product
/// does not exceed 2^256 — which is safe for token amounts < ~1e59.
#[inline]
pub fn wad_mul(a: U256, b: U256) -> U256 {
    a * b / WAD
}

/// Divide two WAD-scaled values: `(a * 1e18) / b`.
///
/// Reverts on division-by-zero (U256 panics in debug, wraps in release).
#[inline]
pub fn wad_div(a: U256, b: U256) -> U256 {
    a * WAD / b
}

/// Given an input amount and a Uniswap-V2-style constant-product pool,
/// return the output amount after the 0.3 % fee.
///
/// `amount_out = (amount_in * 997 * reserve_out) / (reserve_in * 1000 + amount_in * 997)`
#[inline]
pub fn get_amount_out(amount_in: U256, reserve_in: U256, reserve_out: U256) -> U256 {
    let amount_in_with_fee = amount_in * U256::from(997);
    let numerator = amount_in_with_fee * reserve_out;
    let denominator = reserve_in * U256::from(1000) + amount_in_with_fee;
    numerator / denominator
}

/// Checks whether executing the full route would be profitable after
/// subtracting the flash-loan fee and a caller-defined gas budget.
///
/// Returns `Some(net_profit)` or `None` if the trade is not worth executing.
#[inline]
pub fn check_profitability(
    final_amount: U256,
    borrowed: U256,
    flash_fee: U256,
    min_profit: U256,
) -> Option<U256> {
    let total_repay = borrowed + flash_fee;
    if final_amount <= total_repay {
        return None;
    }
    let net = final_amount - total_repay;
    if net < min_profit {
        return None;
    }
    Some(net)
}

/// Simulate a chain of constant-product swaps through `reserves`.
///
/// Each element is `(reserve_in, reserve_out)` for the corresponding hop.
/// Returns the final output amount.
#[inline]
pub fn simulate_multihop(amount_in: U256, reserves: &[(U256, U256)]) -> U256 {
    let mut current = amount_in;
    for &(r_in, r_out) in reserves {
        current = get_amount_out(current, r_in, r_out);
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wad_mul_identity() {
        let one = WAD;
        let two = WAD * U256::from(2);
        assert_eq!(wad_mul(two, one), two);
    }

    #[test]
    fn wad_div_identity() {
        let one = WAD;
        let two = WAD * U256::from(2);
        assert_eq!(wad_div(two, one), two);
    }

    #[test]
    fn constant_product_basic() {
        let r_in = U256::from(1_000_000u64) * WAD;
        let r_out = U256::from(2_000_000u64) * WAD;
        let amt_in = U256::from(1_000u64) * WAD;
        let amt_out = get_amount_out(amt_in, r_in, r_out);
        assert!(amt_out > U256::ZERO);
        assert!(amt_out < U256::from(2_000u64) * WAD);
    }

    #[test]
    fn profitability_none_on_loss() {
        let borrowed = U256::from(1000u64);
        let fee = U256::from(5u64);
        let final_amount = U256::from(1004u64);
        let min_profit = U256::from(1u64);
        assert!(check_profitability(final_amount, borrowed, fee, min_profit).is_none());
    }

    #[test]
    fn profitability_some_on_gain() {
        let borrowed = U256::from(1000u64);
        let fee = U256::from(5u64);
        let final_amount = U256::from(1020u64);
        let min_profit = U256::from(10u64);
        let net = check_profitability(final_amount, borrowed, fee, min_profit).unwrap();
        assert_eq!(net, U256::from(15u64));
    }

    #[test]
    fn multihop_two_pools() {
        let amt = U256::from(1_000u64) * WAD;
        let reserves = vec![
            (U256::from(500_000u64) * WAD, U256::from(500_000u64) * WAD),
            (U256::from(500_000u64) * WAD, U256::from(500_000u64) * WAD),
        ];
        let out = simulate_multihop(amt, &reserves);
        assert!(out > U256::ZERO);
        assert!(out < amt);
    }
}
