//! 이름을 붙인 사람의 목소리. 다음 녹음에서 그 사람을 알아보는 데 쓴다.
//!
//! 기록과 녹음을 지워도 남도록 따로 저장한다. 사람마다 말한 기록의 지문([`Print`])을 여러 개 두고, 사용자가 그 기록의 화자를 고치면 그 기록에서
//! 더한 것만 빼거나 옮긴다. 기록은 [`Record::talk`]의 무작위 번호로만 가리킨다. 기록의 번호는 말한 시각이라, 지운 뒤에도 언제 만났는지가
//! 남기 때문이다.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    hash::{BuildHasher, RandomState},
};

use serde::{Deserialize, Serialize};

use crate::{
    keyed::Key,
    record::Record,
    speaker::{Cast, SpeakerTurn},
};

/// 혼자 말한 때가 이보다 짧으면(ms) 특징을 구하지 않는다.
const SHORTEST: i64 = 1_200;

/// 이어 말한 소리를 이만큼(ms)씩 나눠 특징을 구한다. 조각이 여럿이어야 남의 말이 섞인 것을 가려낼 수 있다.
const PIECE: i64 = 4_000;

/// 말하는 동안에는 한 화자의 말이 이만큼(ms) 쌓일 때마다 견준다. 더 자주 견주면 다른 사람의 이름이 붙을 기회도 늘어난다.
const WHEN: [u64; 7] = [3_000, 5_000, 8_000, 12_000, 20_000, 30_000, 60_000];

/// 목소리의 특징을 구하고 견주는 것.
pub trait Ears: Send + Sync {
    /// 특징을 구하는 모델의 이름. 이름이 다르면 견줄 수 없다.
    fn model(&self) -> &str;

    /// 한 사람만 말하는 소리의 특징. 구하지 못하면 `None`.
    fn hear(&self, sound: &[f32]) -> Option<Vec<f32>>;

    /// `known`의 사람 가운데 `ms`만큼 들은 `voice`로 볼 사람. 적게 들었거나 확실하지 않으면 `None`.
    fn recognize(&self, voice: &Voice, ms: u64, known: &[(&str, Vec<&Voice>)]) -> Option<Likeness>;
}

/// 알아본 사람.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Likeness {
    /// 견준 목록에서의 자리.
    pub index: usize,
    /// 닮은 정도. 한 사람으로 보이는 화자가 둘이면 큰 쪽을 그 사람으로 본다.
    pub score: f32,
    /// 이 소리에서 배워도 될 만큼 확실한지 여부.
    pub sure: bool,
}

/// 화자에 붙일 이름.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guess {
    pub speaker: i32,
    pub name: String,
    pub sure: bool,
}

/// 한 기록에서 한 화자의 말을 들어 구한 특징.
///
/// 로그에 적히지 않도록 `Debug`는 내용을 보이지 않는다.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    /// 특징을 구한 모델. 모델이 다르면 견줄 수 없다.
    pub model: String,
    pub traits: Vec<f32>,
    /// 그 화자가 말한 길이(ms).
    pub ms: u64,
}

impl fmt::Debug for Voice {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Voice")
    }
}

/// 이어 말한 소리 하나의 특징과 그 길이(ms).
#[derive(Clone, PartialEq)]
pub struct Piece {
    /// 길이가 1인 벡터.
    pub traits: Vec<f32>,
    pub ms: u64,
}

impl fmt::Debug for Piece {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Piece")
    }
}

/// 한 기록에서 지금까지 들은 화자마다의 조각. 저장하지 않는다.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard(BTreeMap<i32, Vec<Piece>>);

impl Heard {
    pub fn add(&mut self, speaker: i32, piece: Piece) {
        self.0.entry(speaker).or_default().push(piece);
    }

    /// 들은 길이가 `before`에서 늘어, 누구인지 견줄 때가 된 화자의 것.
    pub fn due(&self, before: &Self) -> Self {
        let crossed = |speaker: i32| WHEN.iter().any(|&ms| before.ms(speaker) < ms && ms <= self.ms(speaker));
        Self(self.0.iter().filter(|(speaker, _)| crossed(**speaker)).map(|(at, all)| (*at, all.clone())).collect())
    }

    /// 화자가 혼자 말한 것을 들은 길이(ms).
    pub fn ms(&self, speaker: i32) -> u64 {
        self.0.get(&speaker).map_or(0, |pieces| pieces.iter().map(|piece| piece.ms).sum())
    }

