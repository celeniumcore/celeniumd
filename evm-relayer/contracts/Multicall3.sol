// SPDX-License-Identifier: MIT
pragma solidity ^0.9.0;

/// Multicall3-compatible untuk CEN native (tanpa token wCEN, tanpa value ERC20).
/// Signature yang dipakai mayoritas dApp: aggregate, aggregate3, aggregate3Value.
contract Multicall3 {
    struct Call {
        address target;
        bytes callData;
    }
    struct Call3 {
        address target;
        bool allowFailure;
        bytes callData;
    }
    struct Call3Value {
        address target;
        bool allowFailure;
        uint256 value;
        bytes callData;
    }
    struct Result {
        bool success;
        bytes returnData;
    }

    function aggregate(Call[] calldata calls)
        external
        payable
        returns (uint256 blockNumber, bytes[] memory returnData)
    {
        blockNumber = block.number;
        returnData = new bytes[](calls.length);
        for (uint256 i = 0; i < calls.length; i++) {
            (bool ok, bytes memory ret) = calls[i].target.call(calls[i].callData);
            require(ok, "aggregate gagal");
            returnData[i] = ret;
        }
    }

    function aggregate3(Call3[] calldata calls) external payable returns (Result[] memory out) {
        out = new Result[](calls.length);
        for (uint256 i = 0; i < calls.length; i++) {
            (bool ok, bytes memory ret) = calls[i].target.call(calls[i].callData);
            if (!calls[i].allowFailure) require(ok, "aggregate3 gagal");
            out[i] = Result(ok, ret);
        }
    }

    function aggregate3Value(Call3Value[] calldata calls) external payable returns (Result[] memory out) {
        uint256 balanceBefore = address(this).balance;
        out = new Result[](calls.length);
        for (uint256 i = 0; i < calls.length; i++) {
            require(address(this).balance >= calls[i].value, "value kurang");
            (bool ok, bytes memory ret) = calls[i].target.call{value: calls[i].value}(calls[i].callData);
            if (!calls[i].allowFailure) require(ok, "aggregate3Value gagal");
            out[i] = Result(ok, ret);
        }
        // sisa dana dikembalikan ke pemanggil, kontrak tidak menyimpan native
        uint256 left = address(this).balance;
        if (left > 0) {
            (bool sent, ) = payable(msg.sender).call{value: left}("");
            require(sent, "kembalian gagal");
        }
        require(left <= balanceBefore, "saldo naik");
    }

    function blockAndAggregate(Call[] calldata calls)
        external
        payable
        returns (uint256 blockNumber, bytes32 blockHash, Result[] memory out)
    {
        (blockNumber, out) = (block.number, new Result[](calls.length));
        blockHash = blockhash(block.number - 1);
        for (uint256 i = 0; i < calls.length; i++) {
            (bool ok, bytes memory ret) = calls[i].target.call(calls[i].callData);
            require(ok, "blockAndAggregate gagal");
            out[i] = Result(ok, ret);
        }
    }

    function getBlockHash(uint256 n) external view returns (bytes32) { return blockhash(n); }
    function getBlockNumber() external view returns (uint256) { return block.number; }
    function getChainId() external view returns (uint256) { return block.chainid; }
    function getBasefee() external view returns (uint256) { return block.basefee; }
}
