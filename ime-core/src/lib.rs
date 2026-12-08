//! PureIME 引擎核心：五笔 86 + 拼音混打候选引擎。
//!
//! 设计原则：非常克制——纯 Rust 标准库、无网络、平台无关。
//! 词库为紧凑二进制格式（见 dict-build），加载时只建偏移索引，
//! 查询走排序数组 + 二分查找。
//!
//! 混打排序规则（v1，可调）：
//!   组 0 五笔精确全码 → 组 1 五笔前缀 → 组 2 拼音精确 → 组 3 拼音前缀；
//!   同组内按有效词频降序（静态词频 + 用户学习加成）；跨组按文本去重，保留最优组。

pub mod convert;
pub mod ffi;

pub use convert::{Converter, Script};

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 输入模式：五笔拼音混打，或纯拼音。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Mixed,
    PinyinOnly,
}

/// 分页查询时收集候选的上限（超过这个数的候选在输入法里翻不到，
/// 收集再多只是浪费；total 字段即按此上限截断后的总数）。
pub const CANDIDATE_CAP: usize = 2000;

/// 候选来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Wubi,
    Pinyin,
}

impl Source {
    /// CLI 显示用的来源标记。
    pub fn tag(self) -> &'static str {
        match self {
            Source::Wubi => "五",
            Source::Pinyin => "拼",
        }
    }
}

/// 一条候选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    pub source: Source,
    /// true = 输入与编码完全相等（全码/全拼命中）；false = 前缀候选。
    pub exact: bool,
    /// 静态词频（来源原始权重）。
    pub freq: u32,
    /// 该词的五笔 86 编码（候选窗显示用）：五笔候选取其条目编码，
    /// 拼音候选反查五笔词库，查不到的多字词按 86 组词规则由单字码拼出；
    /// 实在无码时为空串（不显示）。
    pub wubi_code: String,
}

/// 排序可调参数。v1 用默认值，后续按用户手感调整。
#[derive(Debug, Clone)]
pub struct RankConfig {
    /// 用户每学习一次给该词的加成（与静态词频同量纲比较前会乘算放大，仅组内生效）。
    pub user_learn_bonus: u64,
    /// 前缀查询时单组最多扫描的条目数（防极端输入拖慢）。
    pub max_prefix_scan: usize,
}

impl Default for RankConfig {
    fn default() -> Self {
        RankConfig {
            user_learn_bonus: 1 << 40,
            max_prefix_scan: 65_536,
        }
    }
}

/// 词库的一个分区（五笔或拼音）：条目按 (编码升序, 词频降序) 排列。
struct Section {
    codes: Vec<u8>,
    code_off: Vec<u32>,
    code_len: Vec<u8>,
    words: Vec<u8>,
    word_off: Vec<u32>,
    word_len: Vec<u8>,
    freq: Vec<u32>,
}

impl Section {
    fn len(&self) -> usize {
        self.freq.len()
    }

    fn code(&self, i: usize) -> &str {
        let off = self.code_off[i] as usize;
        let len = self.code_len[i] as usize;
        // 词库由 dict-build 生成，编码必为 ASCII；兜底用 lossy 转换防 panic。
        std::str::from_utf8(&self.codes[off..off + len]).unwrap_or("")
    }

    fn word(&self, i: usize) -> &str {
        let off = self.word_off[i] as usize;
        let len = self.word_len[i] as usize;
        std::str::from_utf8(&self.words[off..off + len]).unwrap_or("")
    }

