# 数据来源与许可证

PureIME 的词库全部来自许可证清晰的开放数据，由 `dict-build` 编译为 `data/dict.bin`。
原始文件保存在 `data/raw/`，来源与获取日期如下（获取日期：2026-11-29）。

| 数据 | 用途 | 来源 | 许可证 |
|---|---|---|---|
| wubi86.dict.yaml | 五笔 86 码表（单字＋词组，含权重） | Rime 五笔：https://github.com/rime/rime-wubi/blob/master/wubi86.dict.yaml | LGPL-3.0（仓库 LICENSE，本地副本 `data/raw/rime-wubi_LICENSE`） |
| cedict_ts.u8 | 拼音词库（简体词→带声调拼音） | CC-CEDICT，MDBG 分发：https://www.mdbg.net/chinese/export/cedict/cedict_1_0_ts_utf-8_mdbg.txt.gz | CC BY-SA 4.0（CC-CEDICT 官方声明：https://cc-cedict.org/wiki/ ） |
| jieba_dict.txt | 词频（给拼音词条排序） | jieba 中文分词：https://github.com/fxsjy/jieba/blob/master/jieba/dict.txt | MIT（本地副本 `data/raw/jieba_LICENSE`） |
| opencc/STPhrases.txt、opencc/STCharacters.txt | 简→繁转换（词组级＋字级） | OpenCC：https://github.com/BYVoid/OpenCC/tree/master/data/dictionary | Apache 2.0（已核对仓库 LICENSE 原文为 Apache License 2.0；本地副本 `data/raw/opencc/opencc_LICENSE`；获取日期 2026-11-30） |
| opencc/TSPhrases.txt、opencc/TSCharacters.txt | 繁→简转换（词组级＋字级） | 同上 | Apache 2.0（同上） |

## 加工方式（dict-build 做了什么）

- **五笔**：取 Rime 词库 `...` 之后的条目，跳过以 `#` 开头的禁用条目与非小写字母编码；
  同 (码, 词) 取最大权重。共 136,916 条。
- **拼音**：取 CC-CEDICT 简体词（仅全 CJK 汉字、词长 1–8），拼音去声调数字与空格、
  `u:`/`ü` 转 `v` 作为查询键（如 `zhong1 hua2` → `zhonghua`）；词频查 jieba 表，缺失记 1。
  共 121,127 条。
- 两组条目各自按 (编码升序, 词频降序) 写入二进制词库，总计 4,682,748 字节（4.47 MiB）。

## 简繁转换数据的加工方式（tools/build_convert_data.py）

- 输入 OpenCC 四份词典，输出 `data/convert/s2t.tsv`（41,283 条）与
  `data/convert/t2s.tsv`（3,321 条），每行 `源<TAB>目标`。
- 字级与词组级合并为一张表：引擎（ime-core/src/convert.rs）按最长键优先匹配，
  词组天然压过单字，减少一简对多繁的误转（如 头发→頭髮、理发→理髮、
  出发→出發、干杯→乾杯 均有测试覆盖）。同键冲突时词组级覆盖字级；
  一源多值只取 OpenCC 排序的第一个值；只保留源与目标均为纯 CJK 汉字
  且源 != 目标的条目。
- 与 OpenCC 官方两遍算法（先词组整表、再字级）的差异与局限见 convert.rs 注释。

## 许可合规说明

- 五笔码表数据为 LGPL-3.0：以数据文件形式随附使用、保留本说明与许可证副本；
  若将来 PureIME 整体开源，许可证组合需再做一次兼容性确认（本阶段仅内部试用）。
- CC-CEDICT 为 CC BY-SA 4.0：使用须署名（本文件即署名），衍生数据库同协议分享。
- jieba 词频为 MIT：保留许可证副本即可。
- OpenCC 词典为 Apache 2.0：保留许可证副本与本署名说明即可使用与再分发。
