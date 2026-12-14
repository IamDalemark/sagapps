// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {BatchRegistry} from "../src/BatchRegistry.sol";

import {SagappsToken} from "../src/SagappsToken.sol";
import {Distributor} from "../src/Distributor.sol";

interface RegistryDeployVm {
    function startBroadcast(address sender) external;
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

contract Deploy {
    RegistryDeployVm private constant VM = RegistryDeployVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    error InvalidDeployment();

    function run() external {
        if (block.chainid != 31337) revert InvalidDeployment();
        address treasury = VM.envAddress("SAGAPPS_TREASURY");
        address admin = VM.envAddress("SAGAPPS_REGISTRY_ADMIN");
        address publisher = VM.envAddress("SAGAPPS_REGISTRY_PUBLISHER");
        address guardian = VM.envAddress("SAGAPPS_GUARDIAN");
        address relayer = VM.envAddress("SAGAPPS_RELAYER");
        VM.startBroadcast(treasury);
        (BatchRegistry registry, SagappsToken token, Distributor distributor) =
            deploySuite(treasury, admin, publisher, guardian, relayer);
        VM.stopBroadcast();

        VM.serializeUint("suite", "chainId", block.chainid);
        VM.serializeAddress("suite", "treasury", treasury);
        VM.serializeAddress("suite", "admin", admin);
        VM.serializeAddress("suite", "publisher", publisher);
        VM.serializeAddress("suite", "guardian", guardian);
        VM.serializeAddress("suite", "relayer", relayer);
        VM.serializeAddress("suite", "registry", address(registry));
        VM.serializeBytes32("suite", "codeHash", address(registry).codehash);
        VM.serializeAddress("suite", "token", address(token));
        VM.serializeBytes32("suite", "tokenHash", address(token).codehash);
        VM.serializeAddress("suite", "distributor", address(distributor));
        string memory manifest = VM.serializeBytes32("suite", "distributorHash", address(distributor).codehash);
        VM.writeJson(manifest, "./deployments/suite.json");
    }

    function deploySuite(address treasury, address admin, address publisher, address guardian, address relayer)
        internal
        returns (BatchRegistry registry, SagappsToken token, Distributor distributor)
    {
        address[5] memory roles = [treasury, admin, publisher, guardian, relayer];
        for (uint256 i; i < roles.length; ++i) {
            if (roles[i] == address(0)) revert InvalidDeployment();
            for (uint256 j; j < i; ++j) {
                if (roles[i] == roles[j]) revert InvalidDeployment();
            }
        }
        registry = new BatchRegistry(admin, publisher);
        token = new SagappsToken(treasury);
        distributor = new Distributor(token, registry, admin, publisher, guardian);
        if (!token.transfer(address(distributor), 35_000_000)) revert InvalidDeployment();
    }
}
