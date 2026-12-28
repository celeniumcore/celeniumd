// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {CeleniumBridgeV3} from "../CeleniumBridgeV3.sol";

interface Vm3 {
    function prank(address) external;
    function startPrank(address) external;
    function stopPrank() external;
    function deal(address, uint256) external;
    function warp(uint256) external;
    function sign(uint256, bytes32) external returns (uint8 v, bytes32 r, bytes32 s);
    function addr(uint256) external returns (address);
    function chainId(uint256) external;
}

/// Fase B: deposit 2-dari-2 (relayer + tanda tangan EIP-712 signer).
contract BridgeV3Test {
    Vm3 constant vm = Vm3(address(uint160(uint256(keccak256("hevm cheat code")))));

    CeleniumBridgeV3 bridge;
    address constant RELAYER = address(0x1001);
    address constant OWNER = address(0x2002);
    uint256 constant SIGNER_PK = 0xA11CE;
    address SIGNER;
    uint256 constant WRONG_PK = 0xB0B0;
    address wrongSigner;
    uint256 public constant POOL = 1e19;
    uint256 public constant MAX_DEP = 1e17;

    function setUp() public {
        wrongSigner = vm.addr(WRONG_PK);
        SIGNER = vm.addr(SIGNER_PK);
        bridge = new CeleniumBridgeV3{value: POOL}(RELAYER, SIGNER, MAX_DEP, 1e21, OWNER);
    }

    function _sig(bytes32 txid, address to, uint256 amount, uint64 nonce, uint256 pk) internal returns (bytes memory) {
        bytes32 d = bridge.depositDigest(txid, to, amount, nonce);
        (uint8 v, bytes32 r, bytes32 s) = vm.sign(pk, d);
        return abi.encodePacked(r, s, v);
    }

    function _deposit(bytes32 txid, address to, uint256 amount, uint64 nonce, bytes memory sig)
        internal returns (bool ok)
    {
        vm.prank(RELAYER);
        (ok, ) = address(bridge).call(abi.encodeWithSignature(
            "deposit(bytes32,address,uint256,uint64,bytes)", txid, to, amount, nonce, sig
        ));
    }

    function test_deposit_requires_signer_signature() public {
        bool ok = _deposit(keccak256("t1"), address(0xBEEF), 1000, 0, hex"");
        require(!ok, "tanpa sig harus ditolak");
    }

    function test_deposit_wrong_signer_rejected() public {
        // tanda tangan dari kunci yang bukan signer: wajib ditolak
        bool ok = _deposit(keccak256("t2"), address(0xBEEF), 1000, 0, _sig(keccak256("t2"), address(0xBEEF), 1000, 0, WRONG_PK));
        require(!ok, "sig kunci salah harus ditolak");
        require(bridge.totalLocked() == 0, "tidak boleh ada kredit");
    }

    function test_deposit_ok_2of2() public {
        bytes32 txid = keccak256("t3");
        bool ok = _deposit(txid, address(0xBEEF), 10e16, 7, _sig(txid, address(0xBEEF), 10e16, 7, SIGNER_PK));
        require(ok, "2-dari-2 sah harus diterima");
        require(bridge.totalLocked() == 10e16, "totalLocked salah");
        require(bridge.poolBalance() == POOL - 10e16, "pool harus berkurang");
        require(bridge.accountingOk(), "accounting harus utuh");
    }

    function test_deposit_sig_binds_txid() public {
        // sig untuk txid A dipakai pada txid B → ditolak (tidak bisa lintas-txid)
        bytes32 txidA = keccak256("ta");
        bytes32 txidB = keccak256("tb");
        bool ok = _deposit(txidB, address(0xBEEF), 1000, 0, _sig(txidA, address(0xBEEF), 1000, 0, SIGNER_PK));
        require(!ok, "sig tidak boleh dipindah ke txid lain");
    }

    function test_deposit_replay_txid_rejected() public {
        bytes32 txid = keccak256("tr");
        require(_deposit(txid, address(0xBEEF), 1000, 3, _sig(txid, address(0xBEEF), 1000, 3, SIGNER_PK)), "harus sukses dulu");
        bool second = _deposit(txid, address(0xBEEF), 1000, 3, _sig(txid, address(0xBEEF), 1000, 3, SIGNER_PK));
        require(!second, "replay harus ditolak");
    }

    function test_signer_alone_cannot_deposit() public {
        // signer punya sig sah, TETAPI bukan caller relayer → ditolak
        bytes32 txid = keccak256("ty");
        bytes memory sig = _sig(txid, address(0xBEEF), 1000, 0, SIGNER_PK);
        vm.prank(SIGNER);
        (bool ok, ) = address(bridge).call(abi.encodeWithSignature(
            "deposit(bytes32,address,uint256,uint64,bytes)", txid, address(0xBEEF), 1000, 0, sig
        ));
        require(!ok, "signer tanpa relayer harus ditolak");
    }

    function test_signer_rotation_timelock() public {
        vm.prank(OWNER);
        bridge.proposeSigner(vm.addr(0xD1FF));
        (bool early, ) = address(bridge).call(abi.encodeWithSignature("activateSigner()"));
        require(!early, "aktivasi instan harus gagal");
        vm.warp(block.timestamp + 2 days);
        vm.prank(vm.addr(0xD1FF));
        // activateSigner dipanggil siapa saja setelah timelock
        bridge.activateSigner();
        require(bridge.signer() == vm.addr(0xD1FF), "signer harus berganti");
    }

    function test_relayer_rotation_still_timelocked() public {
        vm.prank(OWNER);
        bridge.proposeRelayer(address(0xE1));
        (bool early, ) = address(bridge).call(abi.encodeWithSignature("activateRelayer()"));
        require(!early, "relayer instan harus gagal");
        vm.warp(block.timestamp + 2 days);
        bridge.activateRelayer();
        require(bridge.relayer() == address(0xE1), "relayer harus berganti");
    }

    event LogDigest(address bridge, bytes32 digest);

    /// Interop vs Rust `deposit_digest_v3` untuk input persis: chain 13371,
    /// txid 0x33.., to 0x44.., amount 5e16, nonce 9. Nilai digest dicetak,
    /// lalu di-assert di sisi Rust (evm.rs) dengan alamat bridge yang sama.
    function test_digest_interop_rust() public {
        vm.chainId(13371);
        emit LogDigest(address(bridge), bridge.depositDigest(bytes32(uint256(0x33)), address(0x44), 5e16, 9));
    }
}
