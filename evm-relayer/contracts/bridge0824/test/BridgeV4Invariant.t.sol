// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {CeleniumBridgeV4} from "../CeleniumBridgeV4.sol";

interface VmInvariant {
    function prank(address) external;
    function deal(address, uint256) external;
    function sign(uint256, bytes32) external returns (uint8 v, bytes32 r, bytes32 s);
    function addr(uint256) external returns (address);
    function targetContract(address) external;
    function excludeContract(address) external;
}

/// Handler invariant V4: hanya fungsi ini yang dipanggil fuzzer. Semua panggilan
/// kontrak lewat low-level call agar kegagalan yang memang diharapkan (pause,
/// cap, replay) tidak dianggap revert yang membatalkan run.
contract BridgeV4Handler {
    VmInvariant constant vm = VmInvariant(address(uint160(uint256(keccak256("hevm cheat code")))));

    CeleniumBridgeV4 public immutable bridge;
    uint256 immutable signerPk;
    address immutable relayer;
    address immutable owner;
    address constant USER = address(0xBEEF);
    address constant FUNDER = address(0xF00D);

    uint64 public nextNonce;
    uint256 public depositsOk;
    uint256 public exitsOk;
    uint256 public fundsOk;

    constructor(CeleniumBridgeV4 bridge_, uint256 signerPk_) {
        bridge = bridge_;
        signerPk = signerPk_;
        relayer = bridge_.relayer();
        owner = bridge_.owner();
    }

    receive() external payable {}

    function _bound(uint256 x, uint256 lo, uint256 hi) internal pure returns (uint256) {
        if (hi <= lo) return lo;
        return lo + (x % (hi - lo + 1));
    }

    function deposit(uint96 amountRaw, uint32 seed) external {
        if (bridge.paused()) return;
        uint256 amount = _bound(uint256(amountRaw), 1, bridge.maxPerDeposit());
        if (bridge.totalLocked() + amount > bridge.totalCap()) return;
        if (address(bridge).balance < amount) return;

        uint64 n = nextNonce + 1;
        bytes32 txid = keccak256(abi.encode(seed, n, depositsOk));
        bytes32 digest = bridge.depositDigest(txid, USER, amount, n);
        (uint8 v, bytes32 r, bytes32 s) = vm.sign(signerPk, digest);
        bytes memory sig = abi.encodePacked(r, s, v);

        vm.prank(relayer);
        (bool ok,) = address(bridge).call(
            abi.encodeWithSignature(
                "deposit(bytes32,address,uint256,uint64,bytes)", txid, USER, amount, n, sig
            )
        );
        if (ok) {
            nextNonce = n;
            depositsOk += 1;
        }
    }

    function exit(uint96 amountRaw, bytes32 dest) external {
        uint256 locked = bridge.totalLocked();
        if (locked < bridge.MIN_EXIT()) return;
        uint256 amount = _bound(uint256(amountRaw), bridge.MIN_EXIT(), locked);
        vm.deal(address(this), amount);
        (bool ok,) = address(bridge).call{value: amount}(
            abi.encodeWithSignature("requestExit(uint256,bytes)", amount, abi.encodePacked(dest))
        );
        if (ok) exitsOk += 1;
    }

    function fund(uint96 amountRaw) external {
        uint256 amount = _bound(uint256(amountRaw), 0, 1 ether);
        vm.deal(FUNDER, amount);
        vm.prank(FUNDER);
        (bool ok,) = address(bridge).call{value: amount}(abi.encodeWithSignature("fund()"));
        if (ok) fundsOk += 1;
    }

    function pause(bool p) external {
        if (bridge.paused() == p) return;
        vm.prank(owner);
        (bool ok,) = address(bridge).call(abi.encodeWithSignature("setPaused(bool)", p));
        ok;
    }
}

/// Invariant inti V4: akuntansi, cap, dan solvensis pool di bawah urutan acak
/// deposit / exit / fund / pause.
contract BridgeV4InvariantTest {
    VmInvariant constant vm = VmInvariant(address(uint160(uint256(keccak256("hevm cheat code")))));

    CeleniumBridgeV4 bridge;
    BridgeV4Handler handler;

    address constant RELAYER = address(0x1001);
    address constant OWNER = address(0x2002);
    uint256 constant SIGNER_PK = 0xA11CE;
    uint256 constant POOL = 1e19;

    function setUp() public {
        bridge = new CeleniumBridgeV4{value: POOL}(
            RELAYER, vm.addr(SIGNER_PK), 1e17, 1e21, OWNER
        );
        handler = new BridgeV4Handler(bridge, SIGNER_PK);
    }

    /// Foundry 1.8 memakai API StdInvariant (bukan cheatcode targetContract):
    /// fuzzer hanya memanggil fungsi publik handler.
    function targetContracts() public view returns (address[] memory targets) {
        targets = new address[](1);
        targets[0] = address(handler);
    }

    function invariant_accounting() public view {
        require(bridge.accountingOk(), "accounting rusak");
    }

    function invariant_locked_le_cap() public view {
        require(bridge.totalLocked() <= bridge.totalCap(), "totalLocked melebihi cap");
    }

    function invariant_balance_le_funded() public view {
        require(
            address(bridge).balance + bridge.totalLocked()
                == bridge.poolSeed() + bridge.fundedTotal(),
            "saldo + locked != seed + funded"
        );
        require(
            address(bridge).balance <= bridge.poolSeed() + bridge.fundedTotal(),
            "saldo melebihi sumber dana"
        );
    }

    function invariant_exitNonce_bounded() public view {
        require(bridge.exitNonce() <= 1_000_000_000, "exitNonce meledak");
    }
}
