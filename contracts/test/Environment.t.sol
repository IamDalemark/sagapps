// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {SafeCast} from "@openzeppelin/contracts/utils/math/SafeCast.sol";

interface ChainVm {
    function chainId(uint256 newChainId) external;
    function expectRevert(bytes calldata revertData) external;
}

contract EnvironmentTest {
    ChainVm private constant VM = ChainVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    error WrongChain(uint256 actual);

    function testLocalChain() external view {
        assert(this.localChainId() == 31337);
    }

    function testRejectsWrongChain() external {
        VM.chainId(1);
        VM.expectRevert(abi.encodeWithSelector(WrongChain.selector, 1));
        this.localChainId();
    }

    function localChainId() external view returns (uint64) {
        if (block.chainid != 31337) revert WrongChain(block.chainid);
        return SafeCast.toUint64(block.chainid);
    }
}
