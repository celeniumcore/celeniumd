// SPDX-License-Identifier: MIT
pragma solidity ^0.9.0;

import {CeleniumBridge} from "../CeleniumBridge.sol";

interface Vm {
    function prank(address) external;
    function startPrank(address) external;
    function stopPrank() external;
    function deal(address, uint256) external;
    function warp(uint256) external;
}

/// Test tanpa forge-std: cheatcode dipanggil langsung, jadi suite jalan offline.
contract BridgeTest {
    Vm constant vm = Vm(address(uint160(uint256(keccak256("hevm cheat code")))));

    CeleniumBridge bridge;
    address constant RELAYER = address(0x1001);
    address constant OWNER = address(0x2002);
    uint256 constant POOL = 1e18;
    uint256 constant MAX_DEP = 1e15;

    function setUp() public {
        bridge = new CeleniumBridge{value: POOL}(RELAYER, MAX_DEP, 1e18, OWNER);
    }

    // --- invariant matematis dasar ---
    function testFuzz_accounting(uint96 fundAmt, uint96 depAmt, uint96 exitAmt) public {
        uint256 f = bound(fundAmt, 0, 1e20);
        uint256 d = bound(depAmt, 1, MAX_DEP);
        uint256 e = bound(exitAmt, 1, d);

        vm.deal(address(0xF00D), f);
        vm.prank(address(0xF00D));
        bridge.fund{value: f}();

        vm.prank(RELAYER);
        bridge.deposit(keccak256(abi.encode(d, e)), address(0xBEEF), d, 0);

        vm.deal(address(0xCAFE), e);
        vm.prank(address(0xCAFE));
        bridge.requestExit{value: e}(e, hex"00112233445566778899aabbccddeeff00112233");

        assertTrue(bridge.accountingOk());
        assertEq(
            address(bridge).balance + bridge.totalLocked(),
            bridge.poolSeed() + bridge.fundedTotal()
        );
    }

    // --- replay txid L1 harus ditolak ---
    function test_replay_rejected() public {
        bytes32 id = keccak256("deposit-1");
        vm.prank(RELAYER);
        bridge.deposit(id, address(0xBEEF), 1000, 0);
        vm.prank(RELAYER);
        (bool ok, ) = address(bridge).call(
            abi.encodeWithSignature("deposit(bytes32,address,uint256,uint64)", id, address(0xBEEF), 1000, 0)
        );
        assertFalse(ok);
    }

    // --- pause menghentikan deposit, TIDAK menyandera exit ---
    function test_pause_blocks_deposit_not_exit() public {
        vm.prank(RELAYER);
        bridge.deposit(keccak256("d2"), address(0xBEEF), 5000, 0);

        vm.prank(OWNER);
        bridge.setPaused(true);

        vm.prank(RELAYER);
        (bool dep, ) = address(bridge).call(
            abi.encodeWithSignature("deposit(bytes32,address,uint256,uint64)", keccak256("d3"), address(0xBEEF), 1000, 0)
        );
        assertFalse(dep); // deposit ditolak saat pause

        vm.deal(address(0xCAFE), 1000);
        vm.prank(address(0xCAFE));
        bridge.requestExit{value: 1000}(1000, hex"00112233445566778899aabbccddeeff00112233");
        assertEq(bridge.totalLocked(), 4000);
    }

    // --- takeover relayer butuh 2 hari, tidak bisa instan ---
    function test_relayer_timelock() public {
        vm.prank(OWNER);
        bridge.proposeRelayer(address(0xE1));

        (bool early, ) = address(bridge).call(abi.encodeWithSignature("activateRelayer()"));
        assertFalse(early); // aktivasi instan harus gagal

        vm.warp(block.timestamp + 2 days);
        bridge.activateRelayer();
        assertEq(bridge.relayer(), address(0xE1));
    }

    // --- bukan relayer tidak bisa kredit ---
    function test_onlyRelayer() public {
        vm.prank(address(0xBAD));
        (bool ok, ) = address(bridge).call(
            abi.encodeWithSignature("deposit(bytes32,address,uint256,uint64)", keccak256("x"), address(0xBAD), 1000, 0)
        );
        assertFalse(ok);
    }

    // --- cap tidak bisa dilampaui ---
    function test_cap_enforced() public {
        vm.prank(RELAYER);
        bridge.deposit(keccak256("c1"), address(0xBEEF), MAX_DEP, 0);
        vm.prank(RELAYER);
        (bool ok, ) = address(bridge).call(
            abi.encodeWithSignature("deposit(bytes32,address,uint256,uint64)", keccak256("c2"), address(0xBEEF), MAX_DEP, 0)
        );
        // totalCap 1e18 >> 2 * 1e15, jadi masih boleh; uji batas per-deposit yang lebih ketat
        assertTrue(ok);
        vm.prank(RELAYER);
        (bool tooBig, ) = address(bridge).call(
            abi.encodeWithSignature("deposit(bytes32,address,uint256,uint64)", keccak256("c3"), address(0xBEEF), MAX_DEP + 1, 0)
        );
        assertFalse(tooBig);
    }

    function assertTrue(bool c) internal pure { require(c, "assertTrue"); }
    function assertFalse(bool c) internal pure { require(!c, "assertFalse"); }
    function assertEq(uint256 a, uint256 b) internal pure { require(a == b, "assertEq uint"); }
    function assertEq(address a, address b) internal pure { require(a == b, "assertEq addr"); }

    function bound(uint256 x, uint256 lo, uint256 hi) internal pure returns (uint256) {
        return lo + (x % (hi - lo + 1));
    }
}
