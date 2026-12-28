// SPDX-License-Identifier: MIT
pragma solidity ^0.9.0;

/// Deployer deterministik ala Arachnid: alamat = keccak256(0xff, factory, salt, keccak(initCode)).
/// Dipakai dApp CEN untuk predeploy counter/perpustakaan tanpa menebak nonce.
contract Create2Factory {
    event Deployed(address indexed addr, bytes32 indexed salt);

    error DeployFailed();
    error AlreadyDeployed();

    function computeAddress(bytes32 salt, bytes32 initCodeHash) public view returns (address) {
        return address(uint160(uint256(keccak256(abi.encodePacked(bytes1(0xff), address(this), salt, initCodeHash)))));
    }

    function deploy(bytes32 salt, bytes memory initCode) public payable returns (address addr) {
        bytes32 h = keccak256(initCode);
        addr = computeAddress(salt, h);
        if (addr.code.length != 0) revert AlreadyDeployed();
        assembly {
            addr := create2(callvalue(), add(initCode, 0x20), mload(initCode), salt)
        }
        if (addr == address(0)) revert DeployFailed();
        emit Deployed(addr, salt);
    }
}
