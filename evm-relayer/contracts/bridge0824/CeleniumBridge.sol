// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

/// CEN sebagai koin NATIVE di L2 (canonical bridge) — tanpa token wCEN.
///
/// Pool kontrak ini memegang native L2. Deposit L1 yang sudah diverifikasi
/// relayer mengirim native CEN dari pool ke pengguna, jadi saldo itu langsung
/// dipakai untuk GAS. Keluar: pengguna mengirim native kembali + emit
/// ExitRequested, relayer membayar CEN di L1.
///
/// Invariant yang bisa dibuktikan on-chain:
///   address(this).balance + totalLocked == poolSeed + fundedTotal
contract CeleniumBridge {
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

    /// Jeda wajib sebelum relayer baru aktif: takeover selalu terlihat publik.
    uint256 public constant RELAYER_DELAY = 2 days;
    /// Batas gas saat mengirim native ke pengguna: penerima berupa kontrak
    /// tidak bisa menghabiskan gas relayer sampai deposit gagal berulang.
    uint256 public constant RECEIVE_GAS = 100_000;
    /// Batas bawah exit. Storage mass L1 = Σ(1e12/nilai output), jadi payout kecil
    /// (0,02 CEN terukur gagal, 0,05 CEN lolos) tidak bisa dibayar dari UTXO besar.
    uint256 public constant MIN_EXIT = 5e16;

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

    constructor(address relayer_, uint256 maxPerDeposit_, uint256 totalCap_, address owner_) payable {
        require(relayer_ != address(0) && owner_ != address(0), "alamat nol");
        require(maxPerDeposit_ > 0 && totalCap_ >= maxPerDeposit_, "batas tidak valid");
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
        require(amount >= MIN_EXIT, "di bawah minimum exit");
        // Hanya x-only pubkey 32 byte yang bisa diparse relayer jadi skrip P2PK.
        // Alamat panjang lain (mis. 20 byte) menghasilkan skrip yang tidak bisa dibayar.
        require(l1Address.length == 32, "alamat L1 harus 32 byte");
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
