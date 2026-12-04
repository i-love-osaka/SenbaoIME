//! 引擎集成测试：期望值均按实际采用的数据源核对（见 DATA_SOURCES.md）。
//! - 五笔码表：rime-wubi wubi86.dict.yaml（工=aaaa，剑=wgij，中=kh/khk，东=ai）
//! - 拼音：CC-CEDICT（中华 zhonghua，民俗 minsu，爱 ai）

use ime_core::{Engine, Source};
use std::path::PathBuf;

fn engine() -> Engine {
    let dict = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../data/dict.bin");
    Engine::load(&dict).expect("应能加载 data/dict.bin（先运行 dict-build）")
}

fn find(cands: &[ime_core::Candidate], text: &str) -> Option<usize> {
    cands.iter().position(|c| c.text == text)
}

#[test]
fn dict_loads_with_expected_size() {
    let e = engine();
    // 五笔条数：码表原始约 13.7 万条，构建期渲染过滤（剔 U+20000+ 与私用区，
    // macOS 显示不出）后约 9.4 万条，故下限按 90_000 计。
    assert!(e.wubi_count() >= 90_000, "五笔条数异常: {}", e.wubi_count());
    assert!(
        e.pinyin_count() >= 100_000,
        "拼音条数异常: {}",
        e.pinyin_count()
    );
}

#[test]
fn wubi_exact_full_codes() {
    let e = engine();
    // wgij → 剑（四码全码，唯一命中）
    let c = e.candidates("wgij", 9);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].text, "剑");
    assert_eq!(c[0].source, Source::Wubi);
    assert!(c[0].exact);
    // kh → 中（二级简码即全码）
    let c = e.candidates("kh", 9);
    assert_eq!(c[0].text, "中");
    assert_eq!(c[0].source, Source::Wubi);
    assert!(c[0].exact);
    // aaaa → 工（全码权重最高居首）
    let c = e.candidates("aaaa", 9);
    assert_eq!(c[0].text, "工");
    assert!(c[0].exact);
}

#[test]
fn wubi_prefix_candidates() {
    let e = engine();
    // 只打 wg 应能通过前缀找到 wgij 的剑，且标记为前缀候选
    let c = e.candidates("wg", 500);
    let pos = find(&c, "剑").expect("wg 前缀候选应包含剑");
    assert_eq!(c[pos].source, Source::Wubi);
    assert!(!c[pos].exact);
    // 精确码 wg 的首选是「全」，且排在所有前缀候选之前
    assert_eq!(c[0].text, "全");
    assert!(c[0].exact);
}

#[test]
fn pinyin_exact_words() {
    let e = engine();
    let c = e.candidates("zhonghua", 9);
    assert_eq!(c[0].text, "中华");
    assert_eq!(c[0].source, Source::Pinyin);
    assert!(c[0].exact);
    // minsu → 民俗居首，民宿次之（按 jieba 词频）
    let c = e.candidates("minsu", 9);
    assert_eq!(c[0].text, "民俗");
    assert!(find(&c, "民宿").is_some());
}

#[test]
fn pinyin_syllable_ambiguity() {
    let e = engine();
    // xian 不切分也能整串命中：先/线/县/现都应是拼音全拼精确候选
    let c = e.candidates("xian", 50);
    for w in ["先", "线", "县", "现"] {
        let pos = find(&c, w).unwrap_or_else(|| panic!("xian 候选应包含 {w}"));
        assert_eq!(c[pos].source, Source::Pinyin);
        assert!(c[pos].exact);
    }
}

#[test]
fn mixed_input_merges_both_sources() {
    let e = engine();
    // "ai"：五笔全码 东(ai)，拼音全拼 爱(ai)——两路都应出现，五笔在前。
    // 组序（2026-11-29 用户定）：五笔精确 → 拼音精确 → 五笔前缀 → 拼音前缀，
    // 所以拼音精确的「爱」紧跟五笔精确的「东」，不再被五笔前缀挤到几百位之后。
    let c = e.candidates("ai", 9);
    let dong = find(&c, "东").expect("混打候选应包含五笔的东");
    let ai = find(&c, "爱").expect("混打候选应包含拼音的爱");
    assert_eq!(c[dong].source, Source::Wubi);
    assert!(c[dong].exact);
    assert_eq!(c[ai].source, Source::Pinyin);
    assert!(c[ai].exact);
    assert!(dong < ai, "五笔精确应排在拼音精确之前");
    assert_eq!(dong, 0, "五笔精确的东应居首");
    assert_eq!(ai, 1, "拼音精确的爱应紧跟其后，不被五笔前缀挤走");
    // 去重：同一词只出现一次
    let mut texts: Vec<&str> = c.iter().map(|x| x.text.as_str()).collect();
    let n = texts.len();
    texts.sort_unstable();
    texts.dedup();
    assert_eq!(texts.len(), n, "候选不应重复");
}

#[test]
fn user_learning_boosts_and_persists() {
    let mut e = engine();
    let path = std::env::temp_dir().join("pureime-test-userfreq.tsv");
    let _ = std::fs::remove_file(&path);
    e.load_user_freq(&path).unwrap();
    // 未学习前 minsu 首选是民俗；学习一次民宿后，民宿应升到首位（同组内加成）
    assert_eq!(e.candidates("minsu", 9)[0].text, "民俗");
    e.learn("minsu", "民宿").unwrap();
    assert_eq!(e.candidates("minsu", 9)[0].text, "民宿");
    // 持久化：新引擎加载同一文件后效果仍在
    let mut e2 = engine();
    e2.load_user_freq(&path).unwrap();
    assert_eq!(e2.candidates("minsu", 9)[0].text, "民宿");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn empty_and_invalid_input() {
    let e = engine();
    assert!(e.candidates("", 9).is_empty());
    assert!(e.candidates("123", 9).is_empty());
    assert!(e.candidates("zzzz", 9).is_empty());
    assert!(e.candidates("kh", 0).is_empty());
}