    /// 화자의 조각을 하나로 모은 것. `model`은 조각의 특징을 구한 모델이다.
    pub fn voice(&self, speaker: i32, model: &str) -> Option<Voice> {
        let (traits, ms) = gather(self.0.get(&speaker)?)?;
        Some(Voice { model: model.to_owned(), traits, ms })
    }

    /// 사용자가 화자를 바꿔 `before`가 `after`가 되었다. 남의 말이 섞인 화자의 것은 버린다.
    pub fn follow(&mut self, before: &Record, after: &Record) {
        let (became, _) = compare(before, after);
        for (speaker, pieces) in std::mem::take(&mut self.0) {
            if let Some(&to) = became.get(&speaker) {
                self.0.entry(to).or_default().extend(pieces);
            }
        }
    }
}

/// 조각을 길이만큼 무게를 두어 하나로 모은다. 나머지와 많이 다른 조각은 남의 말이나 잡음으로 보고 버린다. 남은 조각의 길이를 함께 돌려준다.
fn gather(pieces: &[Piece]) -> Option<(Vec<f32>, u64)> {
    let mut kept: Vec<&Piece> = pieces.iter().collect();
    let middle = |pieces: &[&Piece]| mix(pieces.iter().map(|piece| (&piece.traits[..], piece.ms as f32)));
    for _ in 0..3 {
        let center = middle(&kept)?;
        let mut scores: Vec<f32> = kept.iter().map(|piece| dot(&piece.traits, &center)).collect();
        scores.sort_by(f32::total_cmp);
        let half = scores.len() / 2;
        let median = if scores.len() % 2 == 1 { scores[half] } else { (scores[half - 1] + scores[half]) / 2.0 };
        let least = median - (1.0 - median).max(0.1);
        let next: Vec<&Piece> = pieces.iter().filter(|piece| dot(&piece.traits, &center) >= least).collect();
        if next.len() < (pieces.len() / 3).max(1) || next == kept {
            break;
        }
        kept = next;
    }
    Some((middle(&kept)?, kept.iter().map(|piece| piece.ms).sum()))
}

