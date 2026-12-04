#!/bin/bash
# make_icon.sh — 从 AppIcon-1024.png 生成 Senbao.icns（用 macOS 自带的 sips + iconutil）。
# 源图 AppIcon-1024.png 由定版图标 senbao-icon-v3.webp 转出（见仓库 README），
# 若要换图，替换 AppIcon-1024.png 后重跑本脚本即可。
set -e
cd "$(dirname "$0")"

SRC="AppIcon-1024.png"
if [ ! -f "$SRC" ]; then
  echo "缺少 $SRC（定版图标的 1024px PNG），无法生成图标" >&2
  exit 1
fi

ICONSET="Senbao.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
for size in 16 32 64 128 256 512; do
  sips -z $size $size "$SRC" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double "$SRC" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
# 1024 本身就是 512 的 @2x（上面循环已生成），补一张 512@2x 命名兜底
cp "$SRC" "$ICONSET/icon_512x512@2x.png"
iconutil -c icns "$ICONSET" -o "Resources/Senbao.icns"
rm -rf "$ICONSET"
echo "已生成 Resources/Senbao.icns"
