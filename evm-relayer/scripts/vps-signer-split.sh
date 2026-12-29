#!/bin/bash
# Pemisahan kompartemen B-2 di VPS: layanan signer EIP-712 dengan user dan
# credstore sendiri; kunci signer dihapus dari credstore relayer.
# Dijalankan sebagai root di VPS (sudo -n bash vps-signer-split.sh).
# Tidak mencetak nilai kunci/token. Idempoten secara struktur (backup dibuat).
set -euo pipefail
umask 077
TMP=$(mktemp -d /root/signersplit.XXXXXX)
trap 'shred -u "$TMP"/* 2>/dev/null; rmdir "$TMP" 2>/dev/null' EXIT

if ! id celenium-signer >/dev/null 2>&1; then
  useradd --system --no-create-home --shell /usr/sbin/nologin celenium-signer
fi

HOME_CRED=/etc/credstore.encrypted
systemd-creds decrypt --name=relayer-prod.env "$HOME_CRED/relayer-prod.env.cred" - > "$TMP/relayer.env"
if ! grep -q '^SIGNER_EVM_KEY=' "$TMP/relayer.env"; then
  echo "SIGNER_EVM_KEY tidak ada di credstore relayer — pembagian sudah dilakukan sebelumnya?"
  exit 1
fi
BR=$(grep -E '^BRIDGE_ADDRESS=' "$TMP/relayer.env" | cut -d= -f2-)
TOKEN=$(openssl rand -hex 24)

{
  grep -E '^SIGNER_EVM_KEY=' "$TMP/relayer.env"
  echo "BRIDGE_ADDRESS=$BR"
  echo "L2_CHAIN_ID=13371"
  echo "SIGNER_MAX_DEPOSIT_WEI=100000000000000000"
  echo "SIGNER_BIND=127.0.0.1:18555"
  echo "SIGNER_TOKEN=$TOKEN"
} > "$TMP/signer.env"
systemd-creds encrypt --name=signer-prod.env --with-key=host "$TMP/signer.env" "$HOME_CRED/signer-prod.env.cred"
chmod 600 "$HOME_CRED/signer-prod.env.cred"

cp -a "$HOME_CRED/relayer-prod.env.cred" /root/relayer-prod.env.cred.bak-v4-presplit
grep -vE '^(SIGNER_EVM_KEY|SIGNER_URL|SIGNER_TOKEN|L1_MIN_CONFIRM|L1_ORPHAN_DAA)=' "$TMP/relayer.env" > "$TMP/relayer2.env"
{
  echo "SIGNER_URL=http://127.0.0.1:18555/sign"
  echo "SIGNER_TOKEN=$TOKEN"
  echo "L1_MIN_CONFIRM=200"
  echo "L1_ORPHAN_DAA=600"
} >> "$TMP/relayer2.env"
systemd-creds encrypt --name=relayer-prod.env --with-key=host "$TMP/relayer2.env" "$HOME_CRED/relayer-prod.env.cred"
chmod 600 "$HOME_CRED/relayer-prod.env.cred"

cat > /opt/celenium-l2/run-signer-prod.sh <<'EOF'
#!/bin/sh
set -eu
set -a
. "$CREDENTIALS_DIRECTORY/signer-prod.env"
exec /opt/celenium-l2/celenium-evm-relayer signer
EOF
chmod 755 /opt/celenium-l2/run-signer-prod.sh

cat > /etc/systemd/system/celenium-l2-signer-prod.service <<'EOF'
[Unit]
Description=Celenium L2 bridge signer (EIP-712, kompartemen B-2)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=celenium-signer
Group=celenium-signer
LoadCredentialEncrypted=signer-prod.env:/etc/credstore.encrypted/signer-prod.env.cred
ExecStart=/opt/celenium-l2/run-signer-prod.sh
Restart=always
RestartSec=3
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
LockPersonality=yes
RestrictSUIDSGID=yes
CapabilityBoundingSet=

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable --now celenium-l2-signer-prod.service
sleep 2
echo -n "signer: "; systemctl is-active celenium-l2-signer-prod.service
systemctl restart celenium-l2-relayer-prod.service
sleep 6
echo -n "relayer: "; systemctl is-active celenium-l2-relayer-prod.service
journalctl -u celenium-l2-signer-prod -n 4 --no-pager | cut -c1-200
journalctl -u celenium-l2-relayer-prod -n 4 --no-pager | grep -vE 'KEY|SECRET|TOKEN' | cut -c1-200
