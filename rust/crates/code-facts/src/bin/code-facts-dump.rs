use code_facts::{AnalysisOptions, Profile, Representation, analyze};
use std::env;
use std::fs;
use std::io::{self, Write};

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut input = None;
    let mut profile = Profile::Full;
    let mut representation = Representation::Direct;
    let mut out = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                input = args.get(i + 1).cloned();
                i += 2;
            }
            "--profile" => {
                profile = match args.get(i + 1).map(String::as_str) {
                    Some("outline") => Profile::Outline,
                    Some("references") => Profile::References,
                    Some("operations") => Profile::Operations,
                    Some("control_flow") => Profile::ControlFlow,
                    _ => Profile::Full,
                };
                i += 2;
            }
            "--representation" => {
                representation = match args.get(i + 1).map(String::as_str) {
                    Some("event_stream") => Representation::EventStream,
                    Some("selective_ir") => Representation::SelectiveIr,
                    _ => Representation::Direct,
                };
                i += 2;
            }
            "--out" => {
                out = args.get(i + 1).cloned();
                i += 2;
            }
            _ => i += 1,
        }
    }
    let input = input.unwrap_or_else(|| {
        eprintln!("usage: code-facts-dump --input FILE [--profile ...] [--representation ...] [--out FILE]");
        std::process::exit(2);
    });
    let source = fs::read_to_string(&input).unwrap_or_else(|e| {
        eprintln!("read {input}: {e}");
        std::process::exit(1);
    });
    let result = analyze(
        &source,
        AnalysisOptions {
            profile,
            representation,
        },
    );
    let json = serde_json::to_string_pretty(&result).expect("serialize result");
    if let Some(path) = out {
        fs::write(path, json.as_bytes()).expect("write output");
    } else {
        io::stdout().write_all(json.as_bytes()).expect("stdout");
        println!();
    }
}
