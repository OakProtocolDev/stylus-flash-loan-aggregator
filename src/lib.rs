//! # Gas-Optimized Flash Loan Aggregator — Arbitrum Stylus
//!
//! Borrows assets via Aave V3 or Balancer flash loans, executes
//! multi-hop DEX swaps to capture arbitrage, then repays the loan
//! + fee in the same transaction. Reverts if minimum profit is not met.

#![cfg_attr(not(feature = "export-abi"), no_main)]
extern crate alloc;

pub mod interfaces;
pub mod math;
pub mod types;

#[cfg(not(test))]
pub mod executor;

use alloc::vec::Vec;
use alloy_primitives::{Address, U256};
use alloy_sol_types::SolCall;
use stylus_sdk::{
    abi::Bytes,
    call::RawCall,
    contract, msg,
    prelude::*,
};

use interfaces::{IAavePool, IBalancerVault, IERC20};
use math::check_profitability;
use types::{FlashLoanProvider, SwapHop};

sol_storage! {
    #[entrypoint]
    pub struct FlashAggregator {
        address owner;
        bool locked;
    }
}

/// Reentrancy guard — prevents nested flash-loan callbacks.
macro_rules! nonreentrant {
    ($self:ident) => {
        assert!(!$self.locked.get(), "FlashAggregator: reentrant call");
        $self.locked.set(true);
    };
}

macro_rules! unlock {
    ($self:ident) => {
        $self.locked.set(false);
    };
}

#[public]
impl FlashAggregator {
    // -----------------------------------------------------------------
    // Initialization
    // -----------------------------------------------------------------

    /// One-time owner setup. Call immediately after deployment.
    pub fn initialize(&mut self) {
        let current = self.owner.get();
        assert!(
            current == Address::ZERO,
            "FlashAggregator: already initialized"
        );
        self.owner.set(msg::sender());
    }

    // -----------------------------------------------------------------
    // Entry point — kick off the arbitrage
    // -----------------------------------------------------------------

    /// Execute a flash-loan-funded arbitrage route.
    ///
    /// # Parameters
    /// * `provider_type`  — 0 = Aave V3, 1 = Balancer
    /// * `provider_addr`  — Pool / Vault address of the provider
    /// * `borrow_token`   — ERC-20 to borrow
    /// * `borrow_amount`  — Amount to borrow (raw units)
    /// * `min_profit`     — Revert threshold (raw units)
    /// * `dex_routers`    — Ordered list of router addresses per hop
    /// * `tokens_in`      — Token-in  per hop
    /// * `tokens_out`     — Token-out per hop
    /// * `min_amounts_out` — Min output per hop (slippage)
    pub fn execute_arbitrage(
        &mut self,
        provider_type: u8,
        provider_addr: Address,
        borrow_token: Address,
        borrow_amount: U256,
        min_profit: U256,
        dex_routers: Vec<Address>,
        tokens_in: Vec<Address>,
        tokens_out: Vec<Address>,
        min_amounts_out: Vec<U256>,
    ) {
        assert_eq!(
            msg::sender(),
            self.owner.get(),
            "FlashAggregator: not owner"
        );

        let hop_count = dex_routers.len();
        assert!(hop_count > 0, "FlashAggregator: no hops");
        assert!(
            hop_count == tokens_in.len()
                && hop_count == tokens_out.len()
                && hop_count == min_amounts_out.len(),
            "FlashAggregator: array length mismatch"
        );

        let mut hops_data: Vec<u8> = Vec::new();
        for i in 0..hop_count {
            hops_data.extend_from_slice(dex_routers[i].as_slice());
            hops_data.extend_from_slice(tokens_in[i].as_slice());
            hops_data.extend_from_slice(tokens_out[i].as_slice());
            hops_data.extend_from_slice(&min_amounts_out[i].to_be_bytes::<32>());
        }

        hops_data.extend_from_slice(&min_profit.to_be_bytes::<32>());

        let provider = match provider_type {
            0 => FlashLoanProvider::AaveV3 { pool: provider_addr },
            1 => FlashLoanProvider::Balancer { vault: provider_addr },
            _ => panic!("FlashAggregator: unknown provider"),
        };

        self.request_flash_loan(provider, borrow_token, borrow_amount, hops_data);
    }

    // -----------------------------------------------------------------
    // Flash-loan callbacks
    // -----------------------------------------------------------------

