//! 파일 내려받기. 앱은 모델을, xtask는 빌드에 쓰는 파일을 받는다.

use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use crate::state::Transfer;

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// 받지 못한 까닭. 사용자가 할 수 있는 일이 다른 것끼리 나눈다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Network,
    Space,
    Server,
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

    /// 사용자에게 보여 줄 글.
    pub fn text(self) -> &'static str {
        match self {
            Self::Network => "인터넷 연결이 끊겨 받기를 멈췄습니다",
            Self::Space => "저장 공간이 부족해 받기를 멈췄습니다",
            Self::Server => "서버에 문제가 있어 받지 못했습니다",
            Self::Damaged => "받은 파일이 손상되어 지웠습니다",
            Self::Other => "파일을 받지 못했습니다",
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
    pub body: Box<dyn Read>,
}

/// `url`을 요청한다. 두 번째 인자는 `Range` header의 값.
pub type Get = fn(&str, Option<&str>) -> Result<Answer>;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// 진행 상황을 알리는 간격.
const REPORT_EVERY: Duration = Duration::from_millis(500);

/// 내려받는 동안 진행 상황을 받고 도중에 멈추는 쪽.
pub struct Watch<'a> {
    pub cancel: &'a AtomicBool,
    pub report: &'a dyn Fn(Transfer),
}

impl Watch<'_> {
    /// 멈추라고 했으면 오류를 돌려준다.
    pub fn keep_going(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) { Err(io::Error::other("canceled")) } else { Ok(()) }
    }

    /// 다 받은 파일을 검증하기 시작했음을 알린다.
    pub fn verifying(&self, total_bytes: u64) {
        (self.report)(Transfer { done_bytes: total_bytes, total_bytes, bytes_per_sec: 0, verifying: true });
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
        let Answer { status, body } = get(url, range.as_deref()).map_err(|e| Failure::new(Reason::Network, e))?;
        match status {
            206 => {}
            200 if whole_file => done = 0,
            200 => return Err(Failure::new(Reason::Server, "the server ignores ranges").into()),
            code => return Err(Failure::new(Reason::Server, format!("HTTP {code}")).into()),
        }
        receive(body, done, total, part, watch)?;
    }
    match size(part) {
        size if size == total => Ok(()),
        // 서버가 답을 끝까지 보내기 전에 연결이 끊겼다.
        size => Err(Failure::new(Reason::Network, format!("received {size} / {total} bytes")).into()),
    }
}

/// Android에서는 앱이 시스템의 HTTP 구현을 쓴다. TLS 구현을 앱에 넣지 않아도 된다.
#[cfg(not(target_os = "android"))]
pub fn get(url: &str, range: Option<&str>) -> Result<Answer> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_per_read(Some(READ_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent.get(url);
    if let Some(range) = range {
        request = request.header("Range", range);
    }
    let response = request.call()?;
    Ok(Answer { status: response.status().as_u16(), body: Box::new(response.into_body().into_reader()) })
}

/// `input`을 `part`의 `done`번째 바이트부터 적는다.
fn receive(mut input: impl Read, mut done: u64, total: u64, part: &Path, watch: &Watch) -> Result<()> {
    let mut file = File::options().create(true).write(true).truncate(false).open(part)?;
    file.set_len(done)?;
    file.seek(SeekFrom::Start(done))?;
    let report = |done_bytes, bytes_per_sec| {
        (watch.report)(Transfer { done_bytes, total_bytes: total, bytes_per_sec, verifying: false });
    };
    report(done, 0);
    let mut buffer = vec![0; 1 << 16];
    let (mut since, mut received) = (Instant::now(), 0);
    loop {
        watch.keep_going()?;
        let n = input.read(&mut buffer).map_err(|e| Failure::new(Reason::Network, e))?;
        if n == 0 {
            return Ok(());
        }
        file.write_all(&buffer[..n])?;
        done += n as u64;
        received += n as u64;
        let elapsed = since.elapsed();
        if elapsed >= REPORT_EVERY {
            report(done, (received as f64 / elapsed.as_secs_f64()) as u64);
            (since, received) = (Instant::now(), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        io::{BufRead, BufReader},
        net::TcpListener,
        thread::{self, JoinHandle},
    };

    use tempfile::tempdir;

    use super::*;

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
        Watch { cancel, report: &|_| {} }
    }

    #[test]
    fn an_interrupted_file_is_continued() {
        let dir = tempdir().unwrap();
        let part = dir.path().join("file.part");
        fs::write(&part, b"hello ").unwrap();
        let (url, server) = serve("206 Partial Content", b"world".to_vec());
        let reports = RefCell::new(Vec::new());
        let report = |t: Transfer| reports.borrow_mut().push(t.done_bytes);
        fetch(get, &url, 0, 11, &part, &Watch { cancel: &AtomicBool::new(false), report: &report }).unwrap();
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
        let (url, server) = serve("200 OK", b"abc".to_vec());
        let error = fetch(get, &url, 0, 9, &part, &quiet(&AtomicBool::new(false))).unwrap_err().to_string();
        server.join().unwrap();
        assert!(error.contains("3 / 9"), "{error}");
        assert_eq!(size(&part), 3);
    }

    #[test]
    fn a_failure_tells_the_user_why() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("java.net.SocketException"))
            }
        }
        let offline: Get = |_, _| Err("java.net.UnknownHostException".into());
        let broken: Get = |_, _| Ok(Answer { status: 200, body: Box::new(Broken) });
        let missing: Get = |_, _| Ok(Answer { status: 404, body: Box::new(io::empty()) });
        let short: Get = |_, _| Ok(Answer { status: 200, body: Box::new(&b"abc"[..]) });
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
