// SPDX-License-Identifier: MIT
pragma solidity ^0.9.0;

import {CeleniumBridge} from "../CeleniumBridge.sol";

interface Vm2 {
    function deal(address, uint256) external;
    function warp(uint256) external;
    function prank(address) external;
}

/// Handler: satu-satunya kontrak yang dipanggil fuzzer. Setiap aksi dibungkus
/// try/catch supaya revert yang sah (cap, replay, saldo) tidak menghentikan run.
contract Handler {
    CeleniumBridge public bridge;
    address public owner;
    uint256 public seed;

    constructor(address o) { owner = o; }

    function setBridge(CeleniumBridge b) external { require(address(bridge) == address(0), "sudah diset"); bridge = b; }

    function deposit(uint96 amt) external {
        uint256 cap = bridge.maxPerDeposit();
        uint256 a = 1 + (uint256(amt) % cap);
        if (bridge.totalLocked() + a > bridge.totalCap()) return;
        try bridge.deposit(keccak256(abi.encode("dep", seed++)), address(0xBEEF), a, 0) {} catch {}
    }

    function exit(uint96 amt) external {
        uint256 locked = bridge.totalLocked();
        if (locked == 0) return;
        uint256 a = 1 + (uint256(amt) % locked);
        vm.deal(address(this), a);
        try bridge.requestExit{value: a}(a, hex"00112233445566778899aabbccddeeff00112233") {} catch {}
    }

    function fund(uint96 amt) external {
        uint256 a = uint256(amt) % 1e18;
        vm.deal(address(this), a);
        try bridge.fund{value: a}() {} catch {}
    }

    Vm2 constant vm = Vm2(address(uint160(uint256(keccak256("hevm cheat code")))));
}

contract BridgeInvariantTest {
    CeleniumBridge bridge;
    Handler handler;
    address constant OWNER = address(0x2002);
    uint256 constant POOL = 1e18;

    function setUp() public {
        handler = new Handler(OWNER);
        bridge = new CeleniumBridge{value: POOL}(address(handler), 1e15, 1e18, OWNER);
        handler.setBridge(bridge);
    }

    function targetContracts() external view returns (address[] memory t) {
        t = new address[](1);
        t[0] = address(handler);
    }

    /// Invariant inti: pembukuan pool tidak boleh bocor lewat kombinasi acak
    /// fund/deposit/exit.
    function invariant_accounting() public view {
        require(bridge.accountingOk(), "accountingOk false");
        require(
            address(bridge).balance + bridge.totalLocked() == bridge.poolSeed() + bridge.fundedTotal(),
            "invariant pecah"
        );
    }

    /// Tidak boleh ada native yang bisa ditarik admin: saldo kontrak selalu
    /// sama dengan pool + yang belum diklaim.
    function invariant_no_admin_drain() public view {
        require(address(bridge).balance >= bridge.poolSeed(), "pool di bawah seed");
    }
}
