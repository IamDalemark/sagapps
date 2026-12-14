// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Distributor} from "../src/Distributor.sol";
import {SagappsToken} from "../src/SagappsToken.sol";
import {BatchRegistry} from "../src/BatchRegistry.sol";
import {IAccessControl} from "@openzeppelin/contracts/access/IAccessControl.sol";
import {Pausable} from "@openzeppelin/contracts/utils/Pausable.sol";

interface DistributionVm {
    function prank(address sender) external;
    function expectRevert(bytes4 selector) external;
    function expectRevert(bytes calldata data) external;
    function expectEmit(bool, bool, bool, bool, address emitter) external;
    function chainId(uint256 chain) external;
}

contract DistributorTest {
    DistributionVm internal constant VM = DistributionVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    address internal constant ADMIN = address(0xA11);
    address internal constant PUBLISHER = address(0xB11);
    address internal constant GUARDIAN = address(0xC11);
    address internal constant USER = address(0xD11);
    bytes32 internal constant ID = keccak256("epoch");
    bytes32 internal constant ROOT = keccak256("root");
    bytes32 internal constant EVIDENCE = keccak256("evidence");
    bytes32 internal constant POLICY = keccak256("policy");
    SagappsToken internal token;
    BatchRegistry internal registry;
    Distributor internal dist;

    event EpochOpened(bytes32 indexed id, bytes32 root, uint256 total, bytes32 evidenceDigest, bytes32 policyDigest);
    event Paused(address account);
    event Unpaused(address account);

    function setUp() public {
        token = new SagappsToken(address(this));
        registry = new BatchRegistry(ADMIN, PUBLISHER);
        dist = new Distributor(token, registry, ADMIN, PUBLISHER, GUARDIAN);
        assert(token.transfer(address(dist), 35e6));
    }

    function open(bytes32 id, bytes32 root, uint256 amount) internal {
        VM.prank(PUBLISHER);
        dist.openEpoch(id, root, amount, EVIDENCE, POLICY);
    }

    function testOpenReservesOnlyAvailableFunds() external {
        VM.expectEmit(true, false, false, true, address(dist));
        emit EpochOpened(ID, ROOT, 20e6, EVIDENCE, POLICY);
        open(ID, ROOT, 20e6);
        assert(dist.reserved() == 20e6);
        VM.expectRevert(Distributor.DuplicateEpoch.selector);
        open(ID, ROOT, 1);
        VM.expectRevert(Distributor.Underfunded.selector);
        open(ROOT, ROOT, 15e6 + 1);
        open(ROOT, ROOT, 15e6);
        assert(dist.reserved() == 35e6);
    }

    function testRejectsEmptyTerms() external {
        VM.expectRevert(Distributor.InvalidEpoch.selector);
        open(0, ROOT, 1);
        VM.expectRevert(Distributor.InvalidEpoch.selector);
        open(ID, 0, 1);
        VM.expectRevert(Distributor.InvalidEpoch.selector);
        open(ID, ROOT, 0);
        VM.expectRevert(Distributor.InvalidEpoch.selector);
        VM.prank(PUBLISHER);
        dist.openEpoch(ID, ROOT, 1, 0, POLICY);
        VM.expectRevert(Distributor.InvalidEpoch.selector);
        VM.prank(PUBLISHER);
        dist.openEpoch(ID, ROOT, 1, EVIDENCE, 0);
    }

    function denied(address caller, bytes32 role) internal {
        VM.expectRevert(abi.encodeWithSelector(IAccessControl.AccessControlUnauthorizedAccount.selector, caller, role));
        VM.prank(caller);
    }

    function testRoleBoundariesAndPausePreserveReads() external {
        denied(ADMIN, dist.PUBLISHER_ROLE());
        dist.openEpoch(ID, ROOT, 1, EVIDENCE, POLICY);
        denied(PUBLISHER, dist.GUARDIAN_ROLE());
        dist.pause();
        open(ID, ROOT, 1);
        VM.expectEmit(false, false, false, true, address(dist));
        emit Paused(GUARDIAN);
        VM.prank(GUARDIAN);
        dist.pause();
        VM.expectRevert(Pausable.EnforcedPause.selector);
        open(ROOT, ROOT, 1);
        (bytes32 root, uint256 total, uint256 remaining, bytes32 evidence, bytes32 policy) = dist.epoch(ID);
        assert(root == ROOT && total == 1 && remaining == 1 && evidence == EVIDENCE && policy == POLICY);
        denied(GUARDIAN, dist.DEFAULT_ADMIN_ROLE());
        dist.unpause();
        VM.expectEmit(false, false, false, true, address(dist));
        emit Unpaused(ADMIN);
        VM.prank(ADMIN);
        dist.unpause();
        open(ROOT, ROOT, 1);
    }

    function testRoleSeparationSurvivesRotation() external {
        bytes32 publisher = dist.PUBLISHER_ROLE();
        VM.expectRevert(Distributor.InvalidRole.selector);
        VM.prank(ADMIN);
        dist.grantRole(publisher, GUARDIAN);
        VM.expectRevert(Distributor.InvalidRole.selector);
        VM.prank(ADMIN);
        dist.grantRole(publisher, address(0));
        VM.prank(ADMIN);
        dist.grantRole(publisher, USER);
        VM.prank(USER);
        dist.openEpoch(ID, ROOT, 1, EVIDENCE, POLICY);
    }
}
