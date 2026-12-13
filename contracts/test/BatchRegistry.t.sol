// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {BatchRegistry} from "../src/BatchRegistry.sol";
import {DeployBatchRegistry} from "../script/Deploy.s.sol";
import {IAccessControl} from "@openzeppelin/contracts/access/IAccessControl.sol";
import {Pausable} from "@openzeppelin/contracts/utils/Pausable.sol";

interface RegistryVm {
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
}
