// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {SafeERC20} from "@openzeppelin/contracts/token/ERC20/utils/SafeERC20.sol";
import {Distributor} from "../src/Distributor.sol";
import {SagappsToken} from "../src/SagappsToken.sol";
import {BatchRegistry} from "../src/BatchRegistry.sol";
import {IAccessControl} from "@openzeppelin/contracts/access/IAccessControl.sol";
import {Pausable} from "@openzeppelin/contracts/utils/Pausable.sol";

interface DistributionVm {
    function readFile(string calldata path) external view returns (string memory);
    function parseJsonBytes32(string calldata json, string calldata path) external pure returns (bytes32);
    function parseJsonAddress(string calldata json, string calldata path) external pure returns (address);
    function parseJsonUint(string calldata json, string calldata path) external pure returns (uint256);
    function parseJsonBytes32Array(string calldata json, string calldata path) external pure returns (bytes32[] memory);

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
    bytes32 private constant PAYOUT = keccak256("payout");
    event Paid(bytes32 indexed id, bytes32 indexed payoutId, address indexed recipient, uint256 units);
    event Transfer(address indexed from, address indexed to, uint256 units);

    function leaf(address target, bytes32 id, bytes32 payout, address who, uint256 units)
        private
        view
        returns (bytes32)
    {
        return keccak256(
            bytes.concat(
                keccak256(abi.encode(keccak256("SAGAPPS_PAYOUT_V1"), block.chainid, target, id, payout, who, units))
            )
        );
    }

    function testSharedVector() external view {
        string memory data = VM.readFile("../fixtures/payouts.json");
        bytes32 node = leaf(
            VM.parseJsonAddress(data, ".contract"),
            VM.parseJsonBytes32(data, ".epoch"),
            VM.parseJsonBytes32(data, ".first.payout"),
            VM.parseJsonAddress(data, ".first.recipient"),
            VM.parseJsonUint(data, ".first.units")
        );
        assert(node == VM.parseJsonBytes32(data, ".first.leaf"));
        bytes32 sibling = VM.parseJsonBytes32Array(data, ".first.proof")[0];
        assert(
            keccak256(node < sibling ? bytes.concat(node, sibling) : bytes.concat(sibling, node))
                == VM.parseJsonBytes32(data, ".root")
        );
    }

    function testRelayPaysOnlyCommittedRecipientAndRejectsGlobalReplay() external {
        bytes32 node = leaf(address(dist), ID, PAYOUT, USER, 7e6);
        bytes32[] memory proof = new bytes32[](1);
        proof[0] = ROOT;
        open(ID, keccak256(node < ROOT ? bytes.concat(node, ROOT) : bytes.concat(ROOT, node)), 14e6);
        VM.expectEmit(true, true, false, true, address(token));
        emit Transfer(address(dist), USER, 7e6);
        VM.expectEmit(true, true, true, true, address(dist));
        emit Paid(ID, PAYOUT, USER, 7e6);
        VM.prank(address(0x999));
        dist.pay(ID, PAYOUT, USER, 7e6, proof);
        assert(token.balanceOf(USER) == 7e6 && dist.reserved() == 7e6 && dist.isPaid(PAYOUT));
        (,, uint256 remaining,,) = dist.epoch(ID);
        assert(remaining == 7e6);
        VM.expectRevert(Distributor.AlreadyPaid.selector);
        dist.pay(ID, PAYOUT, USER, 7e6, proof);
        open(ROOT, leaf(address(dist), ROOT, PAYOUT, USER, 7e6), 7e6);
        VM.expectRevert(Distributor.AlreadyPaid.selector);
        dist.pay(ROOT, PAYOUT, USER, 7e6, new bytes32[](0));
        assert(token.balanceOf(USER) == 7e6 && dist.reserved() == 14e6);
    }

