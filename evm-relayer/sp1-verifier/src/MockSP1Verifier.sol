// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {ISP1Verifier} from "./ISP1Verifier.sol";

contract MockSP1Verifier is ISP1Verifier {
    mapping(bytes32 => bytes32) public accepted;

    function setAccept(bytes32 publicValuesHash, bytes32 proofHash) external {
        accepted[publicValuesHash] = proofHash;
    }

    function verifyProof(bytes32, bytes calldata publicValues, bytes calldata proofBytes)
        external
        view
    {
        bytes32 expected = accepted[keccak256(publicValues)];
        require(expected != bytes32(0) && expected == keccak256(proofBytes), "mock proof");
    }
}
