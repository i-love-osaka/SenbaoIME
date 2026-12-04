# 森宝输入法 Senbao IME

一款五笔拼音**混打**输入法，支持 macOS 与 Windows。以儿子的名字命名。

不用切换模式：五笔和拼音在同一个输入框里直接混打，哪个顺手用哪个。
全离线运行，不收集、不上传任何输入内容；自学习只存在本机。

## 特色

- **五笔 86 版混打**：直接打五笔码，拼音也同时出候选，不用前缀、不用切模式
- **临时拼音**：按 `；` 进入，打完一个字自动回到混打；连按两下 `；` 输入真分号；
  组字中按 `；` 是选第 2 个候选
- **可切纯拼音**，也可切繁体输出
- **Shift 单击**临时切英文（可关）
- **候选带五笔码**：拼音打出词时也能顺带记五笔码，越打越熟
- **词库每月更新**：客户端每月自动检查一次新词库，也可在设置里手动检查；
  词库通过 [ime.lovelyben.com](https://ime.lovelyben.com) 的公开接口征集与发布，
  欢迎提词（接口说明见站点的 `/api/v1/lexicon/guide`）
- **极简**：没有皮肤、没有云同步、没有广告弹窗，就是打字

## 下载与安装

到 [Releases](../../releases) 页下载：

- **macOS**：`SenbaoIME-0.1.1.pkg`（Apple Silicon，未做 Apple 公证，首次打开如被拦截，
  请在「系统设置 → 隐私与安全性」里放行）。装好后在菜单栏输入法菜单里添加「森宝输入法」。
- **Windows**：`SenbaoIME-0.1.1.msi`（x64）。装好后开始菜单有「配置森宝」打开设置。

## 快捷键

| 按键 | 作用 |
|---|---|
| `Shift` 单击 | 临时英文开/关 |
| `Ctrl+Shift+P` | 混打 / 纯拼音切换 |
| `Ctrl+Shift+F` | 简体 / 繁体切换 |
| `；` | 临时拼音（组字中 = 选第 2 候选） |
| 空格 | 选当前高亮候选 |
| 数字 `1`–`9` | 按序号选词 |
| 方向键 | 移动高亮 |
| `PageUp` / `PageDown`、`-` / `=` | 翻页 |
| 回车 | 上屏原始字母 |
| `Esc` | 取消组字 |

## 从源码构建

仓库是一个 Rust 工作区（引擎与平台无关，macOS 外壳是 Swift，Windows 外壳是 Rust/TSF）：

```
ime-core/         引擎：五笔+拼音查询、排序、简繁转换、C FFI
dict-build/       把 data/raw/ 的开放数据编译成 data/dict.bin
pureime-cli/      命令行试打工具
macos/            macOS 外壳（Swift + InputMethodKit）
senbao-tip/       Windows 外壳（TSF 文本服务 DLL）
senbao-settings/  Windows 设置窗口（egui）
windows-installer/ Windows MSI 打包（wixl）
data/             dict.bin（已编译词库）、convert/ 简繁表、raw/ 原始数据
tools/            简繁转换表生成脚本
```

引擎与 CLI（任意平台）：

```sh
cargo build --release
cargo run --release -p dict-build   # 重新生成 data/dict.bin
./target/release/pureime-cli kh     # 试打
cargo test --release                # 全部测试
```

macOS 应用（在 Mac 上）：

```sh
cd macos && ./build.command          # 构建并安装到 /Library/Input Methods
./make-installer.command             # 打 .pkg 安装包
```

Windows（交叉编译，x86_64-pc-windows-gnullvm）：

```sh
cargo build --release --target x86_64-pc-windows-gnullvm -p senbao-tip -p senbao-settings
cd windows-installer && ./build-msi.sh   # 需要 wixl / msitools
```

## 排序规则

同一输入同时查五笔与拼音，合并去重后分组排序：五笔精确 → 拼音精确 →
五笔前缀 → 拼音前缀；同组内按有效词频（静态词频 + 本机自学习加成）降序。

## 词库数据与许可证

词库全部来自开放数据（Rime 五笔、CC-CEDICT、jieba 词频、OpenCC 简繁词典），
来源、许可证与加工方式见 [DATA_SOURCES.md](DATA_SOURCES.md)；
**数据文件遵循各自的上游许可证**（其中五笔码表 LGPL-3.0、CC-CEDICT CC BY-SA 4.0）。

本仓库的**代码**以 [MIT 许可证](LICENSE) 开源。

## 作者

Ben Zhang（[@i-love-osaka](https://github.com/i-love-osaka)）· [mrben.net](https://mrben.net)
