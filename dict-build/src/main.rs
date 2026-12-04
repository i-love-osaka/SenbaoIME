//! PureIME 词库构建工具：把开放数据源编译成紧凑二进制词库 dict.bin。
//!
//! 用法：dict-build [--raw <原始数据目录>] [--out <输出路径>]
//! 默认 --raw data/raw --out data/dict.bin（相对当前目录）。
//!
//! dict.bin 格式（v1，全部小端）：
//!   头 16B：魔数 "PIME" + 版本 u32 + 五笔条数 u32 + 拼音条数 u32
//!   每分区：编码 blob 长度 u32 + 编码 blob + 编码长度 u8*n
//!           + 词条 blob 长度 u32 + 词条 blob + 词条长度 u8*n + 词频 u32*n
//!   条目按 (编码升序, 词频降序) 排列，引擎加载时以前缀和算偏移、二分查找。
//!
//! 数据来源与许可证见仓库根目录 DATA_SOURCES.md。

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

type Entry = (String, String, u32); // (编码, 词, 词频)

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    let mut raw = PathBuf::from("data/raw");
    let mut out = PathBuf::from("data/dict.bin");
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--raw" => {
                raw = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--out" => {
                out = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            other => {
                eprintln!("未知参数: {other}");
                std::process::exit(2);
            }
        }
    }

    // 1) jieba 词频表（给拼音词条提供词频）。
    let jieba_text = fs::read_to_string(raw.join("jieba_dict.txt"))?;
    let jieba_freq = parse_jieba(&jieba_text);
    println!("jieba 词频表: {} 条", jieba_freq.len());

    // 2) 五笔 86 码表。
    let wubi_text = fs::read_to_string(raw.join("wubi86.dict.yaml"))?;
    let wubi = parse_wubi(&wubi_text);
    println!("五笔 86 条目（去重后）: {} 条", wubi.len());

    // 3) 拼音词库（CC-CEDICT 词→拼音 + jieba 词频）。
    let cedict_text = fs::read_to_string(raw.join("cedict_ts.u8"))?;
    let pinyin = parse_cedict(&cedict_text, &jieba_freq);
    println!("拼音条目（去重后）: {} 条", pinyin.len());

    // 3.5) 渲染过滤：macOS 字体链盖不住 CJK 扩展 B 区以上（U+20000+，如 𢌳）
    // 与私用区（U+E000–U+F8FF）的字，候选里会显示成问号框，这类条目不收
    // （五笔码表里多为生僻单字；源文件不动，规则只在构建期生效，可逆）。
    let wubi: Vec<Entry> = wubi.into_iter().filter(|e| renderable(&e.1)).collect();
    let pinyin: Vec<Entry> = pinyin.into_iter().filter(|e| renderable(&e.1)).collect();
    println!(
        "渲染过滤后：五笔 {} 条，拼音 {} 条",
        wubi.len(),
        pinyin.len()
    );

    // 4) 排序并写出。
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(b"PIME");
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&(wubi.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(pinyin.len() as u32).to_le_bytes());
    write_section(&mut buf, &wubi);
    write_section(&mut buf, &pinyin);
    fs::write(&out, &buf)?;
    println!(
        "已写出 {}（{} 字节 = {:.2} MiB）",
        out.display(),
        buf.len(),
        buf.len() as f64 / 1048576.0
    );
    Ok(())
}

/// 候选词是否能在 macOS 上正常显示：任一字落在 U+20000 以上或私用区即不可。
fn renderable(text: &str) -> bool {
    text.chars().all(|c| {
        let o = c as u32;
        o < 0x20000 && !(0xE000..=0xF8FF).contains(&o)
    })
}

fn parse_jieba(text: &str) -> HashMap<String, u32> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(word), Some(freq)) = (it.next(), it.next()) {
            if let Ok(f) = freq.parse::<u32>() {
                map.insert(word.to_string(), f);
            }
        }
    }
    map
}

