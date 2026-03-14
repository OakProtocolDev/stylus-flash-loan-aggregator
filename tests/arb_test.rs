//! Integration tests for the Flash Loan Aggregator.
//!
//! These tests exercise the pure-logic paths of the contract:
//! profitability checks, parameter encoding/decoding, fee math,
//! and the multi-hop simulation without requiring a live chain.

use alloy_primitives::{Address, U256};
use stylus_flash_loan_aggregator::math::{
    check_profitability, get_amount_out, simulate_multihop, wad_div, wad_mul,
};
use stylus_flash_loan_aggregator::types::fees::{flash_fee, AAVE_V3_FEE_BPS, BALANCER_FEE_BPS};
use stylus_flash_loan_aggregator::types::SwapHop;

const WAD: U256 = U256::from_limbs([1_000_000_000_000_000_000, 0, 0, 0]);

// -----------------------------------------------------------------------
// Fee calculation
// -----------------------------------------------------------------------

#[test]
fn aave_fee_on_1000_tokens() {
    let amount = U256::from(1_000u64) * WAD;
    let fee = flash_fee(amount, AAVE_V3_FEE_BPS);
    let expected = U256::from(500_000_000_000_000_000u64); // 0.05% of 1000 = 0.5
    assert_eq!(fee, expected);
}

#[test]
fn balancer_fee_is_zero() {
    let amount = U256::from(999_999u64) * WAD;
    let fee = flash_fee(amount, BALANCER_FEE_BPS);
    assert_eq!(fee, U256::ZERO);
}

// -----------------------------------------------------------------------
// WAD arithmetic
// -----------------------------------------------------------------------

#[test]
fn wad_mul_commutative() {
    let a = U256::from(3u64) * WAD;
    let b = U256::from(7u64) * WAD;
    assert_eq!(wad_mul(a, b), wad_mul(b, a));
}

#[test]
fn wad_div_inverse() {
    let a = U256::from(10u64) * WAD;
    let b = U256::from(5u64) * WAD;
    let result = wad_div(a, b);
    assert_eq!(result, U256::from(2u64) * WAD);
}

// -----------------------------------------------------------------------
// Constant-product swap
// -----------------------------------------------------------------------

#[test]
fn swap_output_less_than_input_for_equal_reserves() {
    let reserve = U256::from(1_000_000u64) * WAD;
    let input = U256::from(1_000u64) * WAD;
    let output = get_amount_out(input, reserve, reserve);
    assert!(output < input, "0.3% fee should reduce output");
    assert!(output > U256::ZERO);
}

#[test]
fn swap_output_increases_with_deeper_liquidity() {
    let input = U256::from(1_000u64) * WAD;
    let small_pool = U256::from(10_000u64) * WAD;
    let large_pool = U256::from(10_000_000u64) * WAD;

    let out_small = get_amount_out(input, small_pool, small_pool);
    let out_large = get_amount_out(input, large_pool, large_pool);
    assert!(
        out_large > out_small,
        "Deeper pool should have less price impact"
    );
}

// -----------------------------------------------------------------------
// Multi-hop simulation
// -----------------------------------------------------------------------

#[test]
fn two_hop_round_trip_has_slippage() {
    let amount = U256::from(100u64) * WAD;
    let reserves = vec![
        (U256::from(1_000_000u64) * WAD, U256::from(1_000_000u64) * WAD),
        (U256::from(1_000_000u64) * WAD, U256::from(1_000_000u64) * WAD),
    ];
    let out = simulate_multihop(amount, &reserves);
    assert!(
        out < amount,
        "Round trip through same-priced pools must lose to fees"
    );
}

#[test]
fn three_hop_chain_propagates() {
    let amount = U256::from(50u64) * WAD;
    let reserves = vec![
        (U256::from(500_000u64) * WAD, U256::from(500_000u64) * WAD),
        (U256::from(500_000u64) * WAD, U256::from(500_000u64) * WAD),
        (U256::from(500_000u64) * WAD, U256::from(500_000u64) * WAD),
    ];
    let out = simulate_multihop(amount, &reserves);
    assert!(out > U256::ZERO);
    assert!(out < amount);
}

// -----------------------------------------------------------------------
// Profitability check (MEV-resilience)
// -----------------------------------------------------------------------

#[test]
fn profitable_when_spread_exceeds_fee_plus_min() {
    let borrowed = U256::from(10_000u64) * WAD;
    let fee = flash_fee(borrowed, AAVE_V3_FEE_BPS);
    let min_profit = U256::from(10u64) * WAD;

    let final_amount = borrowed + fee + min_profit + U256::from(1u64);
    let result = check_profitability(final_amount, borrowed, fee, min_profit);
    assert!(result.is_some());
    assert!(result.unwrap() >= min_profit);
}

