// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";

/// @notice Fixed-supply pilot token. One micro-SGP is one ledger unit.
contract SagappsToken is ERC20 {
    constructor(address treasury) ERC20("Sagapps Test Token", "SGP") {
        _mint(treasury, 1_000_000 * 1e6);
    }

    function decimals() public pure override returns (uint8) {
        return 6;
    }
}
