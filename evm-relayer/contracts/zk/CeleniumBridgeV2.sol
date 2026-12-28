// SPDX-License-Identifier: MIT
pragma solidity ^0.9.0;

import "./ISP1Verifier.sol";

/// Salinan CeleniumBridge dengan jalur deposit TANPA relayer (`depositWithProof`).
/// Belum pernah di-deploy: kontrak yang hidup masih versi relayer. Tes Foundry di
/// `test/CeleniumBridgeV2.t.sol` membuktikan jalur bukti valid vs palsu.
contract CeleniumBridgeV2 {
    address public owner;
    address public pendingOwner;
    address public relayer;   // dipakai bersama paused (packed slot 2)
    bool public paused;

    uint256 public maxPerDeposit; // batas per deposit (anti-drain satu tx)
    uint256 public totalCap;      // batas maksimum CEN beredar di L2
    uint256 public totalLocked;   // total native yang sudah dikreditkan ke pengguna
    uint64 public exitNonce;

    mapping(bytes32 => bool) public processedL1Tx; // replay protection per txid L1

    // --- tambahan v2 (jangan ubah urutan 7 slot di atas: genesis mengisi manual) ---
    address public pendingRelayer;
    uint256 public relayerEffective;
    uint256 private lock;
    uint256 public fundedTotal;
    uint256 public poolSeed;

    ISP1Verifier public immutable VERIFIER;
    bytes32 public immutable VK;
    uint64 public immutable L2_CHAIN_ID;
    uint64 public constant MIN_CONFIRMATIONS = 6;

    /// Jeda wajib sebelum relayer baru aktif: takeover selalu terlihat publik.
    uint256 public constant RELAYER_DELAY = 2 days;
    /// Batas gas saat mengirim native ke pengguna: penerima berupa kontrak
    /// tidak bisa menghabiskan gas relayer sampai deposit gagal berulang.
    uint256 public constant RECEIVE_GAS = 100_000;

    event Deposited(bytes32 indexed l1Txid, address indexed to, uint256 amount, uint64 nonce);
    event ExitRequested(address indexed from, uint256 amount, bytes l1Address, uint64 exitId);
    event PausedSet(bool state);
    event RelayerProposed(address indexed relayer, uint256 effectiveAt);
    event RelayerSet(address relayer);
    event OwnershipTransferStarted(address indexed from, address indexed to);
    event OwnershipTransferred(address indexed from, address indexed to);
    event Funded(address indexed from, uint256 amount);

    modifier onlyOwner() { require(msg.sender == owner, "owner"); _; }
    modifier onlyRelayer() { require(msg.sender == relayer, "relayer"); _; }
    modifier notPaused() { require(!paused, "paused"); _; }
    modifier nonReentrant() {
        require(lock == 0, "reentrant");
        lock = 1;
        _;
        lock = 0;
    }

    constructor(
        address relayer_,
        uint256 maxPerDeposit_,
        uint256 totalCap_,
        address owner_,
        address verifier_,
        bytes32 vk_,
        uint64 l2ChainId_
    ) payable {
        require(relayer_ != address(0) && owner_ != address(0) && verifier_ != address(0), "alamat nol");
        require(maxPerDeposit_ > 0 && totalCap_ >= maxPerDeposit_, "batas tidak valid");
        require(vk_ != bytes32(0), "vk nol");
        VERIFIER = ISP1Verifier(verifier_);
        VK = vk_;
        L2_CHAIN_ID = l2ChainId_;
        owner = owner_;
        relayer = relayer_;
        maxPerDeposit = maxPerDeposit_;
        totalCap = totalCap_;
        poolSeed = address(this).balance - msg.value;
        fundedTotal = msg.value;
        emit RelayerSet(relayer_);
        emit OwnershipTransferred(address(0), owner_);
        if (msg.value > 0) emit Funded(msg.sender, msg.value);
    }

    /// Isi pool native L2 (mirror CEN yang terkunci di L1). Siapa pun boleh.
    function fund() external payable {
        fundedTotal += msg.value;
        emit Funded(msg.sender, msg.value);
    }

    /// Deposit tanpa relayer: siapa pun yang membawa bukti sah boleh mengkreditkan.
    /// Aturan sama dengan deposit(): replay, cap, amount, alamat nol. Nilai publik
    /// (108 byte) diikat ke `keccak256`, jadi prover tidak bisa menukar angka setelah
    /// bukti dibuat.
    function depositWithProof(bytes calldata publicValues, bytes calldata proof)
        external
        notPaused
        nonReentrant
    {
        require(publicValues.length == 108, "panjang publicValues");
        require(VERIFIER.verify(VK, keccak256(publicValues), proof), "bukti tidak sah");

        uint64 chainId = uint64(bytes8(publicValues[0:8]));
        uint256 amount = uint256(uint64(bytes8(publicValues[8:16])));
        address to = address(bytes20(publicValues[16:36]));
        bytes32 l1Txid = bytes32(publicValues[36:68]);
        uint64 confirmations = uint64(bytes8(publicValues[100:108]));

        require(chainId == L2_CHAIN_ID, "chainId");
        require(confirmations >= MIN_CONFIRMATIONS, "konfirmasi kurang");
        require(!processedL1Tx[l1Txid], "replay");
        require(amount > 0 && amount <= maxPerDeposit, "amount");
        require(totalLocked + amount <= totalCap, "cap");
        require(to != address(0), "alamat nol");

        processedL1Tx[l1Txid] = true;
        totalLocked += amount;
        (bool sent, ) = payable(to).call{value: amount, gas: RECEIVE_GAS}("");
        require(sent, "kirim gagal");
        emit Deposited(l1Txid, to, amount, 0);
    }

    /// Kredit deposit L1: kirim native CEN dari pool ke `to`.
    /// Checks-Effects-Interactions + nonReentrant; gas penerima dibatasi.
    function deposit(bytes32 l1Txid, address to, uint256 amount, uint64 nonce)
        external
        onlyRelayer
        notPaused
        nonReentrant
    {
        require(!processedL1Tx[l1Txid], "replay");
        require(amount > 0 && amount <= maxPerDeposit, "amount");
        require(totalLocked + amount <= totalCap, "cap");
        require(to != address(0), "alamat nol");

        processedL1Tx[l1Txid] = true;
        totalLocked += amount;

        (bool sent, ) = payable(to).call{value: amount, gas: RECEIVE_GAS}("");
        require(sent, "kirim gagal");
        emit Deposited(l1Txid, to, amount, nonce);
    }

    /// Keluar ke L1: pengguna serahkan native CEN sejumlah `amount` ke pool.
    /// Sengaja TIDAK terikat pause: admin tidak boleh membekukan dana pengguna.
    function requestExit(uint256 amount, bytes calldata l1Address)
        external
        payable
        nonReentrant
        returns (uint64 exitId)
    {
        require(amount > 0 && msg.value == amount, "amount");
        // alamat CEN (cen69sim:.../cen69test:...) ~70 byte; alamat 20 byte juga diterima
        require(l1Address.length >= 20 && l1Address.length <= 100, "alamat L1");
        require(totalLocked >= amount, "melebihi total");

        totalLocked -= amount;
        exitId = ++exitNonce;
        emit ExitRequested(msg.sender, amount, l1Address, exitId);
    }

    /// Saldo native pool (yang belum dikreditkan) — bukti invariant.
    function poolBalance() external view returns (uint256) {
        return address(this).balance;
    }

    /// True bila pembukuan pool utuh. Dipakai test fuzz/invariant off-chain.
    function accountingOk() external view returns (bool) {
        return address(this).balance + totalLocked == poolSeed + fundedTotal;
    }

    /// Ganti relayer dua tahap: usul sekarang, aktif setelah RELAYER_DELAY.
    /// Tidak ada jalur langsung owner -> relayer, jadi takeover selalu terlihat.
    function proposeRelayer(address r) external onlyOwner {
        require(r != address(0), "alamat nol");
        pendingRelayer = r;
        relayerEffective = block.timestamp + RELAYER_DELAY;
        emit RelayerProposed(r, relayerEffective);
    }

    function activateRelayer() external {
        require(pendingRelayer != address(0), "belum ada usulan");
        require(block.timestamp >= relayerEffective, "timelock");
        relayer = pendingRelayer;
        pendingRelayer = address(0);
        emit RelayerSet(relayer);
    }

    function cancelRelayerProposal() external onlyOwner {
        pendingRelayer = address(0);
        relayerEffective = 0;
    }

    function setPaused(bool p) external onlyOwner {
        paused = p;
        emit PausedSet(p);
    }

    function transferOwnership(address n) external onlyOwner {
        require(n != address(0), "alamat nol");
        pendingOwner = n;
        emit OwnershipTransferStarted(owner, n);
    }

    function acceptOwnership() external {
        require(msg.sender == pendingOwner, "pending");
        address prev = owner;
        owner = pendingOwner;
        pendingOwner = address(0);
        emit OwnershipTransferred(prev, owner);
    }
}
