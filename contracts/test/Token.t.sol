// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {SagappsToken} from "../src/SagappsToken.sol";
import {IERC20Errors} from "@openzeppelin/contracts/interfaces/draft-IERC6093.sol";

interface TokenVm {
    function expectEmit(bool, bool, bool, bool) external;
    function expectRevert(bytes calldata data) external;
    function prank(address caller) external;
}

contract TokenTest {
    TokenVm private constant VM = TokenVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    address private constant TREASURY = address(0xA11);
    uint256 private constant SUPPLY = 1_000_000 * 1e6;
    event Transfer(address indexed from, address indexed to, uint256 amount);

    function testEntireSupplyMintedToTreasury() external {
        VM.expectEmit(true, true, false, true);
        emit Transfer(address(0), TREASURY, SUPPLY);
        SagappsToken token = new SagappsToken(TREASURY);
        assert(keccak256(bytes(token.name())) == keccak256("Sagapps Test Token"));
        assert(keccak256(bytes(token.symbol())) == keccak256("SGP"));
        assert(token.decimals() == 6 && token.totalSupply() == SUPPLY);
        assert(token.balanceOf(TREASURY) == SUPPLY && token.balanceOf(address(this)) == 0);
    }

    function testZeroTreasuryRejected() external {
        VM.expectRevert(abi.encodeWithSelector(IERC20Errors.ERC20InvalidReceiver.selector, address(0)));
        new SagappsToken(address(0));
    }

    function testNoMintOrUpgradeEntryPoint() external {
        SagappsToken token = new SagappsToken(TREASURY);
        VM.prank(TREASURY);
        (bool minted,) = address(token).call(abi.encodeWithSignature("mint(address,uint256)", TREASURY, 1));
        (bool upgraded,) =
            address(token).call(abi.encodeWithSignature("upgradeToAndCall(address,bytes)", address(this), bytes("")));
        assert(!minted && !upgraded && token.totalSupply() == SUPPLY);
    }

    function testFuzzTransferConservesMicroUnits(uint256 seed) external {
        SagappsToken token = new SagappsToken(TREASURY);
        uint256 units = seed % (SUPPLY + 1);
        VM.expectEmit(true, true, false, true);
        emit Transfer(TREASURY, address(this), units);
        VM.prank(TREASURY);
        assert(token.transfer(address(this), units));
        assert(token.balanceOf(address(this)) == units && token.balanceOf(TREASURY) == SUPPLY - units);
        assert(token.totalSupply() == SUPPLY);
    }
}
