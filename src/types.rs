use alloc::vec::Vec;
use alloy_primitives::{Address, U256};

/// Identifies a flash loan provider and its protocol-specific selector.
#[derive(Clone, Copy)]
pub enum FlashLoanProvider {
    /// Aave V3 — `flashLoan(address,address[],uint256[],uint256[],address,bytes,uint16)`
    AaveV3 { pool: Address },
    /// Balancer — `flashLoan(IFlashLoanRecipient,IERC20[],uint256[],bytes)`
    Balancer { vault: Address },
}

/// Describes a single leg in a multi-hop swap route.
#[derive(Clone, Copy)]
pub struct SwapHop {
    pub dex_router: Address,
    pub token_in: Address,
    pub token_out: Address,
    /// Minimum amount out for this hop (slippage guard per-leg).
    pub min_amount_out: U256,
}

/// A complete arbitrage route: flash-borrow → multi-hop swaps → repay.
#[derive(Clone)]
pub struct ArbRoute {
    pub provider: FlashLoanProvider,
    pub borrow_token: Address,
    pub borrow_amount: U256,
    pub hops: Vec<SwapHop>,
    /// Absolute minimum profit (after fees + gas budget) or the tx reverts.
    pub min_profit: U256,
}

/// Fee basis-point constants (1 bp = 0.01 %).
pub mod fees {
    use alloy_primitives::U256;

    /// Aave V3 charges 5 bp on standard flash loans.
    pub const AAVE_V3_FEE_BPS: u64 = 5;
    /// Balancer charges 0 bp (fee-free flash loans).
    pub const BALANCER_FEE_BPS: u64 = 0;
    /// Basis-point denominator.
    pub const BPS_DENOM: u64 = 10_000;

    /// Compute fee amount: `amount * bps / 10_000`.
    #[inline]
    pub fn flash_fee(amount: U256, bps: u64) -> U256 {
        amount * U256::from(bps) / U256::from(BPS_DENOM)
    }
}
