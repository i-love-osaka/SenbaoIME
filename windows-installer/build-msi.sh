#!/bin/bash
# 重建 SenbaoIME-0.1.1.msi：刷新 stage 里的产物后跑 wixl，再用 msibuild 回填中文。
# 依赖：wixl + msibuild（apt 包 msitools）。WiX v5 在 Linux 上目录校验有 bug，不要用它建。
# 中文回填的原因：构建机 locale 是纯 ASCII，wixl/libmsi 按 ASCII 转换字符串，
# 中文在写入字符串池时被整条丢弃（ProductName 变空、列表显示 GUID）。
# 修法：先导入 _ForceCodepage 把字符串池切到 UTF-8(65001)，再用 SQL 回填
# 产品名/功能标题/降级提示/快捷方式名——回填后即为标准 MSI，与脚本无关。
set -e
cd "$(dirname "$0")"
REL=~/workspace/PureIME-src/target/x86_64-pc-windows-gnullvm/release
MSI=~/workspace/SenbaoIME-Win/SenbaoIME-0.1.1.msi
cp "$REL/senbao_tip.dll" "$REL/senbao-settings.exe" stage/
cp ~/workspace/SenbaoIME-Win/dict.bin stage/
cp ~/workspace/SenbaoIME-Win/convert/*.tsv stage/convert/
cp ~/workspace/PureIME-src/senbao-settings/senbao.ico stage/
wixl -a x64 -o "$MSI" SenbaoIME-wixl.wxs
printf '\r\n\r\n65001\t_ForceCodepage\r\n' > _ForceCodepage.idt
msibuild "$MSI" -i _ForceCodepage.idt \
  -q "UPDATE Property SET Value='森宝输入法' WHERE Property='ProductName'" \
  -q "UPDATE Feature SET Title='森宝输入法' WHERE Feature='Main'" \
  -q "UPDATE LaunchCondition SET Description='已安装更高版本的森宝输入法。' WHERE Condition='NOT WIX_DOWNGRADE_DETECTED'" \
  -q "UPDATE Shortcut SET Name='配置森宝' WHERE Shortcut='SettingsShortcut'"
echo "built: $MSI"
