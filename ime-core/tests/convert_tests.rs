//! 简繁转换集成测试：用仓库内真实 OpenCC 加工数据（data/convert/）。
//! 期望值均已按 OpenCC 词典原文核对（见 DATA_SOURCES.md）。

use ime_core::{Converter, Script};
use std::path::PathBuf;

fn converter() -> Converter {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../data/convert");
    Converter::load(&dir).expect("应能加载 data/convert（先运行 tools/build_convert_data.py）")
}

#[test]
fn convert_tables_loaded() {
    let c = converter();
    assert!(c.s2t_len() > 30_000, "简→繁条数异常: {}", c.s2t_len());
    assert!(c.t2s_len() > 3_000, "繁→简条数异常: {}", c.t2s_len());
}

#[test]
fn simplified_to_traditional_words() {
    let c = converter();
    assert_eq!(c.convert("中华", Script::Traditional), "中華");
    assert_eq!(c.convert("计算机", Script::Traditional), "計算機");
    assert_eq!(c.convert("软件", Script::Traditional), "軟件");
    assert_eq!(c.convert("爱", Script::Traditional), "愛");
    assert_eq!(c.convert("输入法", Script::Traditional), "輸入法");
}

#[test]
fn phrase_level_beats_char_level() {
    let c = converter();
    // 一简对多繁的经典易错例：发 在字级默认轉 發，
    // 靠词组级条目才能得到正确结果。
    assert_eq!(c.convert("头发", Script::Traditional), "頭髮"); // 不是 頭發
    assert_eq!(c.convert("理发", Script::Traditional), "理髮"); // 不是 理發
    assert_eq!(c.convert("出发", Script::Traditional), "出發"); // 这里的发是 發
    assert_eq!(c.convert("干杯", Script::Traditional), "乾杯"); // 干→乾 而非 幹
}

#[test]
fn traditional_to_simplified_words() {
    let c = converter();
    assert_eq!(c.convert("計算機", Script::Simplified), "计算机");
    assert_eq!(c.convert("頭髮", Script::Simplified), "头发");
    assert_eq!(c.convert("中華人民共和國", Script::Simplified), "中华人民共和国");
    // 往返一致：简→繁→简 回到原文
    let t = c.convert("森宝输入法", Script::Traditional);
    assert_eq!(c.convert(&t, Script::Simplified), "森宝输入法");
}
