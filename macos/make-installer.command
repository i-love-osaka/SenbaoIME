#!/bin/bash
# make-installer.command — 把森宝输入法打成标准 macOS 安装包（.pkg）。
#
# 正常软件的分发流程：pkg 的 payload 把 Senbao.app 装进
# /Library/Input Methods，postinstall 脚本在安装器（root 身份）里
# 完成属主修正、本体登记与输入菜单刷新——与豆包等输入法的
# 官方安装器走同一条系统安装通道，而不是手工 ditto。
#
# 产物：~/Desktop/Senbao-<版本>.pkg（未做苹果公证，本机/自有机器
# 安装时在「隐私与安全性」里放行或右键打开即可）。
set -euo pipefail
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
APP_NAME="SenbaoIME"
VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' Info.plist)"

echo "== 1/4 构建并安装（复用 build.command） =="
# build.command 在临时目录组装、装到 /Library 并本体登记；
# 打包原料就用 /Library 里这份刚装好的（工程目录不再留副本，
# 避免 LaunchServices 把同 ID 的两个包认成两个应用）。
./build.command

SRC_APP="/Library/Input Methods/$APP_NAME.app"
[ -d "$SRC_APP" ] || { echo "找不到装机产物 $SRC_APP"; exit 1; }

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
PKGROOT="$WORK/pkgroot"
SCRIPTS="$WORK/scripts"
mkdir -p "$PKGROOT/Library/Input Methods" "$SCRIPTS"

echo "== 2/4 准备 payload 与 postinstall =="
ditto "$SRC_APP" "$PKGROOT/Library/Input Methods/$APP_NAME.app"

cat > "$SCRIPTS/postinstall" <<'EOF'
#!/bin/bash
# 以 root 身份由安装器执行：修正属主、去隔离、本体登记、刷新菜单。
APP="/Library/Input Methods/SenbaoIME.app"
chown -R root:staff "$APP" 2>/dev/null
xattr -dr com.apple.quarantine "$APP" 2>/dev/null
# 系统级登记（root）
"$APP/Contents/MacOS/SenbaoIME" --register || true
# 当前登录用户的会话里再登记+启用一次（启用是按用户的）
CONSOLE_USER="$(stat -f %Su /dev/console 2>/dev/null || true)"
if [ -n "$CONSOLE_USER" ] && [ "$CONSOLE_USER" != "root" ]; then
  sudo -u "$CONSOLE_USER" "$APP/Contents/MacOS/SenbaoIME" --register || true
fi
killall TextInputMenuAgent 2>/dev/null
killall imklaunchagent 2>/dev/null
exit 0
EOF
chmod +x "$SCRIPTS/postinstall"

echo "== 3/4 pkgbuild 组件包 =="
pkgbuild \
  --root "$PKGROOT" \
  --scripts "$SCRIPTS" \
  --identifier "net.mrben.senbao.pkg" \
  --version "$VERSION" \
  "$WORK/SenbaoIME-component.pkg"

echo "== 4/4 productbuild 正式安装包 =="
OUT="$HOME/Desktop/SenbaoIME-$VERSION.pkg"
productbuild \
  --package "$WORK/SenbaoIME-component.pkg" \
  "$OUT"

echo
echo "✅ 安装包已生成：$OUT"
echo "   双击安装（会要开机密码）；若被拦：右键 → 打开，或到"
echo "   系统设置 → 隐私与安全性 → 仍要打开。"
echo "   装完到 系统设置 → 键盘 → 输入法 里添加「森宝输入法」。"