/// 解析 Rime 格式的 wubi86.dict.yaml：`...` 之后每行 `词<TAB>码<TAB>权重[<TAB>词干]`。
/// 跳过词以 '#' 开头的禁用条目；同 (码,词) 取最大权重。
fn parse_wubi(text: &str) -> Vec<Entry> {
    let mut map: HashMap<(String, String), u32> = HashMap::new();
    let mut in_entries = false;
    for line in text.lines() {
        if !in_entries {
            if line.trim() == "..." {
                in_entries = true;
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split('\t');
        let (word, code) = match (it.next(), it.next()) {
            (Some(w), Some(c)) => (w, c),
            _ => continue,
        };
        if word.starts_with('#') || word.is_empty() || code.is_empty() {
            continue;
        }
        if !code.bytes().all(|b| b.is_ascii_lowercase()) {
            continue;
        }
        let weight: u64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let weight = weight.min(u32::MAX as u64) as u32;
        let key = (code.to_string(), word.to_string());
        let e = map.entry(key).or_insert(0);
        *e = (*e).max(weight);
    }
    let mut v: Vec<Entry> = map.into_iter().map(|((c, w), f)| (c, w, f)).collect();
    sort_entries(&mut v);
    v
}

/// 清洗 CC-CEDICT 拼音：去声调数字与空格、u:→v、ü→v、去 '，
/// 结果只允许 a-z，否则返回 None。
fn clean_pinyin(raw: &str) -> Option<String> {
    let lowered = raw.to_lowercase().replace("u:", "v").replace('ü', "v");
    let mut out = String::with_capacity(lowered.len());
    for c in lowered.chars() {
        match c {
            'a'..='z' => out.push(c),
            '0'..='9' | ' ' | '\'' | '·' | '-' => {}
            _ => return None,
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 解析 CC-CEDICT：每行 `繁 简 [pin yin] /释义/`。词频取 jieba 表，缺省为 1。
/// 只收简体词全部由 CJK 汉字组成、词长 1..=8 的条目。
fn parse_cedict(text: &str, jieba_freq: &HashMap<String, u32>) -> Vec<Entry> {
    let mut map: HashMap<(String, String), u32> = HashMap::new();
    for line in text.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let (lb, rb) = match (line.find('['), line.find(']')) {
            (Some(a), Some(b)) if a < b => (a, b),
            _ => continue,
        };
        let head: Vec<&str> = line[..lb].split_whitespace().collect();
        if head.len() < 2 {
            continue;
        }
        let word = head[1]; // 简体
        let n_chars = word.chars().count();
        if n_chars == 0 || n_chars > 8 {
            continue;
        }
        if !word.chars().all(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) {
            continue;
        }
        let key = match clean_pinyin(&line[lb + 1..rb]) {
            Some(k) => k,
            None => continue,
        };
        let freq = jieba_freq.get(word).copied().unwrap_or(1);
        map.insert((key, word.to_string()), freq);
    }
    let mut v: Vec<Entry> = map.into_iter().map(|((c, w), f)| (c, w, f)).collect();
    sort_entries(&mut v);
    v
}

/// 条目排序：编码升序 → 词频降序 → 词升序（保证构建结果确定性）。
fn sort_entries(v: &mut Vec<Entry>) {
    v.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(b.2.cmp(&a.2))
            .then(a.1.cmp(&b.1))
    });
}

fn write_section(buf: &mut Vec<u8>, entries: &[Entry]) {
    let mut codes: Vec<u8> = Vec::new();
    let mut code_len: Vec<u8> = Vec::new();
    let mut words: Vec<u8> = Vec::new();
    let mut word_len: Vec<u8> = Vec::new();
    for (code, word, _) in entries {
        codes.extend_from_slice(code.as_bytes());
        code_len.push(code.len() as u8);
        words.extend_from_slice(word.as_bytes());
        word_len.push(word.len() as u8);
    }
    buf.extend_from_slice(&(codes.len() as u32).to_le_bytes());
    buf.extend_from_slice(&codes);
    buf.extend_from_slice(&code_len);
    buf.extend_from_slice(&(words.len() as u32).to_le_bytes());
    buf.extend_from_slice(&words);
    buf.extend_from_slice(&word_len);
    for (_, _, f) in entries {
        buf.extend_from_slice(&f.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinyin_cleaning() {
        assert_eq!(clean_pinyin("zhong1 hua2").as_deref(), Some("zhonghua"));
        assert_eq!(clean_pinyin("lu:4").as_deref(), Some("lv"));
        assert_eq!(clean_pinyin("Xi1 an1").as_deref(), Some("xian"));
        assert_eq!(clean_pinyin("a1 e2").as_deref(), Some("ae"));
        assert!(clean_pinyin("M3").is_some()); // 数字被剥掉后剩 m
        assert_eq!(clean_pinyin("!!!"), None);
    }
}
