#!/bin/bash
# build.command — 森宝输入法一键构建 + 安装（在 Mac 上双击或终端运行）。
#
# 做的事：
#   1) cargo build --release 编出引擎静态库 libime_core.a
#   2) 生成图标 Senbao.icns（若不存在）
#   3) swiftc 编译 Swift 外壳并链接静态库与系统框架
#   4) 组装 Senbao.app（词库 dict.bin、简繁表 convert/ 一并打进 Resources）
#   5) 签名（有固定自签名身份优先，否则临时签名）
#   6) 安装到 ~/Library/Input Methods/ 并启动一次完成注册
# 完成后请到「系统设置 → 键盘 → 输入法（编辑…）→ ＋ → 中文」里添加「森宝输入法」；
# 若列表里没有，注销账户重新登录一次再看（输入法注册偶尔需要）。
set -e
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"

APP_NAME="SenbaoIME"
# 组装到临时目录，不要在工程里留 .app 副本：同 ID 的第二个包会让
# LaunchServices/TCC 把森宝认成两个应用（隐私列表出现两条、图标解析错乱，
# 2026-12-01 实测）。构建结束自动清掉临时目录。
STAGE="$(mktemp -d /tmp/senbao-build.XXXXXX)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/$APP_NAME.app"
# 装到系统级 /Library/Input Methods（与豆包等输入法同级）：
# 实测装在 ~/Library/Input Methods 时 TIS 始终不收录（登记转储 0 条），改走系统级。
INSTALL_DIR="/Library/Input Methods"

echo "== 1/6 构建 Rust 引擎静态库 =="
# 只构建引擎库：工作区里还有 Windows 专用的 senbao-tip 等 crate，
# 全量构建在 Mac 上必然失败（2026-12-03 实测 43 个错误）。
(cd "$ROOT" && cargo build --release -p ime-core)
STATIC_LIB="$ROOT/target/release/libime_core.a"
if [ ! -f "$STATIC_LIB" ]; then
  echo "静态库没生成：$STATIC_LIB" >&2
  exit 1
fi

echo "== 2/6 图标 =="
if [ ! -f "Resources/Senbao.icns" ]; then
  ./make_icon.sh
fi

echo "== 3/6 编译 Swift 外壳 =="
swiftc -O \
  -target arm64-apple-macosx13.0 \
  -o "$ROOT/macos/Senbao-bin" \
  Sources/main.swift Sources/PureIMEFFI.swift Sources/SenbaoInputController.swift Sources/CandidateWindow.swift Sources/SettingsWindow.swift Sources/ShiftTapMonitor.swift Sources/DictUpdater.swift \
  -import-objc-header include/bridging.h \
  -I include \
  -L "$ROOT/target/release" -lime_core \
  -framework AppKit -framework InputMethodKit -framework Carbon -framework CoreGraphics -framework CryptoKit

echo "== 4/6 组装 $APP_NAME.app =="
rm -rf "$APP"
rm -rf "$ROOT/macos/Senbao.app" # 改名过渡：清掉旧名本地产物
rm -rf "$ROOT/macos/$APP_NAME.app" # 历史遗留的工程内副本：同上，不许留
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/convert"
mv "$ROOT/macos/Senbao-bin" "$APP/Contents/MacOS/$APP_NAME"
cp Info.plist "$APP/Contents/Info.plist"
cp Resources/Senbao.icns "$APP/Contents/Resources/"
cp Resources/menu_icon.pdf Resources/menu_icon.png "Resources/menu_icon@2x.png" "$APP/Contents/Resources/"
cp -R Resources/zh-Hans.lproj Resources/en.lproj "$APP/Contents/Resources/"
cp "$ROOT/data/dict.bin" "$APP/Contents/Resources/"
cp "$ROOT/data/convert/s2t.tsv" "$ROOT/data/convert/t2s.tsv" "$APP/Contents/Resources/convert/"

echo "== 5/6 签名 =="
# 固定自签名身份让重装后系统授权/注册更稳定（SnapStrip 的经验）；
# 有 "Senbao Signing" 或 "SnapStrip Signing" 任一身份就用它，没有则临时签名。
SIGN_ID=""
for name in "Senbao Signing" "SnapStrip Signing"; do
  if security find-identity -v -p codesigning 2>/dev/null | grep -q "$name"; then
    SIGN_ID="$name"
    break
  fi
done
if [ -n "$SIGN_ID" ]; then
  codesign --force --sign "$SIGN_ID" "$APP"
  echo "已用固定身份签名：$SIGN_ID"
else
  codesign --force --sign - "$APP"
  echo "已用临时签名（重装后系统设置里可能需要重新添加输入法）"
fi

echo "== 6/6 安装到 $INSTALL_DIR（需要输入一次开机密码） =="
# 必须用 -f 全路径匹配强杀：实测 pkill -x 按进程名匹配不到 IMK 常驻进程，
# 旧进程会顶着磁盘上的新二进制继续服务，造成「装了新版还是旧行为」的假象（2026-12-03 实测）。
pkill -9 -f "$APP_NAME" 2>/dev/null || true
pkill -9 -f "Senbao.app" 2>/dev/null || true # 改名过渡：旧名进程
sudo mkdir -p "$INSTALL_DIR"
sudo rm -rf "$INSTALL_DIR/$APP_NAME.app"
sudo rm -rf "$INSTALL_DIR/Senbao.app" # 改名过渡：旧名包与新包同 ID，必须清掉
sudo ditto "$APP" "$INSTALL_DIR/$APP_NAME.app"
# 去掉可能从打包/传输带上的隔离标记，并强制 LaunchServices 重新登记这个包
sudo xattr -dr com.apple.quarantine "$INSTALL_DIR/$APP_NAME.app" 2>/dev/null || true
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$INSTALL_DIR/$APP_NAME.app" || true
# 属主对齐系统级输入法（豆包为 root:staff）：ditto 以 root 运行会保留源属主，必须改回 root
sudo chown -R root:staff "$INSTALL_DIR/$APP_NAME.app" || true
# 由 app 本体登记并启用（--register 模式：登记完即退出，不进输入法常驻）
sudo "$INSTALL_DIR/$APP_NAME.app/Contents/MacOS/$APP_NAME" --register || true
# 安装后再杀一次：编译期间若旧进程被系统拉起过，它跑的仍是旧二进制，
# ditto 换掉磁盘文件也不会换掉它（2026-12-03 实测：装完新版仍是旧行为）。
pkill -9 -f "$APP_NAME" 2>/dev/null || true
# 启动一次完成注册（后台进程，启动后无窗口是正常现象）
open "$INSTALL_DIR/$APP_NAME.app" || true

cat <<'EOF'

✅ 森宝输入法已安装。启用步骤：
   系统设置 → 键盘 → 输入法一栏点「编辑…」→ 左下「＋」
   → 左侧选「中文」→ 选「森宝输入法」→ 添加。
   若列表里没有：注销账户重新登录后再试。
   切换到森宝后，点菜单栏输入法图标旁的菜单可切混打/纯拼音、简体/繁体。
EOF
