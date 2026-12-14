// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Deploy, BatchRegistry, SagappsToken, Distributor} from "../script/Deploy.s.sol";

interface DeploymentVm {
    function chainId(uint256 id) external;
    function expectRevert(bytes4 selector) external;
}

contract DeploymentTest is Deploy {
    DeploymentVm private constant TEST_VM = DeploymentVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    function testLocalSuite() external {
        (BatchRegistry registry, SagappsToken token, Distributor distributor) =
            deploySuite(address(this), address(1), address(2), address(3), address(4));
        assert(registry.hasRole(0, address(1)));
        assert(registry.hasRole(registry.PUBLISHER_ROLE(), address(2)));
        assert(distributor.hasRole(0, address(1)));
        assert(distributor.hasRole(distributor.PUBLISHER_ROLE(), address(2)));
        assert(distributor.hasRole(distributor.GUARDIAN_ROLE(), address(3)));
        assert(distributor.registry() == registry && distributor.token() == token);
        assert(token.decimals() == 6 && token.balanceOf(address(distributor)) == 35_000_000);
        assert(token.balanceOf(address(this)) == token.totalSupply() - 35_000_000);
    }

    function testRejectWrongChain() external {
        TEST_VM.chainId(1);
        TEST_VM.expectRevert(Deploy.InvalidDeployment.selector);
        this.run();
    }

    function testRejectSharedRelayerOrMissingTreasury() external {
        TEST_VM.expectRevert(Deploy.InvalidDeployment.selector);
        this.checkRoles(address(2), address(2));
        TEST_VM.expectRevert(Deploy.InvalidDeployment.selector);
        this.checkRoles(address(0), address(4));
    }

    function checkRoles(address treasury, address relayer) external {
        deploySuite(treasury, address(1), address(2), address(3), relayer);
    }
}