/// 무게를 두어 더한 뒤 길이를 1로 맞춘 것. 방향이 없으면 `None`.
pub fn mix<'a>(all: impl Iterator<Item = (&'a [f32], f32)>) -> Option<Vec<f32>> {
    let mut sum: Vec<f32> = Vec::new();
    for (traits, weight) in all {
        sum.resize(traits.len(), 0.0);
        sum.iter_mut().zip(traits).for_each(|(sum, of)| *sum += of * weight);
    }
    let length = dot(&sum, &sum).sqrt();
    (length.is_finite() && length > 0.0).then(|| sum.iter().map(|of| of / length).collect())
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// 다른 사람과 겹치지 않고 혼자 말한 때를 [`PIECE`]쯤씩 나눈 것. 짧은 것은 뺀다.
pub fn alone(turns: &[SpeakerTurn]) -> Vec<SpeakerTurn> {
    let mut alone = Vec::new();
    for turn in turns {
        let mut from = turn.start_ms;
        let mut others: Vec<_> = turns.iter().filter(|other| other.speaker != turn.speaker).collect();
        others.sort_by_key(|other| other.start_ms);
        for other in others.into_iter().filter(|other| other.start_ms < turn.end_ms && other.end_ms > turn.start_ms) {
            alone.push(SpeakerTurn { start_ms: from, end_ms: other.start_ms, ..*turn });
            from = from.max(other.end_ms);
        }
        alone.push(SpeakerTurn { start_ms: from, ..*turn });
    }
    alone.retain(|turn| turn.end_ms - turn.start_ms >= SHORTEST);
    let split = |turn: SpeakerTurn| {
        let length = turn.end_ms - turn.start_ms;
        let count = ((length + PIECE / 2) / PIECE).max(1);
        let at = move |i: i64| turn.start_ms + length * i / count;
        (0..count).map(move |i| SpeakerTurn { start_ms: at(i), end_ms: at(i + 1), ..turn })
    };
    alone.into_iter().flat_map(split).collect()
}

impl Record {
    /// 화면에 보일 이름. 사용자가 붙인 것이 앱이 붙인 것보다 먼저다.
    pub fn shown_names(&self) -> Vec<(i32, String)> {
        with_guessed(&self.names, &self.guessed)
    }

    /// 화면에 보낼 것. 화면은 누가 붙인 이름인지 가리지 않는다.
    pub fn for_screen(self) -> Self {
        Self { names: self.shown_names(), ..self }
    }

    /// 앱이 붙인 이름에, 아직 기록에 적지 않은 `more`를 더한 것.
    pub fn guessed_with(&self, more: &[(i32, String)]) -> Vec<(i32, String)> {
        with_guessed(&self.guessed, more)
    }

    /// 이름이 없는 화자 가운데 아는 사람을 알아본다. `kept`는 이미 나온 이름이라 바꾸지 않고, 같은 사람을 다른 화자에게 또 붙이지 않는다.
    pub fn recognize(&self, heard: &Heard, kept: &[(i32, String)], people: &People, ears: &dyn Ears) -> Vec<Guess> {
        if self.unguessed {
            return Vec::new();
        }
        let named = with_guessed(&self.names, kept);
        let taken = |name: &str| named.iter().any(|(_, known)| known == name);
        let known: Vec<_> = people.voices(ears.model()).into_iter().filter(|(name, _)| !taken(name)).collect();
        let strangers = Cast::of(&self.segments).shares().into_iter().map(|(speaker, _)| speaker);
        let strangers = strangers.filter(|speaker| named.iter().all(|(number, _)| number != speaker));
        let mut found: Vec<(i32, Likeness)> = strangers
            .filter_map(|speaker| {
                let voice = heard.voice(speaker, ears.model())?;
                Some((speaker, ears.recognize(&voice, heard.ms(speaker), &known)?))
            })
            .collect();
        found.sort_by(|(_, a), (_, b)| b.score.total_cmp(&a.score));
        let mut used = BTreeSet::new();
        found.retain(|(_, likeness)| used.insert(likeness.index));
        let guess = |(speaker, likeness): (i32, Likeness)| Guess {
            speaker,
            name: known[likeness.index].0.to_owned(),
            sure: likeness.sure,
        };
        found.into_iter().map(guess).collect()
    }

    /// 말을 마친 뒤 들은 것으로 앱이 붙이는 이름을 정한다. 새로 알아본 것만 돌려준다.
    ///
    /// 누구인지 모르게 된 화자에게는 보이던 이름을 남긴다. 그 이름이 이제 다른 화자의 것이면 남기지 않는다.
    pub fn settle_guesses(&mut self, heard: &Heard, people: &People, ears: &dyn Ears) -> Vec<Guess> {
        let unheard: Vec<_> = self.guessed.iter().filter(|(speaker, _)| heard.ms(*speaker) == 0).cloned().collect();
        let found = self.recognize(heard, &unheard, people, ears);
        self.guessed.retain(|(speaker, name)| {
            self.names.iter().all(|(_, given)| given != name)
                && found.iter().all(|new| new.speaker != *speaker && new.name != *name)
        });
        self.guessed.extend(found.iter().map(|guess| (guess.speaker, guess.name.clone())));
        found
    }
}

/// 사용자가 붙인 이름에, 이름이 없는 화자의 것만 `guessed`에서 더한 것.
pub fn with_guessed(names: &[(i32, String)], guessed: &[(i32, String)]) -> Vec<(i32, String)> {
    let unnamed = guessed.iter().filter(|(speaker, _)| names.iter().all(|(named, _)| named != speaker));
    names.iter().chain(unnamed).cloned().collect()
}

/// 누가 이름을 붙였는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum By {
    User,
    /// 앱이 알아보았고 아주 확실했다.
    App,
}

/// 지문 하나.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Print {
    /// [`Record::talk`].
    talk: u64,
    speaker: i32,
    by: By,
    voice: Voice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Person {
    name: String,
    prints: Vec<Print>,
}

/// 목록에서 지운 사람.
#[derive(Clone, Debug)]
pub struct Removed {
    at: usize,
    person: Person,
}

/// 목록에 보여 주는 사람.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub name: String,
    /// 지문을 얻은 기록의 수와, 거기에서 말한 길이(ms).
    pub talks: usize,
    pub ms: u64,
}

