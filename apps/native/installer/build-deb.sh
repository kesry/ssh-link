#!/usr/bin/env bash
# 为原生桌面端构建 .deb 安装包（不依赖任何 webview 运行时）。
#
# 用法：build-deb.sh <版本号> <deb架构: amd64|arm64> <二进制路径> <输出目录>
set -euo pipefail

VERSION="${1:?缺少版本号}"
DEB_ARCH="${2:?缺少架构}"
BIN="${3:?缺少二进制路径}"
OUT_DIR="${4:?缺少输出目录}"

PKG="ssh-link-native"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p "$STAGE/DEBIAN" \
         "$STAGE/usr/bin" \
         "$STAGE/usr/share/applications"

install -m 0755 "$BIN" "$STAGE/usr/bin/$PKG"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: $PKG
Version: $VERSION
Section: net
Priority: optional
Architecture: $DEB_ARCH
Maintainer: kesry <2011939212@qq.com>
Homepage: https://github.com/kesry/ssh-link
Depends: libxkbcommon0, libwayland-client0, libgl1, libx11-6
Description: SSH LINK 原生桌面端
 SSH/SFTP 终端客户端，原生界面（egui），不依赖 webview。
EOF

cat > "$STAGE/usr/share/applications/$PKG.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=SSH LINK
Comment=SSH / SFTP 终端客户端
Exec=$PKG
Icon=utilities-terminal
Terminal=false
Categories=Network;RemoteAccess;
EOF

mkdir -p "$OUT_DIR"
DEB_FILE="$OUT_DIR/${PKG}_${VERSION}_${DEB_ARCH}.deb"
dpkg-deb --build --root-owner-group "$STAGE" "$DEB_FILE"
echo "已生成 $DEB_FILE"
