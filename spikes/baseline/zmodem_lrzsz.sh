#!/bin/bash
# ZMODEM interoperability with lrzsz, both directions. Needs zm_peer in PATH (cargo build --release -p dt-mod-zmodem --example zm_peer).
set -e
command -v lrzsz-sz >/dev/null || pacman -Sy --noconfirm lrzsz >/dev/null 2>&1 || { echo "no lrzsz"; exit 1; }
mkdir -p /w/in /w/out /w/remote; cd /w
head -c 30000000 /dev/urandom > in/big.bin; printf 'ciao\r\n\x18\x11\x13 end' > in/ctrl.txt; : > in/empty
echo "== remote sz -> DuskTerm receiver"
zm_peer recv /w/out lrzsz-sz -q in/big.bin in/ctrl.txt in/empty
for f in big.bin ctrl.txt empty; do [ "$(sha256sum < in/$f)" = "$(sha256sum < out/$f)" ] && echo "recv $f ok"; done
echo "== DuskTerm sender -> remote rz"
cd /w/remote; zm_peer send /w/in/big.bin lrzsz-rz -q -y; [ "$(sha256sum < /w/in/big.bin)" = "$(sha256sum < /w/remote/big.bin)" ] && echo "send big.bin ok"