/// 이름을 붙인 사람들. 앱이 JSON으로 저장한다.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct People {
    list: Vec<Person>,
    /// 목록에서 지우거나 바꾼 이름의 해시. 그 이름이 적힌 기록에서 나중에 배우다가 되살아나지 않게 한다. 사용자가 그 이름을 다시 붙이면 뺀다.
    left: BTreeSet<u64>,
    /// `left`의 해시에 섞는 값. 파일에 적지 않는다.
    #[serde(skip, default = "Key::fresh")]
    key: Key,
}

impl Default for People {
    fn default() -> Self {
        Self { list: Vec::new(), left: BTreeSet::new(), key: Key::fresh() }
    }
}

/// 기록에 적을 새 [`Record::talk`].
pub fn fresh_talk() -> u64 {
    RandomState::new().hash_one(0_u8)
}

impl People {
    /// 저장한 것을 읽은 뒤 그때 쓴 `key`를 넣는다.
    pub fn unlock(self, key: Key) -> Self {
        Self { key, ..self }
    }

    pub fn known(&self) -> Vec<Known> {
        let known = |person: &Person| Known {
            name: person.name.clone(),
            talks: person.prints.iter().map(|print| print.talk).collect::<BTreeSet<_>>().len(),
            ms: person.prints.iter().map(|print| print.voice.ms).sum(),
        };
        self.list.iter().map(known).collect()
    }

