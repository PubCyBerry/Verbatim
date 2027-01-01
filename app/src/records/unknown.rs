//! 이 버전이 모르는 값이 있는 줄을 읽고, 다시 쓸 때 그 값을 남긴다.
//!
//! 새 버전이 적은 기록을 옛 버전이 고쳐도 잃는 것이 없게 한다. 모르는 값만 빼고 읽으므로 글은 화면에 보이고, 사용자가 지우면 줄도 함께 지워진다.
//! 다시 쓸 때는 파일에 있던 줄에 바뀐 값만 얹는다. 구간의 글이 바뀌었으면 얹지 않는다. 모르는 값에 바꾸기 전의 글이 남아 있을 수 있다.

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use verbatim_core::{
    record::Record,
    state::{Segment, SegmentState},
};

use super::{Line, head, segment_line};

/// 기록 파일에 있는 줄. 같은 것이 여러 번 나오면 마지막의 것만 있다.
#[derive(Default)]
pub(super) struct Lines<'a> {
    pub head: Option<&'a [u8]>,
    pub segments: HashMap<i32, &'a [u8]>,
    /// 무엇인지 모르는 줄.
    pub others: Vec<&'a [u8]>,
}

/// 모르는 값을 뺀 줄. 무엇인지 모르는 줄이거나 JSON이 아니면 `None`.
pub(super) fn read(line: &[u8]) -> Option<Line<'static>> {
    let (kind, fields) = open(line)?;
    let fields = soften(&kind, fields)?;
    serde_json::from_value(json!({ kind: fields })).ok()
}

/// 이 버전이 읽을 수 있는 값만 남긴다. 번호를 모르거나, 글이 없고 상태도 모르는 구간이면 `None`.
fn soften(kind: &str, mut fields: Map<String, Value>) -> Option<Map<String, Value>> {
    let id = fields.get("id").cloned()?;
    let fits = |key: &str, value: &Value| {
        let mut one = json!({ "id": id.clone() });
        one[key] = value.clone();
        serde_json::from_value::<Line>(json!({ kind: one })).is_ok()
    };
    if !fits("id", &id) {
        return None;
    }
    let keys: Vec<String> = fields.keys().filter(|key| *key != "id").cloned().collect();
    for key in keys {
        if key == "rest" {
            // 읽지 못하면 되돌릴 수 있는 시간이 지나도 지우지 않는다.
            soften_rest(&mut fields[&key]);
        }
        if fits(&key, &fields[&key]) {
            continue;
        }
        match fields.get_mut(&key) {
            // 목록이면 모르는 것만 뺀다.
            Some(Value::Array(items)) => items.retain(|item| fits(&key, &json!([item]))),
            _ => drop(fields.remove(&key)),
        }
        // 전사가 어떻게 되었는지 몰라도 글이 있으면 보인다.
        if key == "state" {
            fields.get("text").and_then(Value::as_str).filter(|text| !text.trim().is_empty())?;
            fields.insert(key, json!(SegmentState::Done));
        }
    }
    Some(fields)
}

/// 잘라 낸 뒷부분의 구간마다 모르는 값을 뺀다.
fn soften_rest(rest: &mut Value) {
    let Some(Value::Array(segments)) = rest.get_mut("segments") else { return };
    *segments = std::mem::take(segments)
        .into_iter()
        .filter_map(|segment| match segment {
            Value::Object(fields) => soften("segment", fields).map(Value::Object),
            _ => None,
        })
        .collect();
}

/// 머리를 적을 줄. `old`는 파일에 있던 기록이다.
pub(super) fn keep_head(lines: &Lines, old: &Record, new: &Record) -> String {
    let new = head(new);
    lines.head.and_then(|line| lay(line, &head(old), &new)).unwrap_or(new)
}

/// 구간을 적을 줄.
pub(super) fn keep_segment(lines: &Lines, old: Option<&Segment>, new: &Segment) -> String {
    let line = segment_line(new);
    let kept = lines.segments.get(&new.id).zip(old.filter(|old| old.text == new.text));
    kept.and_then(|(kept, old)| lay(kept, &segment_line(old), &line)).unwrap_or(line)
}

