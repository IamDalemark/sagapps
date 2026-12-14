// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AccessControl} from "@openzeppelin/contracts/access/AccessControl.sol";
import {Pausable} from "@openzeppelin/contracts/utils/Pausable.sol";
import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {BatchRegistry} from "./BatchRegistry.sol";

/// @notice Pilot-wide commitments. The publisher verifies the evidence digest
/// against the registry before opening. No individual evidence goes on chain.
contract Distributor is AccessControl, Pausable {
    bytes32 public constant PUBLISHER_ROLE = keccak256("PUBLISHER_ROLE");
    bytes32 public constant GUARDIAN_ROLE = keccak256("GUARDIAN_ROLE");
    IERC20 public immutable token;
    BatchRegistry public immutable registry;

    struct Epoch {
        bytes32 root;
        uint256 total;
        uint256 remaining;
        bytes32 evidenceDigest;
        bytes32 policyDigest;
    }

    mapping(bytes32 id => Epoch) public epoch;
    uint256 public reserved;

    event EpochOpened(bytes32 indexed id, bytes32 root, uint256 total, bytes32 evidenceDigest, bytes32 policyDigest);

    error InvalidRole();
    error InvalidDependency();
    error InvalidEpoch();
    error DuplicateEpoch();
    error Underfunded();

    constructor(IERC20 asset, BatchRegistry batches, address admin, address publisher, address guardian) {
        if (address(asset).code.length == 0 || address(batches).code.length == 0 || address(asset) == address(batches))
        {
            revert InvalidDependency();
        }
        token = asset;
        registry = batches;
        _grantRole(DEFAULT_ADMIN_ROLE, admin);
        _grantRole(PUBLISHER_ROLE, publisher);
        _grantRole(GUARDIAN_ROLE, guardian);
    }

    function openEpoch(bytes32 id, bytes32 root, uint256 total, bytes32 evidenceDigest, bytes32 policyDigest)
        external
        onlyRole(PUBLISHER_ROLE)
        whenNotPaused
    {
        if (id == 0 || root == 0 || total == 0 || evidenceDigest == 0 || policyDigest == 0) {
            revert InvalidEpoch();
        }
        if (epoch[id].root != 0) revert DuplicateEpoch();
        uint256 balance = token.balanceOf(address(this));
        if (balance < reserved || total > balance - reserved) revert Underfunded();
        reserved += total;
        epoch[id] = Epoch(root, total, total, evidenceDigest, policyDigest);
        emit EpochOpened(id, root, total, evidenceDigest, policyDigest);
    }

    function pause() external onlyRole(GUARDIAN_ROLE) {
        _pause();
    }

    function unpause() external onlyRole(DEFAULT_ADMIN_ROLE) {
        _unpause();
    }

    function _grantRole(bytes32 role, address account) internal override returns (bool) {
        if (
            account == address(0) || (role != DEFAULT_ADMIN_ROLE && hasRole(DEFAULT_ADMIN_ROLE, account))
                || (role != PUBLISHER_ROLE && hasRole(PUBLISHER_ROLE, account))
                || (role != GUARDIAN_ROLE && hasRole(GUARDIAN_ROLE, account))
        ) revert InvalidRole();
        return super._grantRole(role, account);
    }
}