    /// 견줄 수 있는 사람의 이름과 `model`로 구한 특징.
    pub fn voices<'a>(&'a self, model: &str) -> Vec<(&'a str, Vec<&'a Voice>)> {
        let voices = |person: &'a Person| {
            let same = person.prints.iter().map(|print| &print.voice).filter(|voice| voice.model == model);
            (person.name.as_str(), same.collect::<Vec<_>>())
        };
        self.list.iter().map(voices).filter(|(_, voices)| !voices.is_empty()).collect()
    }

    /// 기록 `talk`의 화자에 이름을 붙였다. 이름이 비어 있으면 지운 것이다. 그 화자의 지문이 그 사람에게 있으면 true.
    ///
    /// 새로 들은 `voice`가 없으면 전에 이 화자에서 얻은 지문을 옮긴다. 그것도 없으면 아무것도 더하지 않으므로, 녹음이 있으면 듣고 다시 부른다.
    /// 앱이 붙인 이름으로는 새 사람을 만들지 않고, 사용자가 붙인 것을 바꾸지도 않는다.
    pub fn name(&mut self, talk: u64, speaker: i32, name: &str, by: By, voice: Option<Voice>) -> bool {
        let name = name.trim();
        let here = |print: &Print| (print.talk, print.speaker) == (talk, speaker);
        let chosen = self.prints().any(|print| here(print) && print.by == By::User);
        if by == By::App && (chosen || !self.knows(name)) {
            return false;
        }
        let old = self.take(here);
        let holders: Vec<String> = old.iter().map(|(holder, _)| holder.clone()).collect();
        let prints: Vec<Print> = match voice {
            Some(voice) => vec![Print { talk, speaker, by, voice }],
            None => old.into_iter().map(|(_, print)| Print { by, ..print }).collect(),
        };
        let learned = !name.is_empty() && !prints.is_empty();
        if learned {
            self.person(name).prints.extend(prints);
        }
        self.prune(&holders);
        learned
    }

    /// 사용자가 기록 `talk`의 화자를 합치거나 나누거나 되돌려 `before`가 `after`가 되었다. 녹음을 다시 들어야 하는 화자와 그 이름을 돌려준다.
    ///
    /// 통째로 다른 화자가 된 화자의 지문은 그 화자의 사람에게 옮긴다. 일부만 바뀐 화자의 지문에는 남의 목소리가 섞였으므로 뺀다.
    pub fn follow(&mut self, talk: u64, before: &Record, after: &Record) -> Vec<(i32, String)> {
        let (became, mixed) = compare(before, after);
        let taken = self.take(|print| print.talk == talk);
        let holders: Vec<String> = taken.iter().map(|(holder, _)| holder.clone()).collect();
        let named = |speaker: i32| after.names.iter().find(|(number, _)| *number == speaker).map(|(_, name)| name);
        let holder = |speaker: i32| taken.iter().find(|(_, print)| print.speaker == speaker).map(|(holder, _)| holder);
        let mut moved = Vec::new();
        for (from, print) in &taken {
            let Some(&to) = became.get(&print.speaker) else { continue };
            // 목록에서 이름을 바꿨으면 기록에는 앞의 이름이 있다. 지문을 가진 사람을 먼저 찾는다.
            let person = if to == print.speaker { Some(from) } else { holder(to).or(named(to)) };
            if let Some(person) = person.filter(|person| self.knows(person)) {
                moved.push((person.clone(), Print { speaker: to, ..print.clone() }));
            }
        }
        let again = mixed.into_iter().filter_map(|speaker| {
            let given = named(speaker)?;
            let name = holder(speaker).unwrap_or(given);
            self.may_learn(name).then(|| (speaker, name.clone()))
        });
        let again = again.collect();
        for (person, print) in moved {
            self.person(&person).prints.push(print);
        }
        self.prune(&holders);
        again
    }

    /// 목록에서 이름을 바꾼다. 이미 있는 이름이면 한 사람으로 모은다. 바꿀 수 없으면 false.
    pub fn rename(&mut self, old: &str, new: &str) -> bool {
        let new = new.trim();
        let Some(at) = self.list.iter().position(|person| person.name == old) else { return false };
        if new.is_empty() || new == old {
            return false;
        }
        self.left.insert(self.trace(old));
        self.welcome(new);
        if self.knows(new) {
            let prints = self.list.remove(at).prints;
            self.person(new).prints.extend(prints);
        } else {
            self.list[at].name = new.to_owned();
        }
        true
    }

    /// 사람과 그 지문을 모두 지운다. 되돌릴 수 있게 지운 것을 돌려준다.
    pub fn remove(&mut self, name: &str) -> Option<Removed> {
        let at = self.list.iter().position(|person| person.name == name)?;
        let person = self.list.remove(at);
        self.left.insert(self.trace(name));
        Some(Removed { at, person })
    }

    /// 지운 사람을 되돌린다. 그사이에 같은 이름을 다시 붙였으면 한 사람으로 모은다.
    pub fn restore(&mut self, Removed { at, person }: Removed) {
        self.welcome(&person.name);
        match self.list.iter_mut().find(|known| known.name == person.name) {
            Some(known) => known.prints.extend(person.prints),
            None => self.list.insert(at.min(self.list.len()), person),
        }
    }

    /// 사용자가 이 이름을 직접 붙였다. 전에 목록에서 지웠어도 다시 배운다.
    pub fn welcome(&mut self, name: &str) {
        self.left.remove(&self.trace(name.trim()));
    }

    /// 사용자가 전에 이름을 붙인 화자에서 배운다. [`Self::name`]과 달리, 목록에서 지운 사람은 되살리지 않는다.
    pub fn learn(&mut self, talk: u64, speaker: i32, name: &str, voice: Option<Voice>) -> bool {
        self.may_learn(name) && self.name(talk, speaker, name, By::User, voice)
    }

    /// 기록 `talk`의 화자에서 얻은 지문이 아직 `name`에게 있으면 뺀다.
    pub fn unlearn(&mut self, talk: u64, speaker: i32, name: &str) {
        if self.holder(talk, speaker) == Some(name) {
            self.name(talk, speaker, "", By::User, None);
        }
    }

    fn may_learn(&self, name: &str) -> bool {
        self.knows(name) || !self.left.contains(&self.trace(name))
    }

    fn trace(&self, name: &str) -> u64 {
        self.key.hash(&[name])
    }

    /// 기록 `talk`에서 배운 것이 있는지 여부.
    pub fn has(&self, talk: u64) -> bool {
        self.prints().any(|print| print.talk == talk)
    }

    /// 기록 `talk`의 화자 `speaker`에서 얻은 지문을 가진 사람.
    pub fn holder(&self, talk: u64, speaker: i32) -> Option<&str> {
        let has = |person: &&Person| person.prints.iter().any(|print| (print.talk, print.speaker) == (talk, speaker));
        self.list.iter().find(has).map(|person| &*person.name)
    }

    /// `model`이 아닌 모델로 구해 다시 들어야 하는 지문의 기록.
    pub fn outdated(&self, model: &str) -> BTreeSet<u64> {
        self.prints().filter(|print| print.voice.model != model).map(|print| print.talk).collect()
    }

    /// 기록 `talk`의 지문을 다시 들은 특징으로 바꾼다. 듣지 못한 화자의 것은 버리고, 그사이에 지운 지문은 만들지 않는다.
    pub fn renew(&mut self, talk: u64, heard: &Heard, model: &str) {
        for person in &mut self.list {
            person.prints.retain_mut(|print| {
                if print.talk != talk {
                    return true;
                }
                let voice = heard.voice(print.speaker, model);
                voice.map(|voice| print.voice = voice).is_some()
            });
        }
    }

    /// `model`이 아닌 모델로 구했고 다시 들을 녹음도 없는 지문을 버린다. 이름은 목록에 남는다.
    pub fn drop_outdated(&mut self, model: &str, taped: impl Fn(u64) -> bool) {
        for person in &mut self.list {
            person.prints.retain(|print| print.voice.model == model || taped(print.talk));
        }
    }

    fn knows(&self, name: &str) -> bool {
        self.list.iter().any(|person| person.name == name)
    }

    fn prints(&self) -> impl Iterator<Item = &Print> {
        self.list.iter().flat_map(|person| &person.prints)
    }

    /// 이 이름의 사람. 없으면 만든다.
    fn person(&mut self, name: &str) -> &mut Person {
        let at = self.list.iter().position(|person| person.name == name).unwrap_or_else(|| {
            self.list.push(Person { name: name.to_owned(), prints: Vec::new() });
            self.list.len() - 1
        });
        &mut self.list[at]
    }

    /// `which`인 지문을 가진 사람의 이름과 함께 빼낸다.
    fn take(&mut self, which: impl Fn(&Print) -> bool) -> Vec<(String, Print)> {
        let take = |person: &mut Person| {
            let name = person.name.clone();
            person.prints.extract_if(.., |print| which(print)).map(|print| (name.clone(), print)).collect::<Vec<_>>()
        };
        self.list.iter_mut().flat_map(take).collect()
    }

    /// 지문을 잃어 하나도 남지 않은 사람은 목록에서 뺀다. 이름을 잘못 적었다가 고친 것일 수 있다.
    fn prune(&mut self, holders: &[String]) {
        self.list.retain(|person| !person.prints.is_empty() || !holders.contains(&person.name));
    }
}

