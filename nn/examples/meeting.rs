//! 여러 명이 말하는 긴 음성을 시각표대로 만들고, 화자의 기억을 바꿔 가며 누가 언제 말했는지 구한다.
//!
//! ```text
//! meeting <model.gguf> <threads> <timeline.txt | -> <recent/moved,...> <copies> <condition>...
//! ```
//!
//! 시각표의 줄은 구간 하나이고 `<시작 ms> <길이 ms> <사람>:<시작 ms>:<끝 ms>...`다. 조건은 `이름=값`을 쉼표로 이은 것이고, 시각표가
//! `-`이면 `audio.wav`와 `segments.txt`가 있는 폴더다. 설정 뒤에 `w`를 붙이면 구간을 모두 이은 음성을 한 번에 넣는다.
//! 표준 출력에 `<조건 번호> <설정> <잡음 번호> <구간> <화자> <시작 ms> <끝 ms>`를 적는다.

use std::{collections::BTreeMap, env, f64::consts::PI, fs, path::Path, time::Instant};

use verbatim_nn::{
    Result,
    diar::{Diarizer, FRAME_MS, Turn},
    gguf::Gguf,
    kernels::Pool,
};

#[path = "../tests/common/speech.rs"]
mod speech;

const RATE: f64 = 16000.0;
const SAMPLES: &str = "third_party/transcribe.cpp/samples";
/// 앱이 구간 뒤에 붙이는 침묵.
const PAD: usize = 3200;

/// xorshift64*
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        let mut random = Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        (0..8).for_each(|_| _ = random.next());
        random
    }

    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// 평균이 0이고 분산이 1인 값.
    fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.next()).sum::<f64>() - 6.0
    }
}

type Complex = (f64, f64);

fn times(a: Complex, b: Complex) -> Complex {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

/// 길이가 2의 거듭제곱인 FFT. `sign`이 1이면 역변환이고 길이로 나누지 않는다.
fn fft(x: &mut [Complex], sign: f64) {
    let n = x.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            x.swap(i, j);
        }
    }
    let turns: Vec<Complex> =
        (0..n / 2).map(|k| (sign * 2.0 * PI * k as f64 / n as f64).sin_cos()).map(|(s, c)| (c, s)).collect();
    let mut half = 1;
    while half < n {
        for group in x.chunks_exact_mut(2 * half) {
            let (low, high) = group.split_at_mut(half);
            for (k, (a, b)) in low.iter_mut().zip(high).enumerate() {
                let t = times(*b, turns[k * (n / 2 / half)]);
                *b = (a.0 - t.0, a.1 - t.1);
                *a = (a.0 + t.0, a.1 + t.1);
            }
        }
        half *= 2;
    }
}

/// `x`에 `echo`를 합성곱하고 주파수마다 `gain`을 곱한다. 길이는 `x`와 같다.
fn filter(x: &[f64], echo: &[f64], gain: impl Fn(f64) -> f64) -> Vec<f64> {
    let n = (x.len() + echo.len()).next_power_of_two();
    // 실수 신호 둘을 실수부와 허수부에 넣어 한 번에 변환한다.
    let mut z: Vec<Complex> = (0..n).map(|i| (*x.get(i).unwrap_or(&0.0), *echo.get(i).unwrap_or(&0.0))).collect();
    fft(&mut z, -1.0);
    let mut y: Vec<Complex> = (0..n)
        .map(|k| {
            let (a, b) = (z[k], z[(n - k) % n]);
            let left = ((a.0 + b.0) / 2.0, (a.1 - b.1) / 2.0);
            let right = ((a.1 + b.1) / 2.0, (b.0 - a.0) / 2.0);
            let (re, im) = times(left, right);
            let g = gain(k.min(n - k) as f64 * RATE / n as f64) / n as f64;
            (re * g, im * g)
        })
        .collect();
    fft(&mut y, 1.0);
    y[..x.len()].iter().map(|c| c.0).collect()
}

