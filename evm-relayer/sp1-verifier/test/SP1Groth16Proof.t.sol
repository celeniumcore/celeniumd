// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {SP1Verifier} from "../src/v6.1.0/SP1VerifierGroth16.sol";

/// Bukti Groth16 fixture 2026-12-29 (guest-l1-deposit). Membuktikan jalur verifikasi
/// on-chain SP1 v6.1.0 bekerja untuk proof yang dihasilkan; BUKAN bukti trustless
/// karena guest masih menerima input fixture dari host.
contract SP1Groth16ProofTest {
    SP1Verifier verifier;
    bytes32 constant VKEY = 0x00cb6afba4879e2024f4114338cd17ccae616022f054f459cd1e999589ec6074;

    function setUp() public {
        verifier = new SP1Verifier();
    }

    function publicValues() internal pure returns (bytes memory) {
        return hex"000000000000343a00000000004c4b4007070707070707070707070707070707070707073ee945caccfd041caad855b41968a6259242dd9c53cfe2fc21b898f83b2b1c7111111111111111111111111111111111111111111111111111111111111111110000000000000006";
    }

    function proof() internal pure returns (bytes memory) {
        return hex"4388a21c0000000000000000000000000000000000000000000000000000000000000000002f850ee998974d6cc00e50cd0814b098c05bfade466d28573240d057f25352000000000000000000000000000000000000000000000000000000000000000007d1d4bd4317283818471c2f45d89546bc53e0dc73ce2ac703d655a92ab7eb7a1cb9587fdb1d4812582dd60dc35a299105afb031b66fa25633b2fd721b675baa0b11b667f8fae9a3047605cbc79c13840c43400db21d3d85036c626e8e7c8bea29d6eb3e338e4bdd9d188a5952ebfd6c6693627f16b83cd616b23e9c68726838179525244c781ee919fce4a70402b7c79b69c3c8d45b405e69ff494c59f6ebec1e1f6662638223415ca47817ffe4069f8ac6aa6194be89b26ed394c6c3617b241f5226e244596b15573d1d4c840ba24bc223e093bc920aaf4170f8b4b313f42420d9ce2f6692ca1677acc7317c1eacb5b15cac704f642d4d747cd771f058ae4e";
    }

    function test_verifyFixtureProof() public view {
        require(address(verifier).code.length > 0, "verifier kosong");
        verifier.verifyProof(VKEY, publicValues(), proof());
    }

    function test_rejectTamperedPublicValues() public view {
        bytes memory pv = publicValues();
        pv[pv.length - 1] ^= 0x01;
        (bool ok,) = address(verifier).staticcall(
            abi.encodeWithSignature("verifyProof(bytes32,bytes,bytes)", VKEY, pv, proof())
        );
        require(!ok, "public values diubah harus ditolak");
    }

    function test_rejectWrongVkey() public view {
        (bool ok,) = address(verifier).staticcall(
            abi.encodeWithSignature(
                "verifyProof(bytes32,bytes,bytes)", VKEY ^ bytes32(uint256(1)), publicValues(), proof()
            )
        );
        require(!ok, "vkey salah harus ditolak");
    }
}
