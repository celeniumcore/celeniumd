// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {CeleniumBridgeV2} from "../src/CeleniumBridgeV2.sol";
import {MockSP1Verifier} from "../src/MockSP1Verifier.sol";

/// Tes jalur deposit tanpa relayer. Bukti ZK asli belum ada di sini; yang diuji adalah
/// pengikatan nilai publik, penolakan bukti palsu, replay, dan invariant pool.
contract BridgeV2Test {
    MockSP1Verifier verifier;
    CeleniumBridgeV2 bridge;

    uint256 constant POOL = 1e18;
    uint256 constant MAX_DEP = 1e15;
    bytes32 constant VK = keccak256("vk-uji");
    uint64 constant CHAIN = 13370;
    address constant RELAYER = address(0x1001);
    address constant OWNER = address(0x2002);

    function setUp() public {
        verifier = new MockSP1Verifier();
        bridge = new CeleniumBridgeV2{value: POOL}(RELAYER, MAX_DEP, 1e18, OWNER, address(verifier), VK, CHAIN);
    }

    /// Urutan byte harus sama dengan zk_core::PublicValues::encode.
    function pv(uint64 chainId, uint256 amount, address to, bytes32 l1Txid, uint64 conf)
        internal
        pure
        returns (bytes memory)
    {
        return abi.encodePacked(chainId, uint64(amount), to, l1Txid, bytes32(0), conf);
    }

    function accept(bytes memory values, bytes memory proof) internal {
        verifier.setAccept(keccak256(values), keccak256(proof));
    }

    function testDepositWithProofValid() public {
        bytes memory values = pv(CHAIN, 5000, address(0xBEEF), bytes32(uint256(0xAA)), 6);
        bytes memory proof = hex"1234";
        accept(values, proof);
        require(values.length == 108, "panjang");

        bridge.depositWithProof(values, proof);

        require(address(0xBEEF).balance == 5000, "saldo penerima salah");
        require(bridge.totalLocked() == 5000, "totalLocked salah");
        require(bridge.processedL1Tx(bytes32(uint256(0xAA))), "replay guard tidak aktif");
        require(bridge.accountingOk(), "invariant rusak");
    }

    function testDepositWithProofPalsuDitolak() public {
        bytes memory values = pv(CHAIN, 5000, address(0xBEEF), bytes32(uint256(0xAA)), 6);
        bytes memory proof = hex"1234";
        // verifier tidak pernah menerima pasangan ini
        (bool ok, ) = address(bridge).call(abi.encodeWithSignature("depositWithProof(bytes,bytes)", values, proof));
        require(!ok, "bukti palsu harus revert");
        require(bridge.totalLocked() == 0, "state berubah walau revert");
    }

    function testDepositWithProofReplayDitolak() public {
        bytes memory values = pv(CHAIN, 5000, address(0xBEEF), bytes32(uint256(0xAA)), 6);
        bytes memory proof = hex"1234";
        accept(values, proof);
        bridge.depositWithProof(values, proof);
        (bool ok, ) = address(bridge).call(abi.encodeWithSignature("depositWithProof(bytes,bytes)", values, proof));
        require(!ok, "replay harus revert");
    }

    function testDepositWithProofKonfirmasiKurang() public {
        bytes memory values = pv(CHAIN, 5000, address(0xBEEF), bytes32(uint256(0xAA)), 5);
        bytes memory proof = hex"1234";
        accept(values, proof);
        (bool ok, ) = address(bridge).call(abi.encodeWithSignature("depositWithProof(bytes,bytes)", values, proof));
        require(!ok, "konfirmasi < 6 harus revert");
    }

    function testDepositWithProofChainIdSalah() public {
        bytes memory values = pv(1337, 5000, address(0xBEEF), bytes32(uint256(0xAA)), 6);
        bytes memory proof = hex"1234";
        accept(values, proof);
        (bool ok, ) = address(bridge).call(abi.encodeWithSignature("depositWithProof(bytes,bytes)", values, proof));
        require(!ok, "chainId salah harus revert");
    }

    function testDepositWithProofPanjangSalah() public {
        bytes memory values = new bytes(107);
        bytes memory proof = hex"1234";
        (bool ok, ) = address(bridge).call(abi.encodeWithSignature("depositWithProof(bytes,bytes)", values, proof));
        require(!ok, "panjang 107 harus revert");
    }

    function testDepositWithProofCapDilanggar() public {
        bytes memory values = pv(CHAIN, uint256(MAX_DEP) + 1, address(0xBEEF), bytes32(uint256(0xAA)), 6);
        bytes memory proof = hex"1234";
        accept(values, proof);
        (bool ok, ) = address(bridge).call(abi.encodeWithSignature("depositWithProof(bytes,bytes)", values, proof));
        require(!ok, "di atas maxPerDeposit harus revert");
    }

    function testDecodePublicValuesDariZkCore() public {
        // Byte ini dihasilkan zk_core::PublicValues::encode di host (bukan dikarang di Solidity):
        // chainId 13370, amount 5.000.000, l2_address 0x0707…, txid 3ee945ca…, block 0x11…, conf 6.
        bytes memory values = hex"000000000000343a00000000004c4b4007070707070707070707070707070707070707073ee945caccfd041caad855b41968a6259242dd9c53cfe2fc21b898f83b2b1c7111111111111111111111111111111111111111111111111111111111111111110000000000000006";
        bytes memory proof = hex"c0ffee";
        require(values.length == 108, "panjang");
        accept(values, proof);

        bridge.depositWithProof(values, proof);

        require(address(0x0707070707070707070707070707070707070707).balance == 5_000_000, "decode amount/alamat salah");
        require(
            bridge.processedL1Tx(0x3ee945caccfd041caad855b41968a6259242dd9c53cfe2fc21b898f83b2b1c71),
            "decode txid salah"
        );
        require(bridge.totalLocked() == 5_000_000, "totalLocked salah");
    }
}
