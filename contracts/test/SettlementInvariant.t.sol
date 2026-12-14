// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Distributor} from "../src/Distributor.sol";
import {SagappsToken} from "../src/SagappsToken.sol";
import {BatchRegistry} from "../src/BatchRegistry.sol";

interface SettlementVm {
    function prank(address caller) external;
}

/// @dev A separate model records expected outcomes, including rejected calls.
/// Keep each run bounded to eight epochs, each with two distinct payouts.
contract SettlementHandler {
    SettlementVm private constant VM = SettlementVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    address private constant ADMIN = address(1);
    address private constant GUARDIAN = address(2);
    address private constant RECIPIENT = address(0xBEEF);
    uint256 private constant FUNDING = 35e6;
    SagappsToken private immutable token;
    Distributor private immutable dist;
    uint256[8] private amounts;
    bool[16] private paid;
    bool private paused;
    bool private unexpected;
    uint256 private committed;

    constructor() {
        token = new SagappsToken(address(this));
        BatchRegistry registry = new BatchRegistry(ADMIN, address(this));
        dist = new Distributor(token, registry, ADMIN, address(this), GUARDIAN);
        assert(token.transfer(address(dist), FUNDING));
    }

    function leaf(uint256 slot, uint256 side, uint256 units) private view returns (bytes32) {
        return keccak256(
            bytes.concat(
                keccak256(
                    abi.encode(
                        keccak256("SAGAPPS_PAYOUT_V1"),
                        block.chainid,
                        address(dist),
                        bytes32(slot + 1),
                        bytes32(2 * slot + side + 1),
                        RECIPIENT,
                        units
                    )
                )
            )
        );
    }

    function open(uint256 seed, uint256 quantity) external {
        uint256 slot = seed % 8;
        uint256 units = 1 + quantity % 5e6;
        bytes32 a = leaf(slot, 0, units);
        bytes32 b = leaf(slot, 1, units);
        bytes32 root = keccak256(a < b ? bytes.concat(a, b) : bytes.concat(b, a));
        bool expected = !paused && amounts[slot] == 0 && committed + 2 * units <= FUNDING;
        try dist.openEpoch(bytes32(slot + 1), root, 2 * units, keccak256("evidence"), keccak256("policy")) {
            if (!expected) unexpected = true;
            amounts[slot] = units;
            committed += 2 * units;
        } catch {
            if (expected) unexpected = true;
        }
    }

    function relay(uint256 seed, bool alter) external {
        uint256 index = seed % 16;
        uint256 slot = index / 2;
        uint256 units = amounts[slot];
        bytes32[] memory proof = new bytes32[](1);
        proof[0] = leaf(slot, 1 - index % 2, units);
        bool expected = !paused && !paid[index] && units > 0 && !alter;
        try dist.pay(bytes32(slot + 1), bytes32(index + 1), RECIPIENT, alter ? units + 1 : units, proof) {
            if (!expected) unexpected = true;
            paid[index] = true;
        } catch {
            if (expected) unexpected = true;
        }
    }

    function toggle() external {
        if (paused) {
            VM.prank(ADMIN);
            dist.unpause();
        } else {
            VM.prank(GUARDIAN);
            dist.pause();
        }
        paused = !paused;
    }

    function check() external view {
        assert(!unexpected && dist.paused() == paused);
        uint256 unpaid;
        uint256 transferred;
        for (uint256 slot; slot < 8; slot++) {
            (, uint256 total, uint256 remaining,,) = dist.epoch(bytes32(slot + 1));
            uint256 sent;
            for (uint256 i = 2 * slot; i < 2 * slot + 2; i++) {
                assert(dist.isPaid(bytes32(i + 1)) == paid[i]);
                if (paid[i]) sent += amounts[slot];
            }
            assert(total == 2 * amounts[slot] && sent + remaining == total);
            unpaid += remaining;
            transferred += sent;
        }
        assert(unpaid == dist.reserved() && unpaid <= token.balanceOf(address(dist)));
        assert(transferred == token.balanceOf(RECIPIENT));
        assert(transferred + token.balanceOf(address(dist)) == FUNDING);
    }
}

contract SettlementInvariantTest {
    SettlementHandler private handler;

    function setUp() external {
        handler = new SettlementHandler();
    }

    function targetContracts() external view returns (address[] memory targets) {
        targets = new address[](1);
        targets[0] = address(handler);
    }

    function invariantEveryEpochReconcilesAndReservesAreBacked() external view {
        handler.check();
    }

    function testPartialPaymentPauseReplayAndCompletion() external {
        handler.open(0, 3_499_999);
        handler.relay(0, false);
        handler.check();
        handler.toggle();
        handler.relay(1, false);
        handler.check();
        handler.toggle();
        handler.relay(0, false);
        handler.relay(1, false);
        handler.check();
    }
}