    /// 单调谓词二分：返回第一个使 pred 为 false 的下标（pred 须先真后假）。
    fn partition(&self, mut pred: impl FnMut(usize) -> bool) -> usize {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if pred(mid) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// 返回所有「编码以 key 为前缀（含相等）」条目的下标区间 [lo, hi)。
    fn prefix_range(&self, key: &str) -> (usize, usize) {
        let lo = self.partition(|i| self.code(i) < key);
        let hi = self.partition(|i| self.code(i) < key || self.code(i).starts_with(key));
        (lo, hi)
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.pos + n > self.buf.len() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "dict.bin 截断"));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u32(&mut self) -> io::Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn read_section(r: &mut Reader, n: usize) -> io::Result<Section> {
    let codes_len = r.u32()? as usize;
    let codes = r.take(codes_len)?.to_vec();
    let code_len = r.take(n)?.to_vec();
    let words_len = r.u32()? as usize;
    let words = r.take(words_len)?.to_vec();
    let word_len = r.take(n)?.to_vec();
    let freq_bytes = r.take(4 * n)?;
    let mut freq = Vec::with_capacity(n);
    for i in 0..n {
        freq.push(u32::from_le_bytes([
            freq_bytes[4 * i],
            freq_bytes[4 * i + 1],
            freq_bytes[4 * i + 2],
            freq_bytes[4 * i + 3],
        ]));
    }
    // 由长度数组算偏移（前缀和），加载即用、零拷贝查询。
    let mut code_off = Vec::with_capacity(n);
    let mut acc = 0u32;
    for &l in &code_len {
        code_off.push(acc);
        acc += l as u32;
    }
    let mut word_off = Vec::with_capacity(n);
    let mut acc = 0u32;
    for &l in &word_len {
        word_off.push(acc);
        acc += l as u32;
    }
    Ok(Section {
        codes,
        code_off,
        code_len,
        words,
        word_off,
        word_len,
        freq,
    })
}

/// 引擎：持有词库与用户学习词频。
pub struct Engine {
    wubi: Section,
    pinyin: Section,
    /// 词 → 五笔码反查表（加载时由五笔分区全量构建，同词取最长码、
    /// 同长取最高权重）：给拼音候选补五笔码显示用。
    wubi_by_word: HashMap<String, String>,
    config: RankConfig,
    /// (输入串, 词) -> 用户选用次数。
    user_freq: HashMap<(String, String), u32>,
    user_file: Option<PathBuf>,
    /// 当前输入模式（默认混打）。
    mode: InputMode,
    /// 当前输出字形（默认简体）。
    script: Script,
    /// 简繁转换器（未加载时字形转换不生效，候选原样输出）。
    converter: Option<Converter>,
}

impl Engine {
    /// 从 dict.bin 加载词库。
    pub fn load(dict_path: &Path) -> io::Result<Engine> {
        let buf = fs::read(dict_path)?;
        Self::from_bytes(&buf)
    }

