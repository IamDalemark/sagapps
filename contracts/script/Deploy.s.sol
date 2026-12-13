// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {BatchRegistry} from "../src/BatchRegistry.sol";

interface RegistryDeployVm {
    function envAddress(string calldata name) external view returns (address);
    function startBroadcast() external;
    function stopBroadcast() external;
}

contract DeployBatchRegistry {
    RegistryDeployVm private constant VM = RegistryDeployVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    error WrongChain(uint256 actual);

    function run() external returns (BatchRegistry registry) {
        if (block.chainid != 31337) revert WrongChain(block.chainid);
        address administrator = VM.envAddress("SAGAPPS_REGISTRY_ADMIN");
        address publisher = VM.envAddress("SAGAPPS_REGISTRY_PUBLISHER");
        VM.startBroadcast();
        registry = new BatchRegistry(administrator, publisher);
        VM.stopBroadcast();
    }
}
