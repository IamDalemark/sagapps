// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {BatchRegistry} from "../src/BatchRegistry.sol";
import {DeployBatchRegistry} from "../script/Deploy.s.sol";
import {IAccessControl} from "@openzeppelin/contracts/access/IAccessControl.sol";
import {Pausable} from "@openzeppelin/contracts/utils/Pausable.sol";

import {MerkleProof} from "@openzeppelin/contracts/utils/cryptography/MerkleProof.sol";

interface RegistryVm {
    function readFile(string calldata path) external view returns (string memory);
    function toString(uint256 value) external pure returns (string memory);
    function parseJsonBytes32(string calldata json, string calldata path) external pure returns (bytes32);
    function parseJsonBytes(string calldata json, string calldata path) external pure returns (bytes memory);
    function parseJsonBytes32Array(string calldata json, string calldata path) external pure returns (bytes32[] memory);
    function parseJsonUint(string calldata json, string calldata path) external pure returns (uint256);
    function parseJsonAddress(string calldata json, string calldata path) external pure returns (address);
    function prank(address sender) external;
    function expectRevert(bytes calldata revertData) external;
    function expectEmit(bool topic1, bool topic2, bool topic3, bool data, address emitter) external;
    function chainId(uint256 newChainId) external;
}

contract BatchRegistryTest {
    RegistryVm private constant VM = RegistryVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    address private constant ADMIN = address(0xA11);
    address private constant PUBLISHER = address(0xB11);
    address private constant VISITOR = address(0xC11);
    bytes32 private constant ID = bytes32(uint256(1));
    bytes32 private constant ROOT = keccak256("synthetic batch root");

    BatchRegistry private registry;

    event BatchAnchored(bytes32 indexed id, bytes32 root);
    event RoleGranted(bytes32 indexed role, address indexed account, address indexed sender);
    event RoleRevoked(bytes32 indexed role, address indexed account, address indexed sender);

    function setUp() external {
        registry = new BatchRegistry(ADMIN, PUBLISHER);
    }

    function testPublisherAnchorsOnceAndAnyoneCanRead() external {
        assert(registry.rootOf(ID) == bytes32(0));
        VM.expectEmit(true, false, false, true, address(registry));
        emit BatchAnchored(ID, ROOT);
        VM.prank(PUBLISHER);
        registry.anchorBatch(ID, ROOT);
        VM.prank(VISITOR);
        assert(registry.rootOf(ID) == ROOT);

        VM.expectRevert(abi.encodeWithSelector(BatchRegistry.BatchAlreadyAnchored.selector, ID));
        VM.prank(PUBLISHER);
        registry.anchorBatch(ID, keccak256("replacement root"));
        assert(registry.rootOf(ID) == ROOT);
    }

    function testRejectsUnauthorizedWritesAndZeroInputs() external {
        bytes32 role = registry.PUBLISHER_ROLE();
        VM.expectRevert(abi.encodeWithSelector(IAccessControl.AccessControlUnauthorizedAccount.selector, VISITOR, role));
        VM.prank(VISITOR);
        registry.anchorBatch(ID, ROOT);
        VM.expectRevert(abi.encodeWithSelector(IAccessControl.AccessControlUnauthorizedAccount.selector, ADMIN, role));
        VM.prank(ADMIN);
        registry.anchorBatch(ID, ROOT);

        VM.expectRevert(abi.encodeWithSelector(BatchRegistry.ZeroBatchValue.selector));
        VM.prank(PUBLISHER);
        registry.anchorBatch(bytes32(0), ROOT);
        VM.expectRevert(abi.encodeWithSelector(BatchRegistry.ZeroBatchValue.selector));
        VM.prank(PUBLISHER);
        registry.anchorBatch(ID, bytes32(0));
        assert(registry.rootOf(ID) == bytes32(0));
    }

    function testAdminCanRotatePublisherButRolesStayDistinct() external {
        bytes32 role = registry.PUBLISHER_ROLE();
        bytes32 adminRole = registry.DEFAULT_ADMIN_ROLE();
        VM.expectRevert(abi.encodeWithSelector(BatchRegistry.IncompatibleRoles.selector, ADMIN));
        VM.prank(ADMIN);
        registry.grantRole(role, ADMIN);
        VM.expectRevert(abi.encodeWithSelector(BatchRegistry.IncompatibleRoles.selector, PUBLISHER));
        VM.prank(ADMIN);
        registry.grantRole(adminRole, PUBLISHER);

        VM.expectEmit(true, true, true, true, address(registry));
        emit RoleRevoked(role, PUBLISHER, ADMIN);
        VM.prank(ADMIN);
        registry.revokeRole(role, PUBLISHER);
        VM.expectEmit(true, true, true, true, address(registry));
        emit RoleGranted(role, VISITOR, ADMIN);
        VM.prank(ADMIN);
        registry.grantRole(role, VISITOR);
        VM.expectRevert(
            abi.encodeWithSelector(IAccessControl.AccessControlUnauthorizedAccount.selector, PUBLISHER, role)
        );
        VM.prank(PUBLISHER);
        registry.anchorBatch(ID, ROOT);
        VM.prank(VISITOR);
        registry.anchorBatch(ID, ROOT);
        assert(registry.rootOf(ID) == ROOT);
    }

    function testPausePreservesReadsAndBlocksNewRoots() external {
        VM.prank(PUBLISHER);
        registry.anchorBatch(ID, ROOT);
        VM.prank(ADMIN);
        registry.pause();
        assert(registry.rootOf(ID) == ROOT);
        bytes32 next = bytes32(uint256(2));
        VM.expectRevert(abi.encodeWithSelector(Pausable.EnforcedPause.selector));
        VM.prank(PUBLISHER);
        registry.anchorBatch(next, ROOT);
        assert(registry.rootOf(next) == bytes32(0));
        VM.prank(ADMIN);
        registry.unpause();
        VM.prank(PUBLISHER);
        registry.anchorBatch(next, ROOT);
        assert(registry.rootOf(next) == ROOT);
    }

    function testRejectsInvalidRoleAddressesAndWrongDeploymentChain() external {
        VM.expectRevert(abi.encodeWithSelector(BatchRegistry.ZeroRoleAddress.selector));
        new BatchRegistry(address(0), PUBLISHER);
        VM.expectRevert(abi.encodeWithSelector(BatchRegistry.IncompatibleRoles.selector, ADMIN));
        new BatchRegistry(ADMIN, ADMIN);
        DeployBatchRegistry script = new DeployBatchRegistry();
        VM.chainId(1);
        VM.expectRevert(abi.encodeWithSelector(DeployBatchRegistry.WrongChain.selector, 1));
        script.run();
    }

    function readingLeaf(string memory json, uint256 index) private pure returns (bytes32) {
        string memory path = string.concat(".readings[", VM.toString(index), "].");
        uint256 mask = VM.parseJsonUint(json, string.concat(path, "mask"));
        assert(mask <= 31);
        bytes memory encoded = abi.encode(
            keccak256("SAGAPPS_READING_V1"),
            VM.parseJsonUint(json, ".chainId"),
            VM.parseJsonAddress(json, ".registry"),
            VM.parseJsonBytes32(json, ".batch"),
            VM.parseJsonBytes32(json, string.concat(path, "owner")),
            VM.parseJsonBytes32(json, string.concat(path, "observation")),
            VM.parseJsonBytes32(json, ".policyDigest"),
            mask,
            VM.parseJsonBytes32(json, string.concat(path, "salt"))
        );
        assert(keccak256(encoded) == keccak256(VM.parseJsonBytes(json, string.concat(path, "encoded"))));
        bytes32 leaf = keccak256(bytes.concat(keccak256(encoded)));
        assert(leaf == VM.parseJsonBytes32(json, string.concat(path, "leaf")));
        return leaf;
    }

    function rebuildRoot(string memory json, uint256 size) private pure returns (bytes32) {
        bytes32[] memory nodes = new bytes32[](size);
        for (uint256 i; i < size; ++i) {
            bytes32 leaf = readingLeaf(json, i);
            uint256 j = i;
            while (j > 0 && nodes[j - 1] > leaf) {
                nodes[j] = nodes[j - 1];
                --j;
            }
            nodes[j] = leaf;
        }
        while (size > 1) {
            for (uint256 i; i < size; i += 2) {
                bytes32 a = nodes[i];
                if (i + 1 == size) {
                    nodes[i / 2] = a;
                    break;
                }
                bytes32 b = nodes[i + 1];
                nodes[i / 2] = a < b ? keccak256(abi.encode(a, b)) : keccak256(abi.encode(b, a));
            }
            size = (size + 1) / 2;
        }
        return nodes[0];
    }

    function testSharedReceiptProofs() external view {
        string memory json = VM.readFile("../fixtures/receipts.json");
        uint256[4] memory sizes = [uint256(1), 2, 3, 5];
        for (uint256 t; t < sizes.length; ++t) {
            string memory path = string.concat(".tree", VM.toString(sizes[t]));
            bytes32 root = VM.parseJsonBytes32(json, string.concat(path, ".root"));
            assert(rebuildRoot(json, sizes[t]) == root);
            for (uint256 i; i < sizes[t]; ++i) {
                bytes32 leaf = readingLeaf(json, i);
                bytes32[] memory proof =
                    VM.parseJsonBytes32Array(json, string.concat(path, ".proofs[", VM.toString(i), "]"));
                assert(MerkleProof.verify(proof, root, leaf));
                assert(!MerkleProof.verify(proof, root, leaf ^ bytes32(uint256(1))));
                if (proof.length > 0) {
                    proof[0] ^= bytes32(uint256(1));
                    assert(!MerkleProof.verify(proof, root, leaf));
                }
            }
        }
    }
}
