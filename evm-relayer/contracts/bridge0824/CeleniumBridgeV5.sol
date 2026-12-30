// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

// V4 (29 Des 2026): perbaikan temuan audit C-1 (gas penerima tidak dibatasi 100k),
// C-4 (nonce deposit wajib naik), C-5 (ecrecover tolak s tinggi / malleability).
// ABI & digest EIP-712 sama dengan V3 supaya relayer cukup ganti BRIDGE_ADDRESS.

/// CEN sebagai koin NATIVE di L2 (canonical bridge) — tanpa token wCEN.
/// V3 = pengurangan trust root Fase B: deposit membutuhkan 2-dari-2 —
///   (1) call onlyRelayer, DAN (2) tanda tangan EIP-712 dari `signer`.
/// Satu kunci yang bocor tidak cukup untuk mengkreditkan saldo L2.
/// Semantik lain dipertahankan dari V2 (pause, minimum exit, two-step rotasi).
contract CeleniumBridgeV5 {
    address public owner;
    address public pendingOwner;
    address public relayer;   // harus call deposit (dengan tanda tangan signer)
    bool public paused;

    address public signer;        // otoritas kedua: menandatangani deposit
    address public pendingSigner;
    uint256 public signerEffective;

    uint256 public immutable maxPerDeposit; // batas per deposit (anti-drain satu tx)
    uint256 public immutable totalCap;      // batas maksimum CEN beredar di L2
    uint256 public totalLocked;
    uint64 public exitNonce;

    mapping(bytes32 => bool) public processedL1Tx; // replay protection per txid L1
    /// Nonce deposit terakhir per relayer; wajib naik (C-4).
    /// Per-relayer supaya rotasi relayer (akun dengan nonce lebih kecil) tidak mem-brick deposit.
    mapping(address => uint64) private _lastDepositNonce;

    address public pendingRelayer;
    uint256 public relayerEffective;
    uint256 private lock;
    uint256 public fundedTotal;
    uint256 public immutable poolSeed;

    uint256 public constant WINDOW = 1 days;
    uint256 public immutable windowLimit;   // maksimum total deposit dalam satu jendela 24 jam
    uint256 public windowStart;
    uint256 public windowOutflow;

    uint256 public constant RELAYER_DELAY = 2 days;
    uint256 public constant SIGNER_DELAY = 2 days;
    uint256 public constant MIN_EXIT = 5e16;

    // --- EIP-712 ---
    bytes32 public constant DOMAIN_TYPEHASH = keccak256("EIP712Domain(uint256 chainId,address verifyingContract)");
    bytes32 public constant DEPOSIT_TYPEHASH = keccak256("Deposit(bytes32 l1Txid,address to,uint256 amount,uint64 nonce)");

    event Deposited(bytes32 indexed l1Txid, address indexed to, uint256 amount, uint64 nonce);
    event ExitRequested(address indexed from, uint256 amount, bytes l1Address, uint64 exitId);
    event PausedSet(bool state);
    event RelayerProposed(address indexed relayer, uint256 effectiveAt);
    event RelayerSet(address indexed relayer);
    event SignerProposed(address indexed signer, uint256 effectiveAt);
    event SignerSet(address indexed signer);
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

    constructor(address relayer_, address signer_, uint256 maxPerDeposit_, uint256 totalCap_, uint256 windowLimit_, address owner_) payable {
        require(relayer_ != address(0) && signer_ != address(0) && owner_ != address(0), "alamat nol");
        require(maxPerDeposit_ > 0 && totalCap_ >= maxPerDeposit_, "batas tidak valid");
        require(windowLimit_ >= maxPerDeposit_, "window < max");
        owner = owner_;
        relayer = relayer_;
        signer = signer_;
        maxPerDeposit = maxPerDeposit_;
        totalCap = totalCap_;
        windowLimit = windowLimit_;
        windowStart = block.timestamp;
        poolSeed = address(this).balance - msg.value;
        fundedTotal = msg.value;
        emit RelayerSet(relayer_);
        emit SignerSet(signer_);
        emit OwnershipTransferred(address(0), owner_);
        if (msg.value > 0) emit Funded(msg.sender, msg.value);
    }

    /// Isi pool native L2. Siapa pun boleh.
    function fund() external payable {
        fundedTotal += msg.value;
        emit Funded(msg.sender, msg.value);
    }

    /// Kredit deposit L1: kirim native CEN ke `to`.
    /// 2-dari-2: caller = relayer, dan sig EIP-712 yang sah dari `signer`.
    function deposit(bytes32 l1Txid, address to, uint256 amount, uint64 nonce, bytes calldata sig)
        external
        onlyRelayer
        notPaused
        nonReentrant
    {
        require(!processedL1Tx[l1Txid], "replay");
        require(amount > 0 && amount <= maxPerDeposit, "amount");
        require(totalLocked + amount <= totalCap, "cap");
        if (block.timestamp >= windowStart + WINDOW) {
            windowStart = block.timestamp;
            windowOutflow = 0;
        }
        require(windowOutflow + amount <= windowLimit, "window limit");
        require(to != address(0), "alamat nol");
        require(nonce > _lastDepositNonce[msg.sender], "nonce mundur");
        require(_recoverSigner(l1Txid, to, amount, nonce, sig) == signer, "tanda tangan signer");
        processedL1Tx[l1Txid] = true;
        _lastDepositNonce[msg.sender] = nonce;
        totalLocked += amount;
        windowOutflow += amount;

        // C-1: tanpa batas gas 100k — penerima kontrak (smart wallet) yang receive-nya
        // >100k gas sebelumnya gagal permanen. Semua gas diteruskan; CEI + nonReentrant
        // sudah melindungi state sebelum panggilan keluar.
        (bool sent, ) = payable(to).call{value: amount}("");
        require(sent, "kirim gagal");
        emit Deposited(l1Txid, to, amount, nonce);
    }

    /// Keluar ke L1: pengguna serahkan native CEN sejumlah `amount`.
    /// Sengaja TIDAK terikat pause: admin tidak boleh membekukan dana pengguna.
    function requestExit(uint256 amount, bytes calldata l1Address)
        external
        payable
        nonReentrant
        returns (uint64 exitId)
    {
        require(amount > 0 && msg.value == amount, "amount");
        require(amount >= MIN_EXIT, "di bawah minimum exit");
        require(l1Address.length == 32, "alamat L1 harus 32 byte");
        require(totalLocked >= amount, "melebihi total");
        totalLocked -= amount;
        exitId = ++exitNonce;
        emit ExitRequested(msg.sender, amount, l1Address, exitId);
    }

    function lastDepositNonce(address relayer_) external view returns (uint64) {
        return _lastDepositNonce[relayer_];
    }

    function poolBalance() external view returns (uint256) { return address(this).balance; }

    function windowRemaining() public view returns (uint256) {
        if (block.timestamp >= windowStart + WINDOW) return windowLimit;
        return windowLimit - windowOutflow;
    }

    function accountingOk() external view returns (bool) {
        return address(this).balance + totalLocked == poolSeed + fundedTotal;
    }

    // --- EIP-712 ---
    function domainSeparator() public view returns (bytes32) {
        return keccak256(abi.encode(DOMAIN_TYPEHASH, block.chainid, address(this)));
    }

    function depositDigest(bytes32 l1Txid, address to, uint256 amount, uint64 nonce)
        public view returns (bytes32)
    {
        bytes32 structHash = keccak256(abi.encode(DEPOSIT_TYPEHASH, l1Txid, to, amount, nonce));
        return keccak256(abi.encodePacked("\x19\x01", domainSeparator(), structHash));
    }

    function _recoverSigner(bytes32 l1Txid, address to, uint256 amount, uint64 nonce, bytes calldata sig)
        internal view returns (address)
    {
        require(sig.length == 65, "sig 65 byte");
        bytes32 r = bytes32(sig[0:32]);
        bytes32 s = bytes32(sig[32:64]);
        uint8 v = uint8(sig[64]);
        require(v == 27 || v == 28, "v salah");
        // C-5: tolak tanda tangan high-s (malleable); s wajib <= n/2 secp256k1.
        require(uint256(s) <= 0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF5D576E7357A4501DDFE92F46681B20A0, "s tinggi");
        address rec = ecrecover(depositDigest(l1Txid, to, amount, nonce), v, r, s);
        require(rec != address(0), "ecrecover gagal");
        return rec;
    }

    // --- rotasi relayer dua tahap ---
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

    // --- rotasi signer dua tahap ---
    function proposeSigner(address s) external onlyOwner {
        require(s != address(0), "alamat nol");
        pendingSigner = s;
        signerEffective = block.timestamp + SIGNER_DELAY;
        emit SignerProposed(s, signerEffective);
    }

    function activateSigner() external {
        require(pendingSigner != address(0), "belum ada usulan");
        require(block.timestamp >= signerEffective, "timelock");
        signer = pendingSigner;
        pendingSigner = address(0);
        emit SignerSet(signer);
    }

    function cancelSignerProposal() external onlyOwner {
        pendingSigner = address(0);
        signerEffective = 0;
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
