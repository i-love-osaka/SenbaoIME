#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""把 OpenCC 原始词典加工成 PureIME 引擎用的简繁转换表。

输入（data/raw/opencc/，来源与许可证见仓库根目录 DATA_SOURCES.md）：
  STPhrases.txt / STCharacters.txt   简→繁（词组级 / 字级）
  TSPhrases.txt / TSCharacters.txt   繁→简（词组级 / 字级）
输出（data/convert/）：
  s2t.tsv / t2s.tsv                  每行 `源<TAB>目标`，引擎启动时加载

加工规则（与 ime-core/src/convert.rs 的最长匹配算法配套）：
  - 字级与词组级合并为一张表：引擎按最长键优先匹配，词组天然压过单字，
    达到「词组级优先、减少一简对多繁误转」的效果（如 头发→頭髮 而非 頭發）。
  - 同键冲突时词组级覆盖字级（先读字级、后读词组级）。
  - OpenCC 一源多值时只取第一个值（OpenCC 官方排序的首选）。
  - 只保留源与目标均为纯 CJK 汉字、且源 != 目标的条目（输入法候选转换用，
    标点/字母类条目不需要；恒等条目省体积）。
  - 输出按 (键长降序, 键升序) 排序，保证构建结果确定性（引擎加载时
    自行计算最大键长，顺序本身不影响语义）。

用法：python3 tools/build_convert_data.py [--raw data/raw/opencc] [--out data/convert]
"""

import argparse
import os
import sys


def is_cjk(s):
    return bool(s) and all('\u3400' <= c <= '\u9fff' for c in s)


def read_opencc(path):
    """读 OpenCC 词典文件，返回 {源: 首选目标}。跳过注释与空行。"""
    table = {}
    with open(path, encoding='utf-8') as f:
        for line in f:
            line = line.rstrip('\n')
            if not line or line.startswith('#'):
                continue
            parts = line.split('\t')
            if len(parts) != 2:
                continue
            src, values = parts
            dst = values.split(' ')[0]
            if is_cjk(src) and is_cjk(dst) and src != dst:
                table[src] = dst
    return table


def build(raw_dir, chars_file, phrases_file):
    table = read_opencc(os.path.join(raw_dir, chars_file))
    table.update(read_opencc(os.path.join(raw_dir, phrases_file)))  # 词组级覆盖字级
    return table


def write_tsv(table, path):
    items = sorted(table.items(), key=lambda kv: (-len(kv[0]), kv[0]))
    with open(path, 'w', encoding='utf-8') as f:
        for src, dst in items:
            f.write(f"{src}\t{dst}\n")
    return len(items)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--raw', default='data/raw/opencc')
    ap.add_argument('--out', default='data/convert')
    args = ap.parse_args()

    os.makedirs(args.out, exist_ok=True)
    s2t = build(args.raw, 'STCharacters.txt', 'STPhrases.txt')
    t2s = build(args.raw, 'TSCharacters.txt', 'TSPhrases.txt')
    n1 = write_tsv(s2t, os.path.join(args.out, 's2t.tsv'))
    n2 = write_tsv(t2s, os.path.join(args.out, 't2s.tsv'))
    print(f"s2t.tsv: {n1} 条 -> {os.path.join(args.out, 's2t.tsv')}")
    print(f"t2s.tsv: {n2} 条 -> {os.path.join(args.out, 't2s.tsv')}")
    return 0


if __name__ == '__main__':
    sys.exit(main())
