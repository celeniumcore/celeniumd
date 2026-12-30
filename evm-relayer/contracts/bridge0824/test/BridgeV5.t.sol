// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {CeleniumBridgeV5} from "../CeleniumBridgeV5.sol";

interface VmV5 {
    function prank(address) external;
    function sign(uint256, bytes32) external returns (uint8 v, bytes32 r, bytes32 s);
    function addr(uint256) external returns (address);
    function warp(uint256) external;
    function expectRevert() external;
}

/// Tes batas inflow per jendela 24 jam pada V5.
contract BridgeV5Test {
    VmV5 constant vm = VmV5(address(uint160(uint256(keccak256("hevm cheat code")))));

    CeleniumBridgeV5 bridge;
    address constant RELAYER = address(0x1001);
    address constant OWNER = address(0x2002);
    address constant USER = address(0xBEEF);
    uint256 constant SIGNER_PK = 0xA11CE;
    uint256 constant POOL = 1e19;
    uint256 constant MAX_PER_DEPOSIT = 1e17;
    uint256 constant TOTAL_CAP = 1e21;
    uint256 constant WINDOW_LIMIT = 15e16;

    function setUp() public {
        bridge = new CeleniumBridgeV5{value: POOL}(
            RELAYER, vm.addr(SIGNER_PK), MAX_PER_DEPOSIT, TOTAL_CAP, WINDOW_LIMIT, OWNER
        );
    }

    function _deposit(bytes32 txid, uint256 amount, uint64 nonce) internal {
        bytes32 digest = bridge.depositDigest(txid, USER, amount, nonce);
        (uint8 v, bytes32 r, bytes32 s) = vm.sign(SIGNER_PK, digest);
        vm.prank(RELAYER);
        bridge.deposit(txid, USER, amount, nonce, abi.encodePacked(r, s, v));
    }

    function _tryDeposit(bytes32 txid, uint256 amount, uint64 nonce) internal returns (bool ok) {
        bytes32 digest = bridge.depositDigest(txid, USER, amount, nonce);
        (uint8 v, bytes32 r, bytes32 s) = vm.sign(SIGNER_PK, digest);
        vm.prank(RELAYER);
        (ok,) = address(bridge).call(
            abi.encodeWithSignature(
                "deposit(bytes32,address,uint256,uint64,bytes)",
                txid,
                USER,
                amount,
                nonce,
                abi.encodePacked(r, s, v)
            )
        );
    }

    function test_window_limit_rejects_overflow() public {
        _deposit(keccak256("v5-a"), 1e17, 1);
        require(bridge.windowOutflow() == 1e17, "outflow awal");
        require(bridge.windowRemaining() == WINDOW_LIMIT - 1e17, "sisa jendela");

        require(!_tryDeposit(keccak256("v5-b"), 6e16, 2), "melebihi jendela harus ditolak");
        require(bridge.totalLocked() == 1e17, "locked tidak berubah");
        require(bridge.accountingOk(), "accounting utuh");
    }

    function test_window_resets_after_24h() public {
        _deposit(keccak256("v5-c"), 1e17, 1);
        require(!_tryDeposit(keccak256("v5-d"), 6e16, 2), "sebelum reset ditolak");

        vm.warp(block.timestamp + 1 days);
        _deposit(keccak256("v5-e"), 6e16, 3);
        require(bridge.totalLocked() == 16e16, "deposit setelah reset harus masuk");
        require(bridge.windowOutflow() == 6e16, "outflow jendela baru");
        require(bridge.accountingOk(), "accounting utuh setelah reset");
    }

    function test_window_limit_and_total_cap() public {
        CeleniumBridgeV5 capped = new CeleniumBridgeV5{value: POOL}(
            RELAYER, vm.addr(SIGNER_PK), MAX_PER_DEPOSIT, 15e16, 15e16, OWNER
        );
        bytes32 d = capped.depositDigest(keccak256("v5-f"), USER, 1e17, 1);
        (uint8 v, bytes32 r, bytes32 s) = vm.sign(SIGNER_PK, d);
        vm.prank(RELAYER);
        capped.deposit(keccak256("v5-f"), USER, 1e17, 1, abi.encodePacked(r, s, v));

        vm.warp(block.timestamp + 1 days);
        bytes32 d2 = capped.depositDigest(keccak256("v5-g"), USER, 6e16, 2);
        (uint8 v2, bytes32 r2, bytes32 s2) = vm.sign(SIGNER_PK, d2);
        vm.prank(RELAYER);
        (bool ok,) = address(capped).call(
            abi.encodeWithSignature(
                "deposit(bytes32,address,uint256,uint64,bytes)",
                keccak256("v5-g"),
                USER,
                6e16,
                2,
                abi.encodePacked(r2, s2, v2)
            )
        );
        require(!ok, "cap total harus tetap mengikat setelah jendela reset");
        require(capped.accountingOk(), "accounting utuh");
    }

    function test_constructor_rejects_bad_window() public {
        vm.expectRevert();
        new CeleniumBridgeV5(
            RELAYER, vm.addr(SIGNER_PK), MAX_PER_DEPOSIT, TOTAL_CAP, MAX_PER_DEPOSIT - 1, OWNER
        );
    }
}
