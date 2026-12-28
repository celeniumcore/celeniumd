# Bridge 0.8.24 harness

Suite ini menguji `CeleniumBridge.sol` yang ter-deploy, terpisah dari suite zk (0.9.0)
yang tidak bisa mengompilasi kontrak ini.

    cd bridge0824 && forge test

Butuh solc 0.8.24 (`svm install 0.8.24` atau arahkan `solc` ke biner 0.8.24).
Parameter acuan: MIN_EXIT 5e16, maxPerDeposit >= MIN_EXIT, totalCap >= maxPerDeposit.