fn db(x: f64) -> f64 {
    10f64.powf(x / 20.0)
}

/// 말하는 부분의 세기(20 ms마다 잰 power의 95번째 백분위수에서 25 dB 안에 드는 것의 평균).
fn level(x: &[f64]) -> f64 {
    let mut power: Vec<f64> =
        x.as_chunks::<320>().0.iter().map(|x| x.iter().map(|x| x * x).sum::<f64>() / 320.0).collect();
    power.sort_by(f64::total_cmp);
    let floor = power[power.len() * 95 / 100] / 316.0;
    let loud: Vec<f64> = power.into_iter().filter(|p| *p > floor).collect();
    (loud.iter().sum::<f64>() / loud.len() as f64).sqrt()
}

/// 음성 하나를 읽어 세기를 1로 맞추고, 0.3초보다 긴 쉼을 0.3초로 줄인다.
fn voice(name: &str) -> Vec<f64> {
    let path = if name.contains("__") { format!("models/{name}.wav") } else { format!("{SAMPLES}/{name}.wav") };
    let wav = fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let data = wav.windows(4).position(|name| name == b"data").unwrap() + 8;
    let pcm: Vec<f64> = wav[data..].as_chunks().0.iter().map(|&x| f64::from(i16::from_le_bytes(x)) / 32768.0).collect();
    let scale = level(&pcm);
    let mut out = Vec::new();
    let mut quiet = 0;
    for frame in pcm.as_chunks::<320>().0 {
        let power = frame.iter().map(|x| x * x).sum::<f64>() / 320.0;
        quiet = if power.sqrt() < scale * db(-25.0) { quiet + 1 } else { 0 };
        if quiet <= 15 {
            out.extend(frame.iter().map(|x| x / scale));
        }
    }
    out
}

struct Segment {
    length: usize,
    /// 사람, 시작, 끝(샘플).
    turns: Vec<(usize, usize, usize)>,
}

fn timeline(path: &str) -> Vec<Segment> {
    let samples = |ms: &str| ms.parse::<usize>().unwrap() * 16;
    let read = |line: &str| {
        let mut parts = line.split(' ').skip(1);
        let length = samples(parts.next().unwrap());
        let turns = parts.map(|turn| {
            let turn: Vec<&str> = turn.split(':').collect();
            (turn[0].parse().unwrap(), samples(turn[1]), samples(turn[2]).min(length))
        });
        Segment { length, turns: turns.collect() }
    };
    fs::read_to_string(path).unwrap().lines().map(read).collect()
}

/// 사람마다의 목소리. 1부터 6까지는 방에 있고, 7과 9는 전화기 한 대의 스피커로 나온다.
fn cast(name: &str) -> BTreeMap<usize, Vec<&'static str>> {
    let stage = vec!["dots-full", "death", "love-loss", "whole-earth"];
    let (swim, names, english, korean) = (
        vec!["cj-swimming-drop"],
        vec!["product-names"],
        vec!["en_us-1852__row_000300"],
        vec!["ko_kr-1670__row_000138"],
    );
    let long = |name: &'static str| vec![name];
    let voices = match name {
        // 낮은 목소리가 많아 서로 비슷하다.
        "a" => [stage, long("vi-long"), long("uk-long"), korean, swim, names, long("ja-long"), english],
        // 가장 오래 말하는 사람의 목소리도 낮다.
        "b" => [swim, long("vi-long"), long("uk-long"), korean, names, english, long("zh-long"), stage],
        // 높은 목소리와 낮은 목소리가 섞여 있다.
        "c" => [stage, long("ru-long"), long("ar-long"), korean, swim, english, long("german"), long("uk-long")],
        _ => panic!("unknown cast {name}"),
    };
    [1, 2, 3, 4, 5, 6, 7, 9].into_iter().zip(voices).collect()
}

