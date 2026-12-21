//! 기기에서 모델과 실행 장치 조합마다 전사 시간과 전력을 재고, 결과를 표와 그림으로 정리한다.

mod chart;
mod condition;
mod measurement;
mod report;
mod run;

use std::{env, path::Path};

use anyhow::{Result, bail};

const USAGE: &str = "\
Usage: cargo run -p verbatim-bench -- <command>

  run <serial> <results> <model> <device>...  Benchmark a model on each compute device of the phone
  report <results>... <figures>               Print the results as Markdown tables and draw the figures

<serial> is a name from `adb devices`. tools/bench/README.md lists the environment variables.
";

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["run", device, out, model, ref backends @ ..] if !backends.is_empty() => {
            run::run(device, Path::new(out), model, backends)
        }
        ["report", ref results @ .., figures] if !results.is_empty() => report::report(results, Path::new(figures)),
        [] | ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            Ok(())
        }
        _ => bail!("unknown command: {}\n\n{USAGE}", arguments.join(" ")),
    }
}

/// 환경 변수 `name`의 값. 없거나 읽을 수 없으면 `default`.
fn setting<T: std::str::FromStr>(name: &str, default: T) -> T {
    env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

/// 충전 중에 잰 값도 쓰는지 여부. 전력은 쓸 수 없으므로 도구를 시험할 때만 켠다.
fn charging_allowed() -> bool {
    setting("ALLOW_CHARGING", 0) == 1
}

/// 한 줄에 `이름=값`으로 적힌 값.
fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.split_whitespace().find_map(|word| word.strip_prefix(name)?.strip_prefix('='))
}

/// 한 줄에 `이름=값`으로 적힌 수. 단위(s, MB)는 뺀다.
fn number(line: &str, name: &str) -> Option<f64> {
    field(line, name)?.trim_end_matches(char::is_alphabetic).parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_read_by_name() {
        let line = "BENCH_END rounds=25 audio=672.50s peakRss=912MB plugged=false";
        assert_eq!(field(line, "plugged"), Some("false"));
        assert_eq!(number(line, "audio"), Some(672.5));
        assert_eq!(number(line, "peakRss"), Some(912.0));
        assert_eq!(number(line, "Rss"), None);
    }
}
