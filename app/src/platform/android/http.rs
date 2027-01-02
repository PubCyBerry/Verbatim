//! 시스템의 HTTP 구현(`HttpURLConnection`)으로 파일을 받는다.

use std::io::{self, Read};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JByteArray, JObject, JValue},
    sys::jbyte,
};
use verbatim_core::download::{
    AGENT, Answer, CONNECT_TIMEOUT, Failure, READ_TIMEOUT, Reason, Request, Result, whole_size,
};
use verbatim_engine::error;

use super::{system_service, to_text, with_env};

/// 한 번에 읽는 크기.
const BUFFER: usize = 1 << 16;

/// 앱이 지금 쓰는 연결.
enum Active<'a> {
    None,
    /// 데이터 요금이 드는 연결. 모바일 데이터와, 사용자나 상대 기기가 그렇게 정한 Wi-Fi다.
    Metered,
    /// `android.net.Network`
    Free(JObject<'a>),
}

fn active<'a>(env: &mut JNIEnv<'a>, context: &JObject) -> JniResult<Active<'a>> {
    // NetworkCapabilities.NET_CAPABILITY_NOT_METERED, NET_CAPABILITY_TEMPORARILY_NOT_METERED
    const FREE: [i32; 2] = [11, 25];
    // NetworkCapabilities.TRANSPORT_VPN과 나머지 TRANSPORT_*
    const VPN: i32 = 4;
    const CARRIERS: [i32; 9] = [0, 1, 2, 3, 5, 6, 8, 9, 10];
    let manager = system_service(env, context, "connectivity")?;
    let network = env.call_method(&manager, "getActiveNetwork", "()Landroid/net/Network;", &[])?.l()?;
    if network.is_null() {
        return Ok(Active::None);
    }
    let signature = "(Landroid/net/Network;)Landroid/net/NetworkCapabilities;";
    let abilities = env.call_method(&manager, "getNetworkCapabilities", signature, &[(&network).into()])?.l()?;
    // 그사이에 끊겼다.
    if abilities.is_null() {
        return Ok(Active::None);
    }
    let mut any = |method, numbers: &[i32]| -> JniResult<bool> {
        for &number in numbers {
            if env.call_method(&abilities, method, "(I)Z", &[JValue::Int(number)])?.z()? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if any("hasCapability", &FREE)? {
        return Ok(Active::Free(network));
    }
    // VPN은 아래에 연결이 없어도 남아 있고, 시스템은 그것을 요금이 드는 연결로 알린다.
    if any("hasTransport", &[VPN])? && !any("hasTransport", &CARRIERS)? {
        return Ok(Active::None);
    }
    Ok(Active::Metered)
}

/// 지금 데이터 요금이 드는 연결을 쓰는지 여부. 연결이 없으면 false.
pub fn is_metered() -> bool {
    with_env(|env, context| Ok(matches!(active(env, context)?, Active::Metered))).unwrap_or_else(|e| {
        error!("Verbatim", "could not read the network state: {e}");
        false
    })
}

pub fn get(request: &Request) -> Result<Answer> {
    let &Request { url, range, free_only } = request;
    let connection = with_env(|env, context| {
        let url = env.new_string(url)?;
        let url = env.new_object("java/net/URL", "(Ljava/lang/String;)V", &[(&url).into()])?;
        let connection = if free_only {
            // 확인한 연결로만 주고받는다. 그 연결이 끊기면 모바일 데이터로 넘어가지 않고 오류가 난다. VPN은 아래의 연결이 바뀌어도 끊기지 않으므로 받는 쪽이 `is_metered`로 다시 확인한다.
            let network = match active(env, context)? {
                Active::None => return Ok(Err(Reason::Network)),
                Active::Metered => return Ok(Err(Reason::Metered)),
                Active::Free(network) => network,
            };
            let signature = "(Ljava/net/URL;)Ljava/net/URLConnection;";
            env.call_method(&network, "openConnection", signature, &[(&url).into()])?.l()?
        } else {
            env.call_method(&url, "openConnection", "()Ljava/net/URLConnection;", &[])?.l()?
        };
        for (method, limit) in [("setConnectTimeout", CONNECT_TIMEOUT), ("setReadTimeout", READ_TIMEOUT)] {
            env.call_method(&connection, method, "(I)V", &[JValue::Int(limit.as_millis() as i32)])?;
        }
        // 적지 않으면 시스템이 gzip을 요청하고 받은 것을 풀어서 준다. 그러면 Range로 이어 받을 수 없다.
        // User-Agent도 적지 않으면 시스템이 기기의 모델과 Android의 버전을 넣어 보낸다.
        for (name, value) in [("User-Agent", Some(AGENT)), ("Accept-Encoding", Some("identity")), ("Range", range)] {
            let Some(value) = value else { continue };
            let (name, value) = (env.new_string(name)?, env.new_string(value)?);
            let signature = "(Ljava/lang/String;Ljava/lang/String;)V";
            env.call_method(&connection, "setRequestProperty", signature, &[(&name).into(), (&value).into()])?;
        }
        env.new_global_ref(connection).map(Ok)
    })?;
    let connection = connection.map_err(|reason| Failure::new(reason, "no connection to use"))?;
    let connection = Connection(connection);
    let status = with_env(|env, _| env.call_method(&connection.0, "getResponseCode", "()I", &[])?.i())?;
    let whole = with_env(|env, _| {
        let mut header = |name: &str| {
            let name = env.new_string(name)?;
            let signature = "(Ljava/lang/String;)Ljava/lang/String;";
            let value = env.call_method(&connection.0, "getHeaderField", signature, &[(&name).into()])?.l()?;
            if value.is_null() { Ok(None) } else { to_text(env, &value).map(Some) }
        };
        let (range, length) = (header("Content-Range")?, header("Content-Length")?);
        Ok(whole_size(status as u16, range.as_deref(), length.as_deref()))
    })?;
    // 요청이 실패했으면 getInputStream은 예외를 낸다.
    let body: Box<dyn Read> = if (200..300).contains(&status) {
        let (stream, buffer) = with_env(|env, _| {
            let stream = env.call_method(&connection.0, "getInputStream", "()Ljava/io/InputStream;", &[])?.l()?;
            let buffer = env.new_byte_array(BUFFER as i32)?;
            Ok((env.new_global_ref(stream)?, env.new_global_ref(buffer)?))
        })?;
        Box::new(Body { stream, buffer, _connection: connection })
    } else {
        Box::new(io::empty())
    };
    Ok(Answer { status: status as u16, whole, body })
}

struct Connection(GlobalRef);

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = with_env(|env, _| env.call_method(&self.0, "disconnect", "()V", &[]).map(drop));
    }
}

struct Body {
    stream: GlobalRef,
    /// 받은 내용이 거치는 Java 배열.
    buffer: GlobalRef,
    _connection: Connection,
}

impl Read for Body {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let len = output.len().min(BUFFER);
        if len == 0 {
            return Ok(0);
        }
        let read = with_env(|env, _| {
            let buffer: &JByteArray = self.buffer.as_obj().into();
            let arguments = [buffer.into(), JValue::Int(0), JValue::Int(len as i32)];
            // 끝까지 읽었으면 -1.
            let read = env.call_method(&self.stream, "read", "([BII)I", &arguments)?.i()?.max(0) as usize;
            // SAFETY: u8과 i8은 크기와 정렬이 같고, 모든 bit 값이 두 형식에서 유효하다.
            let bytes = unsafe { &mut *(&raw mut output[..read] as *mut [jbyte]) };
            env.get_byte_array_region(buffer, 0, bytes)?;
            Ok(read)
        });
        read.map_err(io::Error::other)
    }
}
