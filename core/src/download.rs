//! 파일 내려받기. 앱은 모델을, xtask는 빌드에 쓰는 파일을 받는다.

use std::{
    cell::Cell,
    error::Error,
    fmt::{self, Display, Formatter},
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    say::common,
    state::{Transfer, Wait},
};

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// 받지 못한 까닭. 사용자가 할 수 있는 일이 다른 것끼리 나눈다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Network,
    /// 데이터 요금이 드는 연결만 있어 받지 않았다. [`Watch::metered`]가 있을 때만 생긴다.
    Metered,
    Space,
    Server,
    /// 서버의 파일이 받으려던 것과 크기가 다르다.
    Changed,
    /// 받은 파일이 원본과 다르다.
    Damaged,
    Other,
}

impl Reason {
    pub fn of(error: &(dyn Error + 'static)) -> Self {
        if let Some(failure) = error.downcast_ref::<Failure>() {
            return failure.reason;
        }
        match error.downcast_ref::<io::Error>().map(io::Error::kind) {
            Some(io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) => Self::Space,
            _ => Self::Other,
        }
    }

    /// 연결만 돌아오면 이어 받을 수 있는지 여부. 나머지는 다시 해도 같은 까닭으로 실패하기 쉽다.
    pub fn passes(self) -> bool {
        matches!(self, Self::Network | Self::Metered)
    }

    /// 사용자에게 보여 줄 글.
    pub fn text(self) -> &'static str {
        match self {
            Self::Network => common::download_offline(),
            Self::Metered => common::download_metered(),
            Self::Space => common::download_no_space(),
            Self::Server => common::download_server(),
            Self::Changed => common::download_changed(),
            Self::Damaged => common::download_damaged(),
            Self::Other => common::download_failed(),
        }
    }
}

/// 까닭을 아는 오류. 원래 오류는 로그에만 적는다.
#[derive(Debug)]
pub struct Failure {
    reason: Reason,
    cause: Box<dyn Error + Send + Sync>,
}

impl Failure {
    pub fn new(reason: Reason, cause: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self { reason, cause: cause.into() }
    }
}

impl Display for Failure {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        self.cause.fmt(f)
    }
}

impl Error for Failure {}

/// 서버의 답.
pub struct Answer {
    /// HTTP 상태 코드.
    pub status: u16,
    /// 서버에 있는 파일 전체의 크기. 서버가 알려 주지 않으면 `None`.
    pub whole: Option<u64>,
    pub body: Box<dyn Read>,
}

/// 답의 header에서 파일 전체의 크기를 읽는다. 일부만 보낸 답의 `Content-Length`는 그 일부의 크기다.
pub fn whole_size(status: u16, content_range: Option<&str>, content_length: Option<&str>) -> Option<u64> {
    let size = match status {
        200 => content_length?,
        206 => content_range?.rsplit_once('/')?.1,
        _ => return None,
    };
    size.trim().parse().ok()
}

pub struct Request<'a> {
    pub url: &'a str,
    /// `Range` header의 값.
    pub range: Option<&'a str>,
    /// 데이터 요금이 들지 않는 연결로만 요청할지 여부. 그런 연결이 없으면 [`Reason::Metered`]로 실패한다.
    pub free_only: bool,
}

pub type Get = fn(&Request) -> Result<Answer>;

/// 서버에 알리는 이름. 기기나 사용자를 알 수 있는 것을 넣지 않는다.
pub const AGENT: &str = "Verbatim";

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// 연결이 끊긴 뒤 다시 요청하기까지 기다리는 시간. 실패할 때마다 두 배로 늘린다.
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// 연결이 끊긴 채로 이만큼 지나면 받기를 멈춘다.
const GIVE_UP_AFTER: Duration = Duration::from_secs(600);

/// 기다리는 동안 멈추라고 했는지 확인하는 간격.
const CHECK_EVERY: Duration = Duration::from_millis(100);

/// 받는 동안 요금이 드는 연결로 바뀌었는지 확인하는 간격.
const CHECK_COST_EVERY: Duration = Duration::from_secs(1);

/// 진행 상황을 알리는 간격.
const REPORT_EVERY: Duration = Duration::from_millis(500);