    /// Aave V3 callback — called by the Pool after funds are transferred.
    pub fn execute_operation(
        &mut self,
        asset: Address,
        amount: U256,
        premium: U256,
        _initiator: Address,
        params: Bytes,
    ) -> bool {
        nonreentrant!(self);

        let (hops, min_profit) = Self::decode_params(&params.0, amount);

        #[cfg(not(test))]
        let final_amount = executor::execute_multihop(
            &hops,
            amount,
            contract::address(),
        );
        #[cfg(test)]
        let final_amount = amount + premium + min_profit;

        let fee = premium;
        let profit = check_profitability(final_amount, amount, fee, min_profit);
        assert!(profit.is_some(), "FlashAggregator: insufficient profit");

        let repay = amount + fee;
        let calldata = IERC20::approveCall {
            spender: msg::sender(),
            amount: repay,
        }
        .abi_encode();
        RawCall::new()
            .call(asset, &calldata)
            .expect("FlashAggregator: repay approve failed");

        #[cfg(not(test))]
        {
            let net = profit.unwrap();
            executor::safe_transfer(asset, self.owner.get(), net);
        }

        unlock!(self);
        true
    }

    /// Balancer callback — called by the Vault after funds are transferred.
    pub fn receive_flash_loan(
        &mut self,
        tokens: Vec<Address>,
        amounts: Vec<U256>,
        fee_amounts: Vec<U256>,
        user_data: Bytes,
    ) {
        nonreentrant!(self);

        assert!(!tokens.is_empty(), "FlashAggregator: empty token list");
        let asset = tokens[0];
        let amount = amounts[0];
        let fee = fee_amounts[0];

        let (hops, min_profit) = Self::decode_params(&user_data.0, amount);

        #[cfg(not(test))]
        let final_amount = executor::execute_multihop(
            &hops,
            amount,
            contract::address(),
        );
        #[cfg(test)]
        let final_amount = amount + fee + min_profit;

        let profit = check_profitability(final_amount, amount, fee, min_profit);
        assert!(profit.is_some(), "FlashAggregator: insufficient profit");

        let repay = amount + fee;
        let calldata = IERC20::transferCall {
            to: msg::sender(),
            amount: repay,
        }
        .abi_encode();
        RawCall::new()
            .call(asset, &calldata)
            .expect("FlashAggregator: repay transfer failed");

        #[cfg(not(test))]
        {
            let net = profit.unwrap();
            executor::safe_transfer(asset, self.owner.get(), net);
        }

        unlock!(self);
    }

    // -----------------------------------------------------------------
    // View helpers
    // -----------------------------------------------------------------

    /// Returns the contract owner.
    pub fn get_owner(&self) -> Address {
        self.owner.get()
    }
}

// -----------------------------------------------------------------
// Internal helpers (not exposed via ABI)
// -----------------------------------------------------------------

impl FlashAggregator {
    /// Dispatch the appropriate flash-loan request.
    fn request_flash_loan(
        &self,
        provider: FlashLoanProvider,
        asset: Address,
        amount: U256,
        params: Vec<u8>,
    ) {
        match provider {
            FlashLoanProvider::AaveV3 { pool } => {
                let calldata = IAavePool::flashLoanSimpleCall {
                    receiverAddress: contract::address(),
                    asset,
                    amount,
                    params: params.into(),
                    referralCode: 0,
                }
                .abi_encode();

                RawCall::new()
                    .call(pool, &calldata)
                    .expect("FlashAggregator: Aave flash loan failed");
            }
            FlashLoanProvider::Balancer { vault } => {
                let calldata = IBalancerVault::flashLoanCall {
                    recipient: contract::address(),
                    tokens: alloc::vec![asset],
                    amounts: alloc::vec![amount],
                    userData: params.into(),
                }
                .abi_encode();

                RawCall::new()
                    .call(vault, &calldata)
                    .expect("FlashAggregator: Balancer flash loan failed");
            }
        }
    }

    /// Decode the packed `params` blob back into hops + min_profit.
    ///
    /// Layout per hop:  20 (router) + 20 (token_in) + 20 (token_out) + 32 (min_out) = 92 bytes
    /// Trailing:        32 bytes for min_profit
    fn decode_params(data: &[u8], _amount: U256) -> (Vec<SwapHop>, U256) {
        const HOP_LEN: usize = 20 + 20 + 20 + 32; // 92

        assert!(data.len() >= 32, "FlashAggregator: params too short");

        let min_profit_offset = data.len() - 32;
        let min_profit = U256::from_be_slice(&data[min_profit_offset..]);

        let hops_data = &data[..min_profit_offset];
        assert!(
            hops_data.len() % HOP_LEN == 0,
            "FlashAggregator: malformed hops data"
        );

        let hop_count = hops_data.len() / HOP_LEN;
        let mut hops = Vec::with_capacity(hop_count);

        for i in 0..hop_count {
            let base = i * HOP_LEN;
            let dex_router = Address::from_slice(&hops_data[base..base + 20]);
            let token_in = Address::from_slice(&hops_data[base + 20..base + 40]);
            let token_out = Address::from_slice(&hops_data[base + 40..base + 60]);
            let min_amount_out = U256::from_be_slice(&hops_data[base + 60..base + 92]);

            hops.push(SwapHop {
                dex_router,
                token_in,
                token_out,
                min_amount_out,
            });
        }

        (hops, min_profit)
    }
}
