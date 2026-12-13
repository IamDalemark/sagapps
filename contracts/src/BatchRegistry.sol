// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AccessControl} from "@openzeppelin/contracts/access/AccessControl.sol";
import {Pausable} from "@openzeppelin/contracts/utils/Pausable.sol";

contract BatchRegistry is AccessControl, Pausable {
    bytes32 public constant PUBLISHER_ROLE = keccak256("PUBLISHER_ROLE");

    mapping(bytes32 id => bytes32 root) private roots;

    event BatchAnchored(bytes32 indexed id, bytes32 root);

    error ZeroRoleAddress();
    error IncompatibleRoles(address account);
    error ZeroBatchValue();
    error BatchAlreadyAnchored(bytes32 id);

    constructor(address administrator, address publisher) {
        _grantRole(DEFAULT_ADMIN_ROLE, administrator);
        _grantRole(PUBLISHER_ROLE, publisher);
    }

    function anchorBatch(bytes32 id, bytes32 root) external onlyRole(PUBLISHER_ROLE) whenNotPaused {
        if (id == bytes32(0) || root == bytes32(0)) revert ZeroBatchValue();
        if (roots[id] != bytes32(0)) revert BatchAlreadyAnchored(id);
        roots[id] = root;
        emit BatchAnchored(id, root);
    }

    function rootOf(bytes32 id) external view returns (bytes32) {
        return roots[id];
    }

    function pause() external onlyRole(DEFAULT_ADMIN_ROLE) {
        _pause();
    }

    function unpause() external onlyRole(DEFAULT_ADMIN_ROLE) {
        _unpause();
    }

    function _grantRole(bytes32 role, address account) internal override returns (bool) {
        if (account == address(0)) revert ZeroRoleAddress();
        if (
            (role == DEFAULT_ADMIN_ROLE && hasRole(PUBLISHER_ROLE, account))
                || (role == PUBLISHER_ROLE && hasRole(DEFAULT_ADMIN_ROLE, account))
        ) revert IncompatibleRoles(account);
        return super._grantRole(role, account);
    }
}