/// 받는 빠르기를 고르게 하는 시간. 짧으면 남은 시간이 오르내리고, 길면 연결이 바뀐 것이 늦게 보인다.
const STEADY: Duration = Duration::from_secs(8);

/// 지금까지의 빠르기 `before`에 방금 `elapsed` 동안 잰 `now`를 섞는다. 단위는 1초에 받은 바이트다.
fn steady(before: Option<f64>, now: f64, elapsed: Duration) -> f64 {
    let Some(before) = before else { return now };
    let fresh = 1.0 - (-elapsed.as_secs_f64() / STEADY.as_secs_f64()).exp();
    before + (now - before) * fresh
}

/// 내려받는 동안 진행 상황을 받고 도중에 멈추는 쪽.
pub struct Watch<'a> {
    pub cancel: &'a AtomicBool,
    pub report: &'a dyn Fn(Transfer),
    /// 지금 데이터 요금이 드는 연결을 쓰는지 알려 주는 함수. 있으면 요금이 들지 않는 연결로만 받고, 없으면 어느 연결로든 받는다.
    pub metered: Option<&'a dyn Fn() -> bool>,
}

impl Watch<'_> {
    /// 멈추라고 했으면 오류를 돌려준다.
    pub fn keep_going(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) { Err(io::Error::other("canceled")) } else { Ok(()) }
    }

    /// 다 받은 파일을 검증하기 시작했음을 알린다.
    pub fn verifying(&self, total_bytes: u64) {
        (self.report)(Transfer { done_bytes: total_bytes, total_bytes, verifying: true, ..Transfer::default() });
    }
}

/// 파일의 크기. 파일이 없으면 0.
pub fn size(path: &Path) -> u64 {
    fs::metadata(path).ok().filter(|m| m.is_file()).map_or(0, |m| m.len())
}

/// `url`의 `start`번째 바이트부터 `total`바이트를 `part`에 받는다. `part`에 이미 받은 만큼은 건너뛴다.
pub fn fetch(get: Get, url: &str, start: u64, total: u64, part: &Path, watch: &Watch) -> Result<()> {
    let mut done = size(part);
    if done > total {
        fs::remove_file(part)?;
        done = 0;
    }
    if done < total {
        // 파일 전체를 받을 때는 서버가 Range를 무시해도 처음부터 받으면 된다. 파일의 일부를 받을 때는 그럴 수 없다.
        let whole_file = start == 0;
        let range = (!whole_file || done > 0).then(|| format!("bytes={}-{}", start + done, start + total - 1));
        let incoming = Incoming::request(get, url.to_owned(), range, watch.metered.is_some());
        let Piece::Answer { status, whole } = incoming.next(watch)? else {
            return Err("the download thread skipped the answer".into());
        };
        if let Some(whole) = whole.filter(|&whole| whole_file && whole != total) {
            return Err(Failure::new(Reason::Changed, format!("the file has {whole} bytes, not {total}")).into());
        }
        match status {
            206 => {}
            200 if whole_file => done = 0,
            200 => return Err(Failure::new(Reason::Server, "the server ignores ranges").into()),
            // 받은 만큼보다 짧은 파일로 바뀌었다.
            416 => return Err(Failure::new(Reason::Changed, "the range is out of the file").into()),
            code => return Err(Failure::new(Reason::Server, format!("HTTP {code}")).into()),
        }
        receive(&incoming, done, total, part, watch)?;
    }
    match size(part) {
        size if size == total => Ok(()),
        // 서버가 답을 끝까지 보내기 전에 연결이 끊겼다.
        size => Err(Failure::new(Reason::Network, format!("received {size} / {total} bytes")).into()),
    }
}

/// [`fetch`]와 같고, 연결이 끊기거나 요금이 드는 연결만 남으면 받은 부분을 두고 쓸 수 있는 연결을 기다린다. 다른 까닭으로 실패하면 바로 오류를 돌려준다.
pub fn fetch_patiently(get: Get, url: &str, start: u64, total: u64, part: &Path, watch: &Watch) -> Result<()> {
    let began = Instant::now();
    let clock = Clock { now: &|| began.elapsed(), sleep: &thread::sleep };
    keep_fetching(&|| fetch(get, url, start, total, part, watch), total, part, watch, &clock)
}

