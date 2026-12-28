#!/bin/sh
# Compila e gera o pacote .deb no diretório alvo/.
set -eu
cd "$(dirname "$0")/.."
versao=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arq=$(dpkg --print-architecture)
cargo build --release --locked
r=$(mktemp -d)
trap 'rm -rf "$r"' EXIT
chmod 755 "$r"
install -Dm755 -t "$r/usr/bin" target/release/gerenciador-tarefas
install -Dm755 -t "$r/usr/lib/gerenciador-tarefas" target/release/gerenciador-data target/release/gerenciador-business target/release/gerenciador-interface
install -Dm755 -t "$r/usr/lib/gerenciador-tarefas" empacotamento/kill-verificado
install -Dm644 -t "$r/usr/share/polkit-1/actions" empacotamento/gerenciador-tarefas.policy
install -Dm644 -t "$r/etc/gerenciador-tarefas" empacotamento/config/business.json empacotamento/config/data.json
install -Dm644 -t "$r/usr/share/applications" empacotamento/gerenciador-tarefas.desktop
install -Dm644 -t "$r/usr/share/icons/hicolor/scalable/apps" empacotamento/gerenciador-tarefas.svg
install -Dm644 -t "$r/usr/share/doc/gerenciador-tarefas" Business/contrato/business.openapi.json Data/contrato/data.openapi.json
mkdir -p "$r/DEBIAN"
printf '/etc/gerenciador-tarefas/business.json\n/etc/gerenciador-tarefas/data.json\n' > "$r/DEBIAN/conffiles"
cat > "$r/DEBIAN/control" <<F
Package: gerenciador-tarefas
Version: $versao
Architecture: $arq
Maintainer: Gerenciador de Tarefas <root@localhost>
Section: admin
Priority: optional
Installed-Size: $(du -sk "$r/usr" | cut -f1)
Depends: libc6 (>= 2.39), libgcc-s1, systemd, procps, polkitd, pkexec, libegl1, libgl1, libwayland-client0, libwayland-egl1, libwayland-cursor0, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6
Recommends: fonts-noto-core, pci.ids
Description: Gerenciador de tarefas para a área de trabalho
 Mostra processos, desempenho, programas de inicialização, usuários e serviços.
F
mkdir -p alvo
dpkg-deb --root-owner-group --build "$r" "alvo/gerenciador-tarefas_${versao}_${arq}.deb"