/// 한 화자가 말한 때. 구간의 번호와 그 안의 시작과 끝(ms)이고, 겹치거나 이어진 것은 하나로 합쳤다.
type Spoken = Vec<(i32, i64, i64)>;

/// 통째로 다른 화자가 되었거나 그대로인 화자와 바뀐 뒤의 번호, 그리고 바뀐 뒤의 화자 가운데 그렇게 설명되지 않는 것.
fn compare(before: &Record, after: &Record) -> (BTreeMap<i32, i32>, Vec<i32>) {
    let (before, after) = (spoken(before), spoken(after));
    let (mut became, mut mixed) = (BTreeMap::new(), Vec::new());
    for (&to, now) in &after {
        let whole = |from: i32, was: &Spoken| {
            // 전부터 겹쳐 말한 화자가 사라진 것이 아니라면 그대로다.
            let stays = from != to && after.get(&from).is_some_and(|now| covers(now, was));
            !stays && covers(now, was)
        };
        let sources: Vec<i32> = before.iter().filter(|(from, was)| whole(**from, was)).map(|(from, _)| *from).collect();
        let all = joined(sources.iter().flat_map(|from| before[from].clone()).collect());
        if covers(&all, now) {
            became.extend(sources.into_iter().map(|from| (from, to)));
        } else {
            mixed.push(to);
        }
    }
    (became, mixed)
}

fn spoken(record: &Record) -> BTreeMap<i32, Spoken> {
    let mut all: BTreeMap<i32, Spoken> = BTreeMap::new();
    for segment in &record.segments {
        for turn in &segment.turns {
            all.entry(turn.speaker).or_default().push((segment.id, turn.start_ms, turn.end_ms));
        }
    }
    all.into_iter().map(|(speaker, spoken)| (speaker, joined(spoken))).collect()
}

fn joined(mut spoken: Spoken) -> Spoken {
    spoken.sort_unstable();
    spoken.dedup_by(|next, last| {
        let meets = next.0 == last.0 && next.1 <= last.2;
        if meets {
            last.2 = last.2.max(next.2);
        }
        meets
    });
    spoken
}

/// `part`의 모든 때가 `whole`에 있는지 여부.
fn covers(whole: &Spoken, part: &Spoken) -> bool {
    part.iter()
        .all(|&(id, start, end)| whole.iter().any(|&(other, from, to)| other == id && from <= start && end <= to))
}

#[cfg(test)]
mod tests;
