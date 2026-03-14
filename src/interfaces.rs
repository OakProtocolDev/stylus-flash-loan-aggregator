//! Solidity ABI bindings generated via `alloy::sol!`.
//!
//! These define the external calls the aggregator makes to flash-loan
//! providers, DEX routers, and ERC-20 tokens.

use alloy_sol_types::sol;

sol! {
    /// Minimal ERC-20 interface — only the methods we actually call.
    interface IERC20 {
        function balanceOf(address account) external view returns (uint256);
        function transfer(address to, uint256 amount) external returns (bool);
        function approve(address spender, uint256 amount) external returns (bool);
        function transferFrom(address from, address to, uint256 amount) external returns (bool);
    }

    /// Aave V3 Pool — flash loan entry point.
    interface IAavePool {
        function flashLoanSimple(
            address receiverAddress,
            address asset,
            uint256 amount,
            bytes   calldata params,
            uint16  referralCode
        ) external;
    }

    /// Aave V3 flash-loan callback that the pool invokes on the receiver.
    interface IFlashLoanSimpleReceiver {
        function executeOperation(
            address asset,
            uint256 amount,
            uint256 premium,
            address initiator,
            bytes   calldata params
        ) external returns (bool);
    }

    /// Balancer Vault — flash loan entry point.
    interface IBalancerVault {
        function flashLoan(
            address   recipient,
            address[] calldata tokens,
            uint256[] calldata amounts,
            bytes     calldata userData
        ) external;
    }

    /// Balancer flash-loan callback.
    interface IFlashLoanRecipient {
        function receiveFlashLoan(
            address[] calldata tokens,
            uint256[] calldata amounts,
            uint256[] calldata feeAmounts,
            bytes     calldata userData
        ) external;
    }

    /// Uniswap V2 Router — `swapExactTokensForTokens`.
    interface IUniswapV2Router {
        function swapExactTokensForTokens(
            uint256   amountIn,
            uint256   amountOutMin,
            address[] calldata path,
            address   to,
            uint256   deadline
        ) external returns (uint256[] memory amounts);

        function getAmountsOut(
            uint256   amountIn,
            address[] calldata path
        ) external view returns (uint256[] memory amounts);
    }

    /// Uniswap V2 Pair — for reading reserves directly.
    interface IUniswapV2Pair {
        function getReserves() external view returns (
            uint112 reserve0,
            uint112 reserve1,
            uint32  blockTimestampLast
        );

        function token0() external view returns (address);
        function token1() external view returns (address);
    }
}