/// 파일에 있던 줄 `kept`에서, 이 버전이 읽은 `old`와 적으려는 `new`가 다른 값만 바꾼다. 모르는 값이 없으면 `None`.
fn lay(kept: &[u8], old: &str, new: &str) -> Option<String> {
    if kept == old.as_bytes() {
        return None;
    }
    let ((kind, mut kept), (_, old), (_, mut new)) = (open(kept)?, open(old.as_bytes())?, open(new.as_bytes())?);
    for (key, value) in old.iter().filter(|(key, _)| !new.contains_key(*key)).collect::<Vec<_>>() {
        // 비운 목록은 적지 않는다. 모르는 것이 남을 수 있으므로 빈 목록으로 견준다.
        match value {
            Value::Array(_) => drop(new.insert(key.clone(), json!([]))),
            _ => drop(kept.remove(key)),
        }
    }
    // 읽지 못한 뒷부분은 되돌리지도 지우지도 못하므로 남기지 않는다.
    if !old.contains_key("rest") {
        kept.remove("rest");
    }
    for (key, value) in new {
        let was = old.get(&key);
        if was == Some(&value) {
            continue;
        }
        let value = match (kept.get(&key), was, value) {
            // 화자를 바꾼 것처럼 뒤에 더하거나 뒤에서 빼는 목록에서는 모르는 것을 남긴다.
            (Some(Value::Array(whole)), Some(Value::Array(was)), Value::Array(now))
                if whole.len() > was.len() && (now.starts_with(was) || was.starts_with(&now)) =>
            {
                let mut whole = whole.clone();
                for gone in was.iter().skip(now.len()) {
                    if let Some(at) = whole.iter().rposition(|item| agrees(item, gone)) {
                        whole.remove(at);
                    }
                }
                whole.extend(now.into_iter().skip(was.len()));
                Value::Array(whole)
            }
            (.., value) => value,
        };
        match value {
            Value::Array(items) if items.is_empty() && was.is_some_and(|was| *was != json!([])) => {
                drop(kept.remove(&key));
            }
            value => drop(kept.insert(key, value)),
        }
    }
    Some(json!({ kind: kept }).to_string() + "\n")
}

/// 파일에 있던 `item`이 이 버전이 읽은 `known`인지 여부. `known`에는 파일에 적지 않은 기본값도 있다.
fn agrees(item: &Value, known: &Value) -> bool {
    match (item, known) {
        (Value::Object(item), Value::Object(known)) => {
            item.iter().all(|(key, value)| known.get(key).is_none_or(|known| known == value))
        }
        _ => item == known,
    }
}

/// 글을 고치거나 지운 구간이 있는지 여부. 잘라 냈지만 되돌릴 수 있는 것은 지운 것이 아니다.
pub(super) fn loses_text(old: &Record, new: &Record) -> bool {
    let all = |record: &'_ Record| -> HashMap<i32, String> {
        let rest = record.rest.iter().flat_map(|rest| &rest.segments);
        record.segments.iter().chain(rest).map(|segment| (segment.id, segment.text.clone())).collect()
    };
    let new = all(new);
    all(old).iter().any(|(id, text)| new.get(id) != Some(text))
}

/// 줄의 종류와 값. 이 버전이 아는 종류가 아니면 `None`.
fn open(line: &[u8]) -> Option<(String, Map<String, Value>)> {
    let Value::Object(line) = serde_json::from_slice(line).ok()? else { return None };
    let (kind, value) = line.into_iter().next()?;
    match value {
        Value::Object(fields) if ["head", "segment"].contains(&kind.as_str()) => Some((kind, fields)),
        _ => None,
    }
}

/// 무엇인지는 모르지만 온전한 줄인지 여부. 쓰다가 끊긴 줄과 깨진 줄은 남기지 않는다.
pub(super) fn is_whole(line: &[u8]) -> bool {
    line.ends_with(b"\n") && matches!(serde_json::from_slice(line), Ok(Value::Object(_)))
}