/// 만든 음성. 구간마다 따로 있다.
fn mix(segments: &[Segment], text: &str) -> Vec<Vec<f32>> {
    let given: BTreeMap<&str, &str> = text.split(',').map(|part| part.split_once('=').unwrap()).collect();
    let number = |name: &str, default: f64| given.get(name).map_or(default, |x| x.parse().unwrap());
    let world = number("world", 1.0) as u64;
    // 울림이 60 dB 줄어드는 시간, 방 소음, 목소리에 견준 울림의 세기, 구간마다 달라지는 정도, 한 사람이 중간부터 작아지는 정도.
    let (decay, snr, echo) = (number("rt", 0.5), number("snr", 20.0), number("echo", 0.0));
    let (vary, drop) = (number("vary", 1.0), number("drop", 12.0));
    // 0이면 7과 9도 방에 있는 것처럼 저마다의 울림으로 듣고 대역을 줄이지 않는다.
    let phone = number("phone", 1.0) > 0.0;
    // 0보다 크면 6은 전화기 옆에서 그 울림으로 말하다가, 전화가 끝난 뒤에 이만큼 멀어지고 울림도 달라진다.
    let leave = number("leave", 0.0);
    let hung = segments.iter().rposition(|s| s.turns.iter().any(|t| t.0 >= 7)).unwrap_or(0);
    let people = cast(given.get("cast").unwrap_or(&"a"));
    // `only=79`처럼 적은 사람만 말한다.
    let only = given.get("only").copied();
    let voices: BTreeMap<usize, Vec<Vec<f64>>> = people
        .iter()
        .filter(|(who, _)| only.is_none_or(|only| only.contains(&who.to_string())))
        .map(|(who, names)| (*who, names.iter().map(|name| voice(name)).collect()))
        .collect();

    let mut random = Random::new(world);
    let tail = |random: &mut Random| -> Vec<f64> {
        let count = (decay * 0.8 * RATE) as usize;
        let mut h: Vec<f64> = (0..count)
            .map(|i| if i < 60 { 0.0 } else { random.normal() * (-6.9 * i as f64 / decay / RATE).exp() })
            .collect();
        let power: f64 = h.iter().map(|x| x * x).sum::<f64>().sqrt();
        h.iter_mut().for_each(|x| *x /= power);
        h
    };
    let shared = tail(&mut random);
    // 대역을 줄이지 않는 조건에서도 나머지 사람의 자리와 울림은 같게 한다.
    let mut apart = Random::new(world + 100);
    let own = |who: usize, random: &mut Random, apart: &mut Random| match who {
        7.. if phone => shared.clone(),
        7.. => tail(apart),
        _ => tail(random),
    };
    let tails: BTreeMap<usize, Vec<f64>> = people.keys().map(|&who| (who, own(who, &mut random, &mut apart))).collect();
    // 마이크에서 먼 사람은 작고 울린다.
    let far: BTreeMap<usize, f64> =
        people.keys().map(|&who| (who, if who >= 7 { 4.0 } else { random.next() * number("far", 9.0) })).collect();
    let half: usize = segments.iter().flat_map(|s| &s.turns).filter(|t| t.0 == 1).map(|t| t.2 - t.1).sum::<usize>() / 2;
    let (mut said, mut noise, mut repeated) = (0, [0.0; 2], 0);
    let base = db(-26.0);
    let mut out = Vec::new();
    for (index, segment) in segments.iter().enumerate() {
        // 고른 사람이 말하지 않은 구간은 비워 두고 모델에도 넣지 않는다.
        if only.is_some() && !segment.turns.iter().any(|turn| voices.contains_key(&turn.0)) {
            out.push(Vec::new());
            continue;
        }
        let mut sum = vec![0.0; segment.length];
        for (&who, clips) in &voices {
            let turns: Vec<_> = segment.turns.iter().filter(|turn| turn.0 == who).collect();
            let need: usize = turns.iter().map(|turn| turn.2 - turn.1).sum();
            if need == 0 {
                continue;
            }
            // 같은 사람도 구간마다 높이와 빠르기, 음량, 마이크를 향하는 정도가 조금씩 다르다.
            let speed = 1.0 + 0.02 * vary * random.normal().clamp(-2.0, 2.0);
            let (loud, away) = (1.5 * vary * random.normal(), vary * random.next());
            let clip = &clips[(random.next() * clips.len() as f64) as usize];
            let mut at = random.next() * clip.len() as f64;
            repeated += ((need as f64 * speed) as usize).saturating_sub(clip.len());
            let mut dry = vec![0.0; segment.length];
            for &&(_, from, to) in &turns {
                for (i, dry) in dry.iter_mut().enumerate().take(to).skip(from) {
                    let (k, part) = (at as usize % clip.len(), at.fract());
                    let edge = ((i - from).min(to - 1 - i) as f64 / 80.0).min(1.0);
                    *dry = (clip[k] * (1.0 - part) + clip[(k + 1) % clip.len()] * part) * edge;
                    at += speed;
                }
            }
            if who == 1 {
                said += need;
            }
            let lower = if who == 1 && said > half { drop } else { 0.0 };
            let by_phone = who == 6 && leave > 0.0;
            let distance = match by_phone {
                true if index <= hung => 1.0,
                true => 1.0 + leave,
                false => far[&who] + lower,
            };
            let tail = if by_phone && index <= hung { &shared } else { &tails[&who] };
            let mut path: Vec<f64> = tail.iter().map(|x| x * db(echo - 9.0 + distance + 3.0 * away)).collect();
            path[0] = 1.0;
            let gain = base * db(loud - distance - 3.0 * away);
            let wet = filter(&dry, &path, |hz| {
                let band = if who >= 7 && phone {
                    1.0 / ((1.0 + (300.0 / hz.max(1.0)).powi(8)) * (1.0 + (hz / 3400.0).powi(12))).sqrt()
                } else {
                    1.0
                };
                // 고개를 돌리면 높은 소리가 준다.
                band * db(-6.0 * away * (hz / 2000.0).min(2.0) / 2.0)
            });
            sum.iter_mut().zip(wet).for_each(|(sum, x)| *sum += gain * x);
        }
        // 낮은 소리가 많은 방 소음. 세기는 가까이에서 말하는 사람을 기준으로 한다.
        let hiss = base * db(-snr);
        out.push(
            sum.into_iter()
                .map(|x| {
                    let white = random.normal();
                    noise[0] += 0.02 * (white - noise[0]);
                    noise[1] += 0.3 * (white - noise[1]);
                    ((x + hiss * (6.0 * noise[0] + 1.8 * noise[1])).clamp(-1.0, 1.0) * 32767.0).round() as f32 / 32768.0
                })
                .collect(),
        );
    }
    let far: Vec<String> = far.iter().map(|(who, far)| format!("{who}:{far:.1}")).collect();
    eprintln!("{text}: distance {} dB, {:.1} s repeated within a segment", far.join(" "), repeated as f64 / RATE);
    out
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [model, threads, table, settings, copies, conditions @ ..] = &args[..] else {
        return Err(
            "usage: meeting <model.gguf> <threads> <timeline.txt | -> <recent/moved,...> <copies> <condition>..."
                .into(),
        );
    };
    let mut pool = Pool::new(threads.parse()?);
    let gguf = Gguf::open(Path::new(model))?;
    let table = if table == "-" { Vec::new() } else { timeline(table) };
    for (index, condition) in conditions.iter().enumerate() {
        let started = Instant::now();
        let clean = if table.is_empty() { speech::segments(Path::new(condition)) } else { mix(&table, condition) };
        let audio: usize = clean.iter().map(Vec::len).sum();
        eprintln!("{condition}: {:.1} min in {} ms", audio as f64 / RATE / 60.0, started.elapsed().as_millis());
        for copy in 0..copies.parse()? {
            let mut random = Random::new(1000 + copy);
            let mut segments = clean.clone();
            // 표본마다 -1, 0, 1을 더한다. 첫 벌에는 더하지 않는다.
            if copy > 0 {
                segments
                    .iter_mut()
                    .flatten()
                    .for_each(|x| *x += ((random.next() * 3.0).floor() as f32 - 1.0) / 32768.0);
            }
            for setting in settings.split(',') {
                let mut diarizer = Diarizer::load(&gguf, &mut pool)?;
                let numbers = setting.trim_end_matches(['w', 't']);
                let (recent, moved) = numbers.split_once('/').ok_or("a setting is recent/moved")?;
                // `40/300/376`처럼 적으면 화자마다 추려 두는 기억의 크기도 바꾼다.
                let (moved, kept) = moved.split_once('/').map_or((moved, None), |(moved, kept)| (moved, Some(kept)));
                diarizer.remember(recent.parse()?, moved.parse()?, kept.map(str::parse).transpose()?);
                // `t`는 구간마다 구하면서 뒤따라 한 번 더 구한다.
                let twice = setting.ends_with('t');
                if twice {
                    diarizer.look_twice();
                }
                let mut joined = Vec::new();
                let mut starts = Vec::new();
                for segment in &segments {
                    starts.push(joined.len() / 16);
                    if segment.is_empty() {
                        continue;
                    }
                    joined.extend_from_slice(segment);
                    joined.resize(joined.len() + PAD, 0.0);
                }
                let place = |turns: Vec<Turn>| {
                    for turn in turns {
                        let (from, to) = (turn.start * FRAME_MS, turn.end * FRAME_MS);
                        for (at, (&start, segment)) in starts.iter().zip(&segments).enumerate() {
                            let end = start + segment.len() / 16;
                            if from < end && to > start {
                                let (from, to) = (from.max(start) - start, to.min(end) - start);
                                println!("{index} {setting} {copy} {at} {} {from} {to}", turn.speaker + 1);
                            }
                        }
                    }
                };
                let (mut times, mut second) = (Vec::new(), Vec::new());
                if setting.ends_with('w') {
                    let started = Instant::now();
                    let turns = diarizer.feed(&mut pool, &joined)?;
                    times.push(started.elapsed());
                    place(turns);
                } else {
                    for (at, segment) in segments.iter().enumerate().filter(|(_, segment)| !segment.is_empty()) {
                        let started = Instant::now();
                        let turns = speech::label(&mut diarizer, &mut pool, segment);
                        times.push(started.elapsed());
                        if twice {
                            let started = Instant::now();
                            diarizer.catch_up(&mut pool);
                            second.push(started.elapsed());
                        }
                        for (speaker, from, to) in turns {
                            println!("{index} {numbers} {copy} {at} {speaker} {from} {to}");
                        }
                    }
                    if twice {
                        let started = Instant::now();
                        let turns = diarizer.second_look(&mut pool).unwrap_or_default();
                        let last = started.elapsed();
                        place(turns);
                        let runs = second.iter().filter(|t| t.as_millis() > 0).count();
                        let sum: f64 = second.iter().map(|t| t.as_secs_f64()).sum();
                        eprintln!(
                            "second {index} {setting} {copy}: {sum:.1} s in {runs} runs, worst {:.1?}, the last {last:.1?}",
                            second.iter().max().unwrap()
                        );
                    }
                }
                times.sort();
                let sum: f64 = times.iter().map(|t| t.as_secs_f64()).sum();
                let at = |rate: usize| times[(times.len() - 1) * rate / 100].as_millis();
                eprintln!(
                    "time {index} {setting} {copy}: {sum:.1} s in all, RTFx {:.0}, median {} ms, p95 {} ms, worst {} ms",
                    audio as f64 / RATE / sum,
                    at(50),
                    at(95),
                    at(100)
                );
            }
        }
    }
    Ok(())
}
