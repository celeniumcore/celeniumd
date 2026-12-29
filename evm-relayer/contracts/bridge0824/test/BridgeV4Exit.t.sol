// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {CeleniumBridgeV4} from "../CeleniumBridgeV4.sol";

interface VmExit {
    function prank(address) external;
    function deal(address, uint256) external;
    function sign(uint256, bytes32) external returns (uint8 v, bytes32 r, bytes32 s);
    function addr(uint256) external returns (address);
}

/// Tes eksplisit jalur exit V4: akuntansi, pause, minimum, dan batas total.
contract BridgeV4ExitTest {
    VmExit constant vm = VmExit(address(uint160(uint256(keccak256("hevm cheat code")))));

    CeleniumBridgeV4 bridge;
    address constant RELAYER = address(0x1001);
    address constant OWNER = address(0x2002);
    address constant USER = address(0xCAFE);
    uint256 constant SIGNER_PK = 0xA11CE;
    uint256 constant POOL = 1e19;

    function setUp() public {
        bridge = new CeleniumBridgeV4{value: POOL}(
            RELAYER, vm.addr(SIGNER_PK), 1e17, 1e21, OWNER
        );
    }

    function _deposit(bytes32 txid, uint256 amount, uint64 nonce) internal {
        bytes32 digest = bridge.depositDigest(txid, address(0xBEEF), amount, nonce);
        (uint8 v, bytes32 r, bytes32 s) = vm.sign(SIGNER_PK, digest);
        vm.prank(RELAYER);
        bridge.deposit(txid, address(0xBEEF), amount, nonce, abi.encodePacked(r, s, v));
    }

    function _exitCall(uint256 amount, uint256 value, bytes memory l1Addr)
        internal returns (bool ok, bytes memory ret)
    {
        vm.deal(USER, value);
        vm.prank(USER);
        (ok, ret) = address(bridge).call{value: value}(
            abi.encodeWithSignature("requestExit(uint256,bytes)", amount, l1Addr)
        );
    }

    function test_exit_reduces_locked_and_keeps_accounting() public {
        _deposit(keccak256("v4-exit-1"), 5e16, 1);
        require(bridge.totalLocked() == 5e16, "locked awal");
        bytes32 dest = bytes32(uint256(0x1234));

        (bool ok,) = _exitCall(5e16, 5e16, abi.encodePacked(dest));
        require(ok, "exit harus sukses");
        require(bridge.totalLocked() == 0, "locked harus nol");
        require(bridge.exitNonce() == 1, "exitNonce harus 1");
        require(bridge.accountingOk(), "accounting harus utuh");
        require(address(bridge).balance == POOL, "pool harus kembali penuh");
    }

    function test_exit_allowed_while_paused() public {
        _deposit(keccak256("v4-exit-2"), 5e16, 1);
        vm.prank(OWNER);
        bridge.setPaused(true);
        bytes32 dest = bytes32(uint256(0x5678));

        (bool ok,) = _exitCall(5e16, 5e16, abi.encodePacked(dest));
        require(ok, "pause tidak boleh memblokir exit");
        require(bridge.accountingOk(), "accounting rusak setelah exit");
    }

    function test_exit_below_minimum_rejected() public {
        _deposit(keccak256("v4-exit-3"), 5e16, 1);
        uint256 below = bridge.MIN_EXIT() - 1;
        (bool ok,) = _exitCall(below, below, abi.encodePacked(bytes32(uint256(1))));
        require(!ok, "di bawah minimum harus ditolak");
        require(bridge.totalLocked() == 5e16, "locked tidak boleh berubah");
    }

    function test_exit_value_mismatch_rejected() public {
        _deposit(keccak256("v4-exit-4"), 5e16, 1);
        (bool ok,) = _exitCall(5e16, 5e16 - 1, abi.encodePacked(bytes32(uint256(1))));
        require(!ok, "msg.value != amount harus ditolak");
    }

    function test_exit_above_total_locked_rejected() public {
        _deposit(keccak256("v4-exit-5"), 5e16, 1);
        (bool ok,) = _exitCall(6e16, 6e16, abi.encodePacked(bytes32(uint256(1))));
        require(!ok, "melebihi totalLocked harus ditolak");
        require(bridge.totalLocked() == 5e16, "locked tidak boleh berubah");
    }

    function test_exit_bad_l1_address_length_rejected() public {
        _deposit(keccak256("v4-exit-6"), 5e16, 1);
        (bool ok,) = _exitCall(5e16, 5e16, new bytes(31));
        require(!ok, "alamat L1 31 byte harus ditolak");
    }

    function test_total_cap_enforced() public {
        CeleniumBridgeV4 capped = new CeleniumBridgeV4{value: 1e19}(
            RELAYER, vm.addr(SIGNER_PK), 1e17, 15e16, OWNER
        );
        bytes32 d1 = capped.depositDigest(keccak256("cap-1"), address(0xBEEF), 1e17, 1);
        (uint8 v1, bytes32 r1, bytes32 s1) = vm.sign(SIGNER_PK, d1);
        vm.prank(RELAYER);
        capped.deposit(keccak256("cap-1"), address(0xBEEF), 1e17, 1, abi.encodePacked(r1, s1, v1));

        bytes32 d2 = capped.depositDigest(keccak256("cap-2"), address(0xBEEF), 6e16, 2);
        (uint8 v2, bytes32 r2, bytes32 s2) = vm.sign(SIGNER_PK, d2);
        vm.prank(RELAYER);
        (bool ok,) = address(capped).call(
            abi.encodeWithSignature(
                "deposit(bytes32,address,uint256,uint64,bytes)",
                keccak256("cap-2"),
                address(0xBEEF),
                6e16,
                2,
                abi.encodePacked(r2, s2, v2)
            )
        );
        require(!ok, "melampaui totalCap harus ditolak");
        require(capped.totalLocked() == 1e17, "locked tidak boleh berubah");
        require(capped.accountingOk(), "accounting tetap utuh");
    }
}