#[test]
fn reverts_when_profit_below_minimum() {
    let borrowed = U256::from(10_000u64) * WAD;
    let fee = flash_fee(borrowed, AAVE_V3_FEE_BPS);
    let min_profit = U256::from(100u64) * WAD;

    let final_amount = borrowed + fee + U256::from(1u64) * WAD;
    let result = check_profitability(final_amount, borrowed, fee, min_profit);
    assert!(result.is_none(), "Should reject: profit < min_profit");
}

#[test]
fn reverts_on_loss() {
    let borrowed = U256::from(10_000u64) * WAD;
    let fee = flash_fee(borrowed, AAVE_V3_FEE_BPS);
    let min_profit = U256::from(1u64);

    let final_amount = borrowed - U256::from(1u64);
    let result = check_profitability(final_amount, borrowed, fee, min_profit);
    assert!(result.is_none(), "Should reject outright loss");
}

// -----------------------------------------------------------------------
// Full scenario: mock flash loan flow
// -----------------------------------------------------------------------

#[test]
fn full_arb_scenario_aave_profitable() {
    let borrow = U256::from(100u64) * WAD;
    let fee = flash_fee(borrow, AAVE_V3_FEE_BPS);

    // Pool A prices token at 1:1, Pool B has a 2% price discrepancy
    let reserves_forward = vec![(
        U256::from(1_000_000u64) * WAD,
        U256::from(1_000_000u64) * WAD,
    )];
    let mid = simulate_multihop(borrow, &reserves_forward);

    // Pool B has 2% more token_out per token_in (simulates price discrepancy)
    let reserves_reverse = vec![(
        U256::from(980_000u64) * WAD,
        U256::from(1_020_000u64) * WAD,
    )];
    let final_amount = simulate_multihop(mid, &reserves_reverse);

    let min_profit = U256::from(1u64);
    let profit = check_profitability(final_amount, borrow, fee, min_profit);

    assert!(
        profit.is_some(),
        "2% spread on 100 ETH should overcome 0.05% Aave fee + 0.3% DEX fees"
    );
}

#[test]
fn full_arb_scenario_no_spread_unprofitable() {
    let borrow = U256::from(100u64) * WAD;
    let fee = flash_fee(borrow, AAVE_V3_FEE_BPS);

    // Both pools are identically priced → round trip is a net loss
    let reserve = U256::from(1_000_000u64) * WAD;
    let reserves = vec![(reserve, reserve), (reserve, reserve)];
    let final_amount = simulate_multihop(borrow, &reserves);

    let min_profit = U256::from(1u64);
    let profit = check_profitability(final_amount, borrow, fee, min_profit);

    assert!(
        profit.is_none(),
        "No price difference → double DEX fee eats the principal"
    );
}

// -----------------------------------------------------------------------
// Parameter encoding/decoding round-trip
// -----------------------------------------------------------------------

#[test]
fn hop_params_encode_decode_round_trip() {
    let hops = vec![
        SwapHop {
            dex_router: Address::from([0x11; 20]),
            token_in: Address::from([0x22; 20]),
            token_out: Address::from([0x33; 20]),
            min_amount_out: U256::from(1000u64),
        },
        SwapHop {
            dex_router: Address::from([0x44; 20]),
            token_in: Address::from([0x55; 20]),
            token_out: Address::from([0x66; 20]),
            min_amount_out: U256::from(2000u64),
        },
    ];
    let min_profit = U256::from(42u64);

    let mut encoded: Vec<u8> = Vec::new();
    for hop in &hops {
        encoded.extend_from_slice(hop.dex_router.as_slice());
        encoded.extend_from_slice(hop.token_in.as_slice());
        encoded.extend_from_slice(hop.token_out.as_slice());
        encoded.extend_from_slice(&hop.min_amount_out.to_be_bytes::<32>());
    }
    encoded.extend_from_slice(&min_profit.to_be_bytes::<32>());

    // Decode
    let hop_len = 20 + 20 + 20 + 32;
    let min_profit_offset = encoded.len() - 32;
    let decoded_min_profit = U256::from_be_slice(&encoded[min_profit_offset..]);
    assert_eq!(decoded_min_profit, min_profit);

    let hops_data = &encoded[..min_profit_offset];
    assert_eq!(hops_data.len() % hop_len, 0);
    let hop_count = hops_data.len() / hop_len;
    assert_eq!(hop_count, 2);

    for i in 0..hop_count {
        let base = i * hop_len;
        let router = Address::from_slice(&hops_data[base..base + 20]);
        let tin = Address::from_slice(&hops_data[base + 20..base + 40]);
        let tout = Address::from_slice(&hops_data[base + 40..base + 60]);
        let min_out = U256::from_be_slice(&hops_data[base + 60..base + 92]);

        assert_eq!(router, hops[i].dex_router);
        assert_eq!(tin, hops[i].token_in);
        assert_eq!(tout, hops[i].token_out);
        assert_eq!(min_out, hops[i].min_amount_out);
    }
}
