//! PureIME 命令行试打工具。
//!
//! 用法：
//!   pureime-cli [--pinyin] [--trad] [--temp] <编码>
//!                          一次性输出候选（脚本测试用）
//!                          --pinyin 纯拼音模式；--trad 繁体输出；
//!                          --temp 模拟 `；`临时拼音（强制纯拼音查询一次）
//!   pureime-cli            交互模式：逐行输入编码，打印前 9 个候选；输入 q 退出
//!
//! 词库定位顺序：环境变量 PUREIME_DICT → ./data/dict.bin →
//! 可执行文件旁 data/dict.bin → 可执行文件上级目录 data/dict.bin。
//! 简繁转换表在 dict.bin 同级的 convert/ 目录（data/convert/）。

use ime_core::{Converter, Engine, InputMode, Script};
use std::env;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

fn locate_dict() -> Option<PathBuf> {
    if let Ok(p) = env::var("PUREIME_DICT") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    let mut candidates = vec![PathBuf::from("data/dict.bin")];
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("data/dict.bin"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("data/dict.bin"));
            }
        }
    }
    candidates.into_iter().find(|p| p.exists())
}

/// 在 dict.bin 所在目录旁找 convert/ 转换表目录（找不到则无转换功能）。
fn locate_convert(dict_path: &PathBuf) -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("data/convert")];
    if let Some(dir) = dict_path.parent() {
        candidates.push(dir.join("convert"));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("data/convert"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("data/convert"));
            }
        }
    }
    candidates.into_iter().find(|p| p.join("s2t.tsv").exists())
}

fn print_candidates(engine: &Engine, input: &str) {
    print_candidates_with(engine, input, None);
}

fn print_candidates_with(engine: &Engine, input: &str, pinyin_only: Option<bool>) {
    let cands = match pinyin_only {
        Some(only) => engine.candidates_with(input, 9, only),
        None => engine.candidates(input, 9),
    };
    if cands.is_empty() {
        println!("（无候选）");
        return;
    }
    for (i, c) in cands.iter().enumerate() {
        let kind = if c.exact { "全" } else { "前" };
        if c.wubi_code.is_empty() {
            println!("{}. {} [{}{}]", i + 1, c.text, c.source.tag(), kind);
        } else {
            println!(
                "{}. {} [{}{}] {}",
                i + 1,
                c.text,
                c.source.tag(),
                kind,
                c.wubi_code
            );
        }
    }
}

fn main() -> ExitCode {
    let dict_path = match locate_dict() {
        Some(p) => p,
        None => {
            eprintln!(
                "找不到词库 dict.bin。请先在仓库根目录运行：cargo run --release -p dict-build\n\
                 或设置环境变量 PUREIME_DICT 指向 dict.bin。"
            );
            return ExitCode::from(2);
        }
    };
    let mut engine = match Engine::load(&dict_path) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("加载词库 {} 失败: {e}", dict_path.display());
            return ExitCode::from(2);
        }
    };
    if let Some(dir) = locate_convert(&dict_path) {
        if let Ok(conv) = Converter::load(&dir) {
            engine.set_converter(conv);
        }
    }

    let args: Vec<String> = env::args().skip(1).collect();
    let mut temp_pinyin = false;
    let mut code: Option<String> = None;
    for arg in &args {
        match arg.as_str() {
            "--pinyin" => engine.set_mode(InputMode::PinyinOnly),
            "--trad" => engine.set_script(Script::Traditional),
            "--temp" => temp_pinyin = true,
            _ => code = Some(arg.clone()),
        }
    }
    if let Some(code) = code {
        if temp_pinyin {
            print_candidates_with(&engine, &code, Some(true));
        } else {
            print_candidates(&engine, &code);
        }
        return ExitCode::SUCCESS;
    }

    println!(
        "PureIME 试打（五笔 {} 条 / 拼音 {} 条）。输入编码看候选，q 退出。",
        engine.wubi_count(),
        engine.pinyin_count()
    );
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        print!("> ");
        let _ = io::stdout().flush();
        match lines.next() {
            Some(Ok(line)) => {
                let line = line.trim();
                if line == "q" || line == "quit" {
                    break;
                }
                if line.is_empty() {
                    continue;
                }
                print_candidates(&engine, line);
            }
            _ => break,
        }
    }
    ExitCode::SUCCESS
}
