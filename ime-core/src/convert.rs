//! 简繁转换：候选输出前的字形转换层（词库只维护简体一份）。
//!
//! 数据来自 OpenCC 词典（Apache 2.0，见仓库根目录 DATA_SOURCES.md），
//! 由 tools/build_convert_data.py 加工为 data/convert/{s2t,t2s}.tsv：
//! 字级与词组级合并为一张表，本模块按「最长键优先」逐段匹配——
//! 词组天然压过单字，减少一简对多繁的误转（如 头发→頭髮 而非 頭發、
//! 理发→理髮、出 发→出發、干杯→乾杯）。
//!
//! 已知局限：与 OpenCC 官方「先词组整表扫描、再字级扫描」的两遍算法相比，
//! 单遍最长匹配在极少数词组互相重叠的边界情形下结果可能不同；
//! 一简对多繁的语义消歧（如 干/发 在词组表未覆盖的生僻组合）仍可能不准。
//! 这是克制原则下的取舍：转换表覆盖常用词组，剩余按字级首选转换。

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

/// 输出字形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Simplified,
    Traditional,
}

/// 简繁转换器：持有简→繁、繁→简两张表。
pub struct Converter {
    s2t: HashMap<String, String>,
    t2s: HashMap<String, String>,
    s2t_max_key: usize, // 以 char 数计
    t2s_max_key: usize,
}

fn parse_tsv(content: &str) -> (HashMap<String, String>, usize) {
    let mut map = HashMap::new();
    let mut max_key = 1usize;
    for line in content.lines() {
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once('\t') {
            max_key = max_key.max(k.chars().count());
            map.insert(k.to_string(), v.to_string());
        }
    }
    (map, max_key)
}

impl Converter {
    /// 从 TSV 文本构建（测试与内存数据用）。
    pub fn from_tsv(s2t_tsv: &str, t2s_tsv: &str) -> Converter {
        let (s2t, s2t_max_key) = parse_tsv(s2t_tsv);
        let (t2s, t2s_max_key) = parse_tsv(t2s_tsv);
        Converter {
            s2t,
            t2s,
            s2t_max_key,
            t2s_max_key,
        }
    }

    /// 从目录加载 s2t.tsv 与 t2s.tsv（data/convert/）。
    pub fn load(dir: &Path) -> io::Result<Converter> {
        let s2t = fs::read_to_string(dir.join("s2t.tsv"))?;
        let t2s = fs::read_to_string(dir.join("t2s.tsv"))?;
        Ok(Self::from_tsv(&s2t, &t2s))
    }

    pub fn s2t_len(&self) -> usize {
        self.s2t.len()
    }

    pub fn t2s_len(&self) -> usize {
        self.t2s.len()
    }

    /// 把文本转换到目标字形。to == Simplified 时走繁→简表，反之走简→繁表。
    pub fn convert(&self, text: &str, to: Script) -> String {
        let (map, max_key) = match to {
            Script::Traditional => (&self.s2t, self.s2t_max_key),
            Script::Simplified => (&self.t2s, self.t2s_max_key),
        };
        if map.is_empty() {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < chars.len() {
            // 最长键优先：在当前位置尝试 max_key..=1 长度的子串。
            let mut matched = false;
            let upper = max_key.min(chars.len() - i);
            for len in (1..=upper).rev() {
                let cand: String = chars[i..i + len].iter().collect();
                if let Some(dst) = map.get(&cand) {
                    out.push_str(dst);
                    i += len;
                    matched = true;
                    break;
                }
            }
            if !matched {
                out.push(chars[i]);
                i += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mini() -> Converter {
        // 小表验证算法本身（词组压单字、最长优先、未覆盖字原样）。
        Converter::from_tsv(
            "头发\t頭髮\n发\t發\n头\t頭\n干杯\t乾杯\n干\t幹\n爱\t愛\n",
            "頭髮\t头发\n發\t发\n頭\t头\n愛\t爱\n",
        )
    }

    #[test]
    fn phrase_beats_char() {
        let c = mini();
        assert_eq!(c.convert("头发", Script::Traditional), "頭髮");
        assert_eq!(c.convert("干杯", Script::Traditional), "乾杯");
        assert_eq!(c.convert("出发", Script::Traditional), "出發"); // 出 不在表中原样，发走字级
        assert_eq!(c.convert("爱", Script::Traditional), "愛");
    }

    #[test]
    fn traditional_to_simplified() {
        let c = mini();
        assert_eq!(c.convert("頭髮", Script::Simplified), "头发");
        assert_eq!(c.convert("愛", Script::Simplified), "爱");
    }

    #[test]
    fn identity_and_empty() {
        let c = mini();
        assert_eq!(c.convert("", Script::Traditional), "");
        assert_eq!(c.convert("中文", Script::Traditional), "中文");
        assert_eq!(c.convert("中文", Script::Simplified), "中文");
    }
}
