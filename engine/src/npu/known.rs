//! 앱이 구성을 미리 아는 context binary.
//!
//! context binary를 실행하려면 그래프의 이름과 입출력의 번호, 자료형, 크기를 알아야 한다. 아는 파일은 앱에 넣은 표에서 읽고,
//! 모르는 파일만 QNN의 라이브러리로 header를 읽는다. 표는 `cargo npu describe`가 만든다.

use verbatim_core::fingerprint::fingerprint;

const TABLE: &str = include_str!("../../assets/npu-graphs.txt");

#[derive(Debug, PartialEq, Eq)]
pub struct Graph {
    pub name: &'static str,
    pub inputs: Vec<Tensor>,
    pub outputs: Vec<Tensor>,
}

/// 순서는 QNN이 알려 주는 순서와 같다.
#[derive(Debug, PartialEq, Eq)]
pub struct Tensor {
    pub id: u32,
    pub name: &'static str,
    pub kind: Kind,
    pub dims: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    F32,
    F16,
    I32,
}

/// `binary`의 구성. 표에 없는 파일이면 `None`.
pub fn graphs(binary: &[u8]) -> Option<Vec<Graph>> {
    // 크기가 다른 파일은 내용을 읽지 않는다.
    let size = binary.len().to_string();
    let same_size = files(TABLE).filter(|(own, ..)| *own == size);
    let print = format!("{:016x}", fingerprint(binary));
    let (.., lines) = same_size.into_iter().find(|(_, own, _)| *own == print)?;
    parse(lines)
}

/// 파일마다의 크기, 구별하는 값, 그래프를 적은 줄.
fn files(table: &'static str) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    table.split("\nfile ").skip(1).filter_map(|file| {
        let (head, lines) = file.split_once('\n')?;
        let mut words = head.split_whitespace();
        Some((words.next()?, words.next()?, lines))
    })
}

fn parse(lines: &'static str) -> Option<Vec<Graph>> {
    let mut graphs: Vec<Graph> = Vec::new();
    for line in lines.lines().filter(|line| !line.is_empty()) {
        let mut words = line.split_whitespace();
        let word = words.next()?;
        if word == "graph" {
            graphs.push(Graph { name: words.next()?, inputs: Vec::new(), outputs: Vec::new() });
            continue;
        }
        let (id, name) = (words.next()?.parse().ok()?, words.next()?);
        let kind = match words.next()? {
            "f32" => Kind::F32,
            "f16" => Kind::F16,
            "i32" => Kind::I32,
            _ => return None,
        };
        let tensor = Tensor { id, name, kind, dims: words.map(str::parse).collect::<Result<_, _>>().ok()? };
        let graph = graphs.last_mut()?;
        match word {
            "in" => graph.inputs.push(tensor),
            "out" => graph.outputs.push(tensor),
            _ => return None,
        }
    }
    Some(graphs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_describes_every_file_completely() {
        let files: Vec<_> = files(TABLE).collect();
        assert_eq!(files.len(), TABLE.lines().filter(|line| line.starts_with("file ")).count());
        assert!(!files.is_empty());
        for (size, print, lines) in files {
            assert!(size.parse::<u64>().is_ok() && u64::from_str_radix(print, 16).is_ok(), "{size} {print}");
            let graphs = parse(lines).expect(print);
            let tensors = || graphs.iter().flat_map(|graph| graph.inputs.iter().chain(&graph.outputs));
            assert!(graphs.iter().all(|graph| !graph.inputs.is_empty() && !graph.outputs.is_empty()));
            assert!(tensors().all(|tensor| !tensor.dims.is_empty() && !tensor.dims.contains(&0)));
            // 번호는 파일 안에서 겹치지 않는다.
            let mut ids: Vec<u32> = tensors().map(|tensor| tensor.id).collect();
            let count = ids.len();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), count);
        }
    }

    #[test]
    fn an_unknown_file_is_not_guessed() {
        assert_eq!(graphs(b"not a context binary"), None);
    }

    #[test]
    fn a_broken_description_is_refused() {
        assert_eq!(parse("in 1 mel f16 1 2\n"), None);
        assert_eq!(parse("graph g\nin 1 mel f64 1 2\n"), None);
        assert_eq!(parse("graph g\nin 1 mel f16 1 x\n"), None);
        let graphs = parse("graph g\nin 1 mel f16 1 2\nout 2 y i32 3\n").unwrap();
        assert_eq!((graphs[0].inputs[0].dims.as_slice(), graphs[0].outputs[0].kind), (&[1, 2][..], Kind::I32));
    }
}