    function testRejectsAlteredOrReplayedProofs() external {
        bytes32[] memory proof = new bytes32[](0);
        bytes32 node = leaf(address(dist), ID, PAYOUT, USER, 7e6);
        open(ID, node, 7e6);
        open(ROOT, node, 7e6);
        VM.expectRevert(Distributor.InvalidProof.selector);
        dist.pay(ROOT, PAYOUT, USER, 7e6, proof);
        VM.expectRevert(Distributor.InvalidProof.selector);
        dist.pay(ID, PAYOUT, USER, 7e6 - 1, proof);
        VM.expectRevert(Distributor.InvalidProof.selector);
        dist.pay(ID, PAYOUT, ADMIN, 7e6, proof);
        VM.expectRevert(Distributor.InvalidProof.selector);
        dist.pay(ID, PAYOUT, USER, 7e6, new bytes32[](1));
        VM.chainId(1);
        VM.expectRevert(Distributor.InvalidProof.selector);
        dist.pay(ID, PAYOUT, USER, 7e6, proof);
        VM.chainId(31337);
        Distributor other = new Distributor(token, registry, ADMIN, PUBLISHER, GUARDIAN);
        assert(token.transfer(address(other), 7e6));
        VM.prank(PUBLISHER);
        other.openEpoch(ID, node, 7e6, EVIDENCE, POLICY);
        VM.expectRevert(Distributor.InvalidProof.selector);
        other.pay(ID, PAYOUT, USER, 7e6, proof);
        assert(!dist.isPaid(PAYOUT) && !other.isPaid(PAYOUT) && token.balanceOf(USER) == 0);
    }

    function testPauseAndInvalidPaymentsLeaveFundsReserved() external {
        bytes32[] memory proof = new bytes32[](0);
        open(ID, leaf(address(dist), ID, PAYOUT, USER, 2), 1);
        VM.prank(GUARDIAN);
        dist.pause();
        VM.expectRevert(Pausable.EnforcedPause.selector);
        dist.pay(ID, PAYOUT, USER, 1, proof);
        VM.prank(ADMIN);
        dist.unpause();
        VM.expectRevert(Distributor.InvalidPayment.selector);
        dist.pay(ID, 0, USER, 1, proof);
        VM.expectRevert(Distributor.InvalidPayment.selector);
        dist.pay(ID, PAYOUT, address(0), 1, proof);
        VM.expectRevert(Distributor.InvalidPayment.selector);
        dist.pay(ID, PAYOUT, USER, 0, proof);
        VM.expectRevert(Distributor.InvalidPayment.selector);
        dist.pay(ID, PAYOUT, USER, 2, proof);
        assert(!dist.isPaid(PAYOUT) && dist.reserved() == 1);
    }

    function testFalseTransferRollsBackAndCanRetry() external {
        FailingToken asset = new FailingToken();
        Distributor target = new Distributor(asset, registry, ADMIN, PUBLISHER, GUARDIAN);
        assert(asset.transfer(address(target), 7e6));
        bytes32 node = leaf(address(target), ID, PAYOUT, USER, 7e6);
        VM.prank(PUBLISHER);
        target.openEpoch(ID, node, 7e6, EVIDENCE, POLICY);
        asset.setFail(true);
        VM.expectRevert(abi.encodeWithSelector(SafeERC20.SafeERC20FailedOperation.selector, address(asset)));
        target.pay(ID, PAYOUT, USER, 7e6, new bytes32[](0));
        (,, uint256 remaining,,) = target.epoch(ID);
        assert(!target.isPaid(PAYOUT) && remaining == 7e6 && target.reserved() == 7e6);
        assert(asset.balanceOf(USER) == 0);
        asset.setFail(false);
        target.pay(ID, PAYOUT, USER, 7e6, new bytes32[](0));
        assert(target.isPaid(PAYOUT) && asset.balanceOf(USER) == 7e6 && target.reserved() == 0);
    }
}

contract FailingToken is SagappsToken {
    bool private fail;
    constructor() SagappsToken(msg.sender) {}

    function setFail(bool value) external {
        fail = value;
    }

    function transfer(address recipient, uint256 units) public override returns (bool) {
        return !fail && super.transfer(recipient, units);
    }
}