/// 기다리는 데 쓰는 시계. 시험에서는 바로 흐르는 것으로 바꾼다.
struct Clock<'a> {
    now: &'a dyn Fn() -> Duration,
    sleep: &'a dyn Fn(Duration),
}

fn keep_fetching(
    attempt: &dyn Fn() -> Result<()>,
    total: u64,
    part: &Path,
    watch: &Watch,
    clock: &Clock,
) -> Result<()> {
    let mut most = size(part);
    let mut wait = FIRST_WAIT;
    let mut lost = None;
    loop {
        let Err(error) = attempt() else { return Ok(()) };
        let waiting = match Reason::of(&*error) {
            Reason::Network => Wait::Connection,
            Reason::Metered => Wait::Free,
            _ => return Err(error),
        };
        let done = size(part);
        // 서버가 처음부터 다시 보내면 받은 크기가 줄어든다. 전보다 더 받았을 때만 이어진 것으로 본다.
        if done > most {
            (most, wait, lost) = (done, FIRST_WAIT, None);
        }
        let since = *lost.get_or_insert_with(clock.now);
        if (clock.now)() - since >= GIVE_UP_AFTER {
            return Err(error);
        }
        (watch.report)(Transfer {
            done_bytes: done,
            total_bytes: total,
            waiting: Some(waiting),
            ..Transfer::default()
        });
        let until = (clock.now)() + wait;
        while let Some(left) = until.checked_sub((clock.now)()).filter(|left| !left.is_zero()) {
            watch.keep_going()?;
            (clock.sleep)(left.min(CHECK_EVERY));
        }
        watch.keep_going()?;
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}

/// Android에서는 앱이 시스템의 HTTP 구현을 쓴다. TLS 구현을 앱에 넣지 않아도 된다. PC의 연결은 모두 요금이 들지 않는 것으로 본다.
#[cfg(not(target_os = "android"))]
pub fn get(request: &Request) -> Result<Answer> {
    let &Request { url, range, .. } = request;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_per_read(Some(READ_TIMEOUT))
        .http_status_as_error(false)
        .user_agent(AGENT)
        .build()
        .into();
    let mut request = agent.get(url);
    if let Some(range) = range {
        request = request.header("Range", range);
    }
    let response = request.call()?;
    let status = response.status().as_u16();
    let header = |name| response.headers().get(name).and_then(|value| value.to_str().ok());
    let whole = whole_size(status, header("Content-Range"), header("Content-Length"));
    Ok(Answer { status, whole, body: Box::new(response.into_body().into_reader()) })
}

/// 다른 스레드가 요청하고 받은 것.
///
/// 연결하거나 읽는 동안에는 제한 시간까지 멈출 수 없다. 받는 일을 따로 맡겨 두면 취소했을 때 기다리지 않고 돌아올 수 있다. 맡은
/// 스레드는 받을 쪽이 없어진 것을 알거나 제한 시간이 지나면 연결을 닫고 끝난다.
struct Incoming {
    pieces: Receiver<Result<Piece>>,
    /// 연결에 요금이 드는지 마지막으로 확인한 때.
    cost_checked: Cell<Instant>,
}

enum Piece {
    /// 맨 처음에 한 번 온다. 내용은 [`Answer`]와 같다.
    Answer {
        status: u16,
        whole: Option<u64>,
    },
    Data(Vec<u8>),
    End,
}

impl Incoming {
    fn request(get: Get, url: String, range: Option<String>, free_only: bool) -> Self {
        /// 파일에 쓰는 것이 늦어질 때 미리 받아 두는 조각의 수.
        const AHEAD: usize = 8;
        let (sender, pieces) = sync_channel(AHEAD);
        thread::spawn(move || {
            let mut body = match get(&Request { url: &url, range: range.as_deref(), free_only }) {
                Ok(Answer { status, whole, body }) => {
                    if sender.send(Ok(Piece::Answer { status, whole })).is_err() {
                        return;
                    }
                    body
                }
                Err(e) => return drop(sender.send(Err(e))),
            };
            loop {
                let mut buffer = vec![0; 1 << 16];
                let piece = match body.read(&mut buffer) {
                    Ok(0) => return drop(sender.send(Ok(Piece::End))),
                    Ok(n) => {
                        buffer.truncate(n);
                        Ok(Piece::Data(buffer))
                    }
                    Err(e) => Err(e.into()),
                };
                let failed = piece.is_err();
                if sender.send(piece).is_err() || failed {
                    return;
                }
            }
        });
        Self { pieces, cost_checked: Cell::new(Instant::now()) }
    }

    /// 다음 조각을 기다린다. 멈추라고 했거나 요금이 드는 연결로 바뀌었으면 오류를 돌려준다.
    fn next(&self, watch: &Watch) -> Result<Piece> {
        loop {
            watch.keep_going()?;
            self.check_cost(watch)?;
            match self.pieces.recv_timeout(CHECK_EVERY) {
                Ok(Ok(piece)) => return Ok(piece),
                Ok(Err(e)) if Reason::of(&*e) == Reason::Metered => return Err(e),
                Ok(Err(e)) => return Err(Failure::new(Reason::Network, e).into()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err("the download thread stopped".into()),
            }
        }
    }

    /// VPN의 연결은 그 아래의 Wi-Fi가 모바일 데이터로 바뀌어도 끊기지 않으므로 받는 도중에도 확인한다.
    fn check_cost(&self, watch: &Watch) -> Result<()> {
        let Some(metered) = watch.metered else { return Ok(()) };
        if self.cost_checked.get().elapsed() < CHECK_COST_EVERY {
            return Ok(());
        }
        self.cost_checked.set(Instant::now());
        if metered() { Err(Failure::new(Reason::Metered, "the connection became metered").into()) } else { Ok(()) }
    }
}

/// 받은 것을 `part`의 `done`번째 바이트부터 적는다.
fn receive(incoming: &Incoming, mut done: u64, total: u64, part: &Path, watch: &Watch) -> Result<()> {
    let mut file = File::options().create(true).write(true).truncate(false).open(part)?;
    file.set_len(done)?;
    file.seek(SeekFrom::Start(done))?;
    let report = |done_bytes, bytes_per_sec| {
        (watch.report)(Transfer { done_bytes, total_bytes: total, bytes_per_sec, ..Transfer::default() });
    };
    report(done, 0);
    let (mut since, mut received, mut rate) = (Instant::now(), 0, None);
    loop {
        let Piece::Data(data) = incoming.next(watch)? else { return Ok(()) };
        let n = data.len() as u64;
        if done + n > total {
            // 크기를 알려 주지 않는 서버다. 받은 것은 다른 파일이므로 남기지 않는다.
            drop(file);
            fs::remove_file(part)?;
            return Err(Failure::new(Reason::Changed, format!("the file is longer than {total} bytes")).into());
        }
        file.write_all(&data)?;
        done += n;
        received += n;
        let elapsed = since.elapsed();
        if elapsed >= REPORT_EVERY {
            let steady = steady(rate, received as f64 / elapsed.as_secs_f64(), elapsed);
            rate = Some(steady);
            report(done, steady as u64);
            (since, received) = (Instant::now(), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        io::{BufRead, BufReader},
        net::TcpListener,
        thread::JoinHandle,
    };

    use tempfile::tempdir;

    use super::*;

    /// 답하지 않는 서버가 멈춰 있는 시간. 기다리지 않고 끝났는지는 이것과 견줘 본다.
    const FOREVER: Duration = Duration::from_secs(600);

    /// 요청 하나에 답하는 HTTP 서버. 받은 Range header를 돌려준다.
    fn serve(status: &'static str, body: Vec<u8>) -> (String, JoinHandle<Option<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(io::Result::ok);
            let head: Vec<String> = lines.take_while(|line| !line.is_empty()).collect();
            write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            stream.write_all(&body).unwrap();
            head.iter().find_map(|line| line.to_lowercase().strip_prefix("range: ").map(str::to_owned))
        });
        (url, server)
    }

    fn quiet(cancel: &AtomicBool) -> Watch<'_> {
        Watch { cancel, report: &|_| {}, metered: None }
    }

    #[test]
    fn an_interrupted_file_is_continued() {
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        fs::write(&part, b"hello ").unwrap();
        let (url, server) = serve("206 Partial Content", b"world".to_vec());
        let reports = RefCell::new(Vec::new());
        let report = |t: Transfer| reports.borrow_mut().push(t.done_bytes);
        fetch(get, &url, 0, 11, &part, &Watch { cancel: &AtomicBool::new(false), report: &report, metered: None })
            .unwrap();
        assert_eq!(server.join().unwrap().as_deref(), Some("bytes=6-10"));
        assert_eq!(fs::read(&part).unwrap(), b"hello world");
        assert_eq!(*reports.borrow(), [6]);
    }

    #[test]
    fn a_server_without_ranges_sends_the_whole_file_again() {
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        fs::write(&part, b"old").unwrap();
        let (url, server) = serve("200 OK", b"whole".to_vec());
        fetch(get, &url, 0, 5, &part, &quiet(&AtomicBool::new(false))).unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(&part).unwrap(), b"whole");
    }

    #[test]
    fn a_range_of_an_archive_cannot_come_from_such_a_server() {
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        let (url, server) = serve("200 OK", b"everything".to_vec());
        assert!(fetch(get, &url, 100, 5, &part, &quiet(&AtomicBool::new(false))).is_err());
        assert_eq!(server.join().unwrap().as_deref(), Some("bytes=100-104"));
        assert!(!part.exists());
    }

    #[test]
    fn a_short_answer_keeps_what_arrived() {
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        let get: Get = |_| Ok(Answer { status: 200, whole: Some(9), body: Box::new(&b"abc"[..]) });
        let error = fetch(get, "", 0, 9, &part, &quiet(&AtomicBool::new(false))).unwrap_err().to_string();
        assert!(error.contains("3 / 9"), "{error}");
        assert_eq!(size(&part), 3);
    }

    #[test]
    fn a_server_that_does_not_answer_can_be_canceled_at_once() {
        struct Silent;
        impl Read for Silent {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                thread::sleep(FOREVER);
                Ok(0)
            }
        }
        // 연결할 때와 읽을 때 응답이 없다.
        let connecting: Get = |_| {
            thread::sleep(FOREVER);
            Err("timeout".into())
        };
        let reading: Get = |_| Ok(Answer { status: 200, whole: Some(9), body: Box::new(Silent) });
        for get in [connecting, reading] {
            let dir = tempdir().unwrap();
            let cancel = AtomicBool::new(false);
            thread::scope(|scope| {
                scope.spawn(|| {
                    thread::sleep(Duration::from_millis(200));
                    cancel.store(true, Ordering::Relaxed);
                });
                let started = Instant::now();
                assert!(fetch_patiently(get, "", 0, 9, &dir.path().join("file.part"), &quiet(&cancel)).is_err());
                assert!(started.elapsed() < FOREVER / 10, "{:?}", started.elapsed());
            });
        }
    }

    #[test]
    fn a_file_of_another_size_is_not_received_again_and_again() {
        assert_eq!(whole_size(200, None, Some("12")), Some(12));
        assert_eq!(whole_size(206, Some("bytes 5-8/12"), Some("4")), Some(12));
        assert_eq!(whole_size(206, Some("bytes 5-8/*"), Some("4")), None);
        assert_eq!(whole_size(206, None, Some("4")), None);
        // 처음부터 받을 때와 이어 받을 때, 크기를 알려 줄 때와 알려 주지 않을 때.
        let longer: Get = |_| Ok(Answer { status: 200, whole: Some(12), body: Box::new(&b"longer file."[..]) });
        let silent: Get = |_| Ok(Answer { status: 200, whole: None, body: Box::new(&b"longer file."[..]) });
        let resumed: Get = |_| Ok(Answer { status: 206, whole: Some(12), body: Box::new(&b"file"[..]) });
        let shorter: Get = |_| Ok(Answer { status: 416, whole: None, body: Box::new(io::empty()) });
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        for (get, before, after) in
            [(longer, "", ""), (silent, "", ""), (resumed, "abc", "abc"), (shorter, "abc", "abc")]
        {
            fs::write(&part, before).unwrap();
            // 기다리지 않고 바로 끝난다.
            let error = fetch_patiently(get, "", 0, 9, &part, &quiet(&AtomicBool::new(false))).unwrap_err();
            assert_eq!(Reason::of(&*error), Reason::Changed, "{error}");
            assert_eq!(fs::read_to_string(&part).unwrap_or_default(), after);
        }
        // zip의 일부를 받을 때는 전체의 크기가 그 일부보다 크다.
        fs::remove_file(&part).ok();
        let piece: Get = |_| Ok(Answer { status: 206, whole: Some(500), body: Box::new(&b"piece"[..]) });
        fetch(piece, "", 100, 5, &part, &quiet(&AtomicBool::new(false))).unwrap();
        assert_eq!(fs::read(&part).unwrap(), b"piece");
    }

    #[test]
    fn a_moment_of_another_speed_hardly_changes_the_time_left() {
        let half = Duration::from_millis(500);
        assert_eq!(steady(None, 10e6, half), 10e6);
        let stalled = steady(Some(10e6), 0.0, half);
        assert!((9e6..10e6).contains(&stalled), "{stalled}");
        // 연결이 정말로 느려졌으면 30초 안에 따라간다.
        let slowed = (0..60).fold(10e6, |rate, _| steady(Some(rate), 1e6, half));
        assert!((1e6..1.3e6).contains(&slowed), "{slowed}");
    }

    #[test]
    fn a_failure_tells_the_user_why() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("java.net.SocketException"))
            }
        }
        let offline: Get = |_| Err("java.net.UnknownHostException".into());
        let broken: Get = |_| Ok(Answer { status: 200, whole: None, body: Box::new(Broken) });
        let missing: Get = |_| Ok(Answer { status: 404, whole: None, body: Box::new(io::empty()) });
        let short: Get = |_| Ok(Answer { status: 200, whole: None, body: Box::new(&b"abc"[..]) });
        let dir = tempdir().unwrap();
        let expected = [
            (offline, Reason::Network),
            (broken, Reason::Network),
            (missing, Reason::Server),
            (short, Reason::Network),
        ];
        for (get, reason) in expected {
            let part = dir.path().join("file.part");
            let error = fetch(get, "", 0, 9, &part, &quiet(&AtomicBool::new(false))).unwrap_err();
            assert_eq!(Reason::of(&*error), reason, "{error}");
        }
        assert_eq!(Reason::of(&io::Error::from(io::ErrorKind::StorageFull)), Reason::Space);
        assert_eq!(Reason::of(&io::Error::other("?")), Reason::Other);
    }

    /// 시도할 때마다 `attempt`가 차례와 파일을 받아 답한다. 결과, 시도한 때(초), 알린 상황을 돌려준다. 시간은 기다릴 때만
    /// 흐르고, `cancel_at`초가 되면 멈추라고 한다.
    fn patiently(
        attempt: impl Fn(usize, &Path) -> Result<()>,
        cancel_at: Option<u64>,
    ) -> (Result<()>, Vec<f64>, Vec<Transfer>, Duration) {
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        let (now, cancel) = (Cell::new(Duration::ZERO), AtomicBool::new(false));
        let (tries, reports) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
        let sleep = |time| {
            now.set(now.get() + time);
            if cancel_at.is_some_and(|at| now.get() >= Duration::from_secs(at)) {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let clock = Clock { now: &|| now.get(), sleep: &sleep };
        let report = |transfer| reports.borrow_mut().push(transfer);
        let watch = Watch { cancel: &cancel, report: &report, metered: None };
        let attempt = || {
            tries.borrow_mut().push(now.get().as_secs_f64());
            let count = tries.borrow().len();
            attempt(count, &part)
        };
        let result = keep_fetching(&attempt, 100, &part, &watch, &clock);
        (result, tries.take(), reports.take(), now.get())
    }

    fn lost() -> Result<()> {
        Err(Failure::new(Reason::Network, "the connection was lost").into())
    }

    #[test]
    fn a_lost_connection_is_tried_again_less_and_less_often_until_it_is_given_up() {
        let (result, tries, reports, _) = patiently(|_, _| lost(), None);
        assert_eq!(Reason::of(&*result.unwrap_err()), Reason::Network);
        assert_eq!(tries[..8], [0.0, 1.0, 3.0, 7.0, 15.0, 31.0, 61.0, 91.0]);
        let last = *tries.last().unwrap();
        assert!((600.0..630.0).contains(&last), "{last}");
        // 마지막으로 실패한 뒤에는 기다린다고 알리지 않는다.
        assert_eq!(reports.len(), tries.len() - 1);
        assert!(
            reports.iter().all(|transfer| transfer.waiting == Some(Wait::Connection) && transfer.total_bytes == 100)
        );
    }

    #[test]
    fn receiving_more_starts_the_waiting_over() {
        // 여섯 번째에서 조금 더 받고 끊긴다. 그 뒤에는 계속 끊긴 채로 있다.
        let (result, tries, reports, _) = patiently(
            |count, part| {
                if count == 6 {
                    fs::write(part, b"more")?;
                }
                lost()
            },
            None,
        );
        assert!(result.is_err());
        assert_eq!(tries[5..9], [31.0, 32.0, 34.0, 38.0]);
        assert!(*tries.last().unwrap() >= 631.0);
        assert_eq!((reports[4].done_bytes, reports[5].done_bytes), (0, 4));
    }

    #[test]
    fn a_connection_that_comes_back_finishes_the_file() {
        let (result, tries, ..) = patiently(|count, _| if count < 4 { lost() } else { Ok(()) }, None);
        assert!(result.is_ok());
        assert_eq!(tries, [0.0, 1.0, 3.0, 7.0]);
    }

    #[test]
    fn only_a_lost_connection_is_worth_waiting_for() {
        for reason in [Reason::Server, Reason::Changed, Reason::Space, Reason::Damaged, Reason::Other] {
            let (result, tries, reports, _) = patiently(|_, _| Err(Failure::new(reason, "no").into()), None);
            assert_eq!(Reason::of(&*result.unwrap_err()), reason);
            assert_eq!((tries.len(), reports.len()), (1, 0));
        }
    }

    #[test]
    fn a_free_connection_is_waited_for_instead_of_paying() {
        let metered = || Err(Failure::new(Reason::Metered, "only mobile data").into());
        // Wi-Fi가 끊긴 뒤 모바일 데이터로 바뀌었다가 Wi-Fi가 돌아온다.
        let attempt = |count, _: &Path| match count {
            1 => lost(),
            2 | 3 => metered(),
            _ => Ok(()),
        };
        let (result, tries, reports, _) = patiently(attempt, None);
        assert!(result.is_ok());
        assert_eq!(tries, [0.0, 1.0, 3.0, 7.0]);
        let waits: Vec<_> = reports.iter().map(|transfer| transfer.waiting).collect();
        assert_eq!(waits, [Some(Wait::Connection), Some(Wait::Free), Some(Wait::Free)]);
        let (result, tries, ..) = patiently(|_, _| metered(), None);
        assert_eq!(Reason::of(&*result.unwrap_err()), Reason::Metered);
        assert!(*tries.last().unwrap() >= 600.0);
    }

    #[test]
    fn a_request_says_whether_it_may_cost() {
        let get: Get = |request| {
            let reason = if request.free_only { Reason::Metered } else { Reason::Other };
            Err(Failure::new(reason, "refused").into())
        };
        let dir = tempdir().unwrap();
        let free: &dyn Fn() -> bool = &|| false;
        for (metered, expected) in [(Some(free), Reason::Metered), (None, Reason::Network)] {
            let cancel = AtomicBool::new(false);
            let watch = Watch { metered, ..quiet(&cancel) };
            let error = fetch(get, "", 0, 9, &dir.path().join("file.part"), &watch).unwrap_err();
            assert_eq!(Reason::of(&*error), expected);
        }
    }

    /// 조금씩 끝없이 보내거나, 앞부분만 보내고 멈춘 서버.
    struct Slow {
        endless: bool,
        sent: bool,
    }

    impl Read for Slow {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.sent {
                thread::sleep(if self.endless { Duration::from_millis(50) } else { FOREVER });
            }
            self.sent = true;
            buffer[0] = b'a';
            Ok(1)
        }
    }

    #[test]
    fn a_connection_that_starts_to_cost_is_left_midway() {
        let flowing: Get =
            |_| Ok(Answer { status: 200, whole: Some(9_000), body: Box::new(Slow { endless: true, sent: false }) });
        let stalled: Get =
            |_| Ok(Answer { status: 200, whole: Some(9_000), body: Box::new(Slow { endless: false, sent: false }) });
        for get in [flowing, stalled] {
            let dir = tempdir().unwrap();
            let part = dir.path().join("file.part");
            let cancel = AtomicBool::new(false);
            let checks = Cell::new(0);
            // 두 번째로 확인할 때 바뀌어 있다.
            let metered = || {
                checks.set(checks.get() + 1);
                checks.get() == 2
            };
            let started = Instant::now();
            let watch = Watch { metered: Some(&metered), ..quiet(&cancel) };
            let error = fetch(get, "", 0, 9_000, &part, &watch).unwrap_err();
            assert_eq!(Reason::of(&*error), Reason::Metered);
            assert_eq!(checks.get(), 2);
            assert!(started.elapsed() >= CHECK_COST_EVERY * 2);
            assert!(started.elapsed() < FOREVER / 10, "{:?}", started.elapsed());
            assert!(size(&part) > 0);
        }
    }

    #[test]
    fn a_download_left_midway_goes_on_when_the_connection_is_free_again() {
        static REQUESTS: std::sync::Mutex<Vec<Option<String>>> = std::sync::Mutex::new(Vec::new());
        let get: Get = |request| {
            let mut requests = REQUESTS.lock().unwrap();
            requests.push(request.range.map(str::to_owned));
            Ok(if requests.len() == 1 {
                Answer { status: 200, whole: Some(3), body: Box::new(Slow { endless: false, sent: false }) }
            } else {
                Answer { status: 206, whole: Some(3), body: Box::new(&b"bc"[..]) }
            })
        };
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        let cancel = AtomicBool::new(false);
        let waits = RefCell::new(Vec::new());
        let report = |transfer: Transfer| waits.borrow_mut().extend(transfer.waiting);
        let watch = Watch { cancel: &cancel, report: &report, metered: Some(&|| true) };
        fetch_patiently(get, "", 0, 3, &part, &watch).unwrap();
        assert_eq!(fs::read(&part).unwrap(), b"abc");
        assert_eq!(*waits.borrow(), [Wait::Free]);
        assert_eq!(*REQUESTS.lock().unwrap(), [None, Some("bytes=1-2".to_owned())]);
    }

    #[test]
    fn waiting_can_be_canceled_at_once() {
        // 15초부터 31초까지 기다리는 도중에 멈춘다.
        let (result, tries, _, ended) = patiently(|_, _| lost(), Some(20));
        assert!(result.is_err());
        assert_eq!(tries.len(), 5);
        assert!(ended <= Duration::from_secs(20) + CHECK_EVERY, "{ended:?}");
    }

    #[test]
    fn a_file_cut_off_by_the_server_is_finished_with_another_request() {
        static REQUESTS: std::sync::Mutex<Vec<Option<String>>> = std::sync::Mutex::new(Vec::new());
        let get: Get = |request| {
            let mut requests = REQUESTS.lock().unwrap();
            requests.push(request.range.map(str::to_owned));
            let (status, body): (_, &[u8]) = if requests.len() == 1 { (200, b"hello ") } else { (206, b"world") };
            Ok(Answer { status, whole: Some(11), body: Box::new(body) })
        };
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        fetch_patiently(get, "", 0, 11, &part, &quiet(&AtomicBool::new(false))).unwrap();
        assert_eq!(fs::read(&part).unwrap(), b"hello world");
        assert_eq!(*REQUESTS.lock().unwrap(), [None, Some("bytes=6-10".to_owned())]);
    }

    #[test]
    fn a_canceled_download_stops() {
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        let (url, server) = serve("200 OK", vec![0; 1000]);
        assert!(fetch(get, &url, 0, 1000, &part, &quiet(&AtomicBool::new(true))).is_err());
        server.join().unwrap();
        assert_eq!(size(&part), 0);
    }
}