    pub fn from_bytes(buf: &[u8]) -> io::Result<Engine> {
        let mut r = Reader { buf, pos: 0 };
        let magic = r.take(4)?;
        if magic != b"PIME" {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "dict.bin 魔数不对"));
        }
        let version = r.u32()?;
        if version != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("dict.bin 版本不支持: {version}"),
            ));
        }
        let wubi_n = r.u32()? as usize;
        let pinyin_n = r.u32()? as usize;
        let wubi = read_section(&mut r, wubi_n)?;
        let pinyin = read_section(&mut r, pinyin_n)?;
        // 构建词 → 五笔码反查表：同词多条时取最长编码（全码优先于简码），
        // 同长取权重最高者。
        let mut best: HashMap<&str, (&str, u32)> = HashMap::with_capacity(wubi.len());
        for i in 0..wubi.len() {
            let (code, word, freq) = (wubi.code(i), wubi.word(i), wubi.freq[i]);
            let replace = match best.get(word) {
                None => true,
                Some((old_code, old_freq)) => {
                    code.len() > old_code.len()
                        || (code.len() == old_code.len() && freq > *old_freq)
                }
            };
            if replace {
                best.insert(word, (code, freq));
            }
        }
        let wubi_by_word: HashMap<String, String> = best
            .into_iter()
            .map(|(w, (c, _))| (w.to_string(), c.to_string()))
            .collect();
        Ok(Engine {
            wubi,
            pinyin,
            wubi_by_word,
            config: RankConfig::default(),
            user_freq: HashMap::new(),
            user_file: None,
            mode: InputMode::Mixed,
            script: Script::Simplified,
            converter: None,
        })
    }

    pub fn mode(&self) -> InputMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: InputMode) {
        self.mode = mode;
    }

    pub fn script(&self) -> Script {
        self.script
    }

    pub fn set_script(&mut self, script: Script) {
        self.script = script;
    }

    /// 挂载简繁转换器（从 data/convert/ 目录加载后传入）。
    pub fn set_converter(&mut self, converter: Converter) {
        self.converter = Some(converter);
    }

    pub fn converter_loaded(&self) -> bool {
        self.converter.is_some()
    }

    /// 按当前输出字形转换一条候选文本（无转换器时原样返回）。
    fn convert_out(&self, text: &str) -> String {
        match &self.converter {
            Some(c) => c.convert(text, self.script),
            None => text.to_string(),
        }
    }

    pub fn with_config(mut self, config: RankConfig) -> Self {
        self.config = config;
        self
    }

    pub fn wubi_count(&self) -> usize {
        self.wubi.len()
    }

    pub fn pinyin_count(&self) -> usize {
        self.pinyin.len()
    }

    /// 设置用户词频文件并加载已有记录（文件格式：每行 `输入<TAB>词<TAB>次数`）。
    pub fn load_user_freq(&mut self, path: &Path) -> io::Result<()> {
        self.user_file = Some(path.to_path_buf());
        if let Ok(content) = fs::read_to_string(path) {
            for line in content.lines() {
                let mut it = line.split('\t');
                if let (Some(input), Some(text), Some(count)) =
                    (it.next(), it.next(), it.next())
                {
                    if let Ok(c) = count.parse::<u32>() {
                        self.user_freq
                            .insert((input.to_string(), text.to_string()), c);
                    }
                }
            }
        }
        Ok(())
    }

    /// 记录一次用户选词，并（若设了文件）立即持久化。
    ///
    /// 学习记录统一以词库原文（简体）为键：若当前输出为繁体，
    /// 传入的词是繁体显示文本，先经转换器转回简体再存，
    /// 保证切换字形后学习效果不丢。
    pub fn learn(&mut self, input: &str, text: &str) -> io::Result<()> {
        let stored;
        let text = if self.script == Script::Traditional {
            match &self.converter {
                Some(c) => {
                    stored = c.convert(text, Script::Simplified);
                    stored.as_str()
                }
                None => text,
            }
        } else {
            text
        };
        let key = (input.to_string(), text.to_string());
        *self.user_freq.entry(key).or_insert(0) += 1;
        if let Some(path) = &self.user_file {
            let mut lines: Vec<String> = self
                .user_freq
                .iter()
                .map(|((i, t), c)| format!("{i}\t{t}\t{c}"))
                .collect();
            lines.sort();
            fs::write(path, lines.join("\n") + "\n")?;
        }
        Ok(())
    }

    fn user_bonus(&self, input: &str, text: &str) -> u64 {
        self.user_freq
            .get(&(input.to_string(), text.to_string()))
            .map(|&c| c as u64 * self.config.user_learn_bonus)
            .unwrap_or(0)
    }

    /// 查一个词的五笔码（候选显示用）：先查反查表；多字词不在表中时，
    /// 按 86 组词规则用单字全码拼：双字各取前两码、三字前两字各一码＋
    /// 末字两码、四字各取一码、五字以上取前三字与末字各一码。
    /// 任一字无码或码长不足时返回空串（不显示，宁缺毋错）。
    fn lookup_wubi(&self, text: &str) -> String {
        if let Some(code) = self.wubi_by_word.get(text) {
            return code.clone();
        }
        let chars: Vec<char> = text.chars().collect();
        if chars.len() < 2 {
            return String::new();
        }
        let mut codes: Vec<&String> = Vec::with_capacity(chars.len());
        for c in &chars {
            match self.wubi_by_word.get(&c.to_string()) {
                Some(code) => codes.push(code),
                None => return String::new(),
            }
        }
        // 按规则取码拼串，任一段码长不足即放弃（返回空串）。
        let mut out = String::with_capacity(4);
        let mut push = |i: usize, n: usize| -> bool {
            let c = codes[i].as_str();
            if c.len() >= n {
                out.push_str(&c[..n]);
                true
            } else {
                false
            }
        };
        let ok = match chars.len() {
            2 => push(0, 2) && push(1, 2),
            3 => push(0, 1) && push(1, 1) && push(2, 2),
            4 => push(0, 1) && push(1, 1) && push(2, 1) && push(3, 1),
            _ => push(0, 1) && push(1, 1) && push(2, 1) && push(chars.len() - 1, 1),
        };
        if ok { out } else { String::new() }
    }

    /// 混打查询：同一输入同时走五笔与拼音，合并排序后返回至多 `limit` 条候选。
    /// 走引擎当前模式（混打/纯拼音）与当前输出字形。
    pub fn candidates(&self, input: &str, limit: usize) -> Vec<Candidate> {
        self.candidates_inner(input, limit, self.mode == InputMode::PinyinOnly)
    }

    /// 指定是否纯拼音的查询（外壳的临时拼音状态用：临时拼音期间强制纯拼音，
    /// 不改引擎持久模式）。输出仍按当前字形转换。
    pub fn candidates_with(&self, input: &str, limit: usize, pinyin_only: bool) -> Vec<Candidate> {
        self.candidates_inner(input, limit, pinyin_only)
    }

    /// 分页查询：返回 (本页候选, 总数)。总数按 CANDIDATE_CAP 截断。
    /// `page` 从 0 起；越界页返回空 vec 与真实总数。
    pub fn candidates_page(
        &self,
        input: &str,
        page: usize,
        page_size: usize,
        pinyin_only: bool,
    ) -> (Vec<Candidate>, usize) {
        if page_size == 0 {
            return (Vec::new(), 0);
        }
        let all = self.candidates_inner(input, CANDIDATE_CAP, pinyin_only);
        let total = all.len();
        let start = page.saturating_mul(page_size);
        if start >= total {
            return (Vec::new(), total);
        }
        let end = (start + page_size).min(total);
        (all[start..end].to_vec(), total)
    }

    fn candidates_inner(&self, input: &str, limit: usize, pinyin_only: bool) -> Vec<Candidate> {
        let input: String = input
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_ascii_lowercase())
            .take(32)
            .collect();
        if input.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut raw: Vec<Candidate> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        // 组顺序：五笔精确 → 拼音精确 → 五笔前缀 → 拼音前缀。
        // 拼音精确命中排在五笔前缀之前：短拼音（如 ai 的「爱」）不再被
        // 几百个五笔前缀候选挤出候选窗（2026-11-29 用户定）。
        // 纯拼音时跳过五笔两组。收集上限比 limit 多留一倍余量：
        // 字形转换后可能出现重复（如多条简体候选转为同一繁体），去重后仍够 limit 条。
        let collect_limit = limit.saturating_mul(2).min(CANDIDATE_CAP);
        let groups: &[(&Section, Source, bool)] = if pinyin_only {
            &[
                (&self.pinyin, Source::Pinyin, true),
                (&self.pinyin, Source::Pinyin, false),
            ]
        } else {
            &[
                (&self.wubi, Source::Wubi, true),
                (&self.pinyin, Source::Pinyin, true),
                (&self.wubi, Source::Wubi, false),
                (&self.pinyin, Source::Pinyin, false),
            ]
        };
        for (section, source, want_exact) in groups {
            if raw.len() >= collect_limit {
                break;
            }
            self.collect_group(
                section,
                *source,
                &input,
                *want_exact,
                collect_limit,
                &mut raw,
                &mut seen,
            );
        }
        // 输出层字形转换 + 转换后去重（保留先出现者），最后截断到 limit。
        let mut out: Vec<Candidate> = Vec::with_capacity(limit.min(raw.len()));
        let mut seen_out: HashSet<String> = HashSet::new();
        for mut cand in raw {
            cand.text = self.convert_out(&cand.text);
            if seen_out.insert(cand.text.clone()) {
                out.push(cand);
                if out.len() >= limit {
                    break;
                }
            }
        }
        // 纯拼音模式下候选窗不显示五笔码（2026-12-08 用户定）：切到纯拼音
        // 就是不想看五笔编码。判据用引擎持久模式——临时拼音（；进入）不改
        // 持久模式，仍照常显示，不受影响。外壳对空码本就不绘制，无需改动。
        if self.mode == InputMode::PinyinOnly {
            for cand in &mut out {
                cand.wubi_code.clear();
            }
        }
        out
    }

    fn collect_group(
        &self,
        section: &Section,
        source: Source,
        input: &str,
        want_exact: bool,
        limit: usize,
        out: &mut Vec<Candidate>,
        seen: &mut HashSet<String>,
    ) {
        let (lo, hi) = section.prefix_range(input);
        let mut idx: Vec<usize> = Vec::new();
        let mut scanned = 0usize;
        for i in lo..hi {
            if scanned >= self.config.max_prefix_scan {
                break;
            }
            scanned += 1;
            let is_exact = section.code(i) == input;
            if is_exact == want_exact {
                idx.push(i);
            }
        }
        // 组内按有效词频降序（静态词频 + 用户学习加成）；同频保持词库原序（稳定排序）。
        idx.sort_by_key(|&i| {
            std::cmp::Reverse(
                section.freq[i] as u64 + self.user_bonus(input, section.word(i)),
            )
        });
        for i in idx {
            if out.len() >= limit {
                break;
            }
            let text = section.word(i);
            if seen.insert(text.to_string()) {
                // 五笔码显示统一走反查表（同词取全码）：同一个词不管从
                // 五笔还是拼音命中、打的是简码还是全码，显示的都是它的
                // 全码，前后一致（中恒为 khhk，不随输入变 kh）。
                let wubi_code = self.lookup_wubi(text);
                out.push(Candidate {
                    text: text.to_string(),
                    source,
                    exact: want_exact,
                    freq: section.freq[i],
                    wubi_code,
                });
            }
        }
    }
}
