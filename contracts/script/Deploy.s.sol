// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {BatchRegistry} from "../src/BatchRegistry.sol";

interface RegistryDeployVm {
    function envAddress(string calldata name) external view returns (address);
    function serializeAddress(string calldata object, string calldata key, address value)
        external
        returns (string memory);
    function serializeUint(string calldata object, string calldata key, uint256 value) external returns (string memory);
    function serializeBytes32(string calldata object, string calldata key, bytes32 value)
        external
        returns (string memory);
    function writeJson(string calldata json, string calldata path) external;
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
        VM.serializeUint("deployment", "chainId", block.chainid);
        VM.serializeAddress("deployment", "registry", address(registry));
        VM.serializeAddress("deployment", "publisher", publisher);
        string memory manifest = VM.serializeBytes32("deployment", "codeHash", address(registry).codehash);
        VM.writeJson(manifest, "./deployments/registry.json");
    }
}
