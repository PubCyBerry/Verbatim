//! 시스템의 HTTP 구현(`HttpURLConnection`)으로 파일을 받는다.

use std::io::{self, Read};

use jni::{
    objects::{GlobalRef, JByteArray, JValue},
    sys::jbyte,
};
use verbatim_core::download::{Answer, CONNECT_TIMEOUT, READ_TIMEOUT, Result};

use super::with_env;

/// 한 번에 읽는 크기.
const BUFFER: usize = 1 << 16;

/// `url`을 요청한다. `range`는 `Range` header의 값.
pub fn get(url: &str, range: Option<&str>) -> Result<Answer> {
    let connection = with_env(|env, _| {
        let url = env.new_string(url)?;
        let url = env.new_object("java/net/URL", "(Ljava/lang/String;)V", &[(&url).into()])?;
        let connection = env.call_method(&url, "openConnection", "()Ljava/net/URLConnection;", &[])?.l()?;
        for (method, limit) in [("setConnectTimeout", CONNECT_TIMEOUT), ("setReadTimeout", READ_TIMEOUT)] {
            env.call_method(&connection, method, "(I)V", &[JValue::Int(limit.as_millis() as i32)])?;
        }
        // 적지 않으면 시스템이 gzip을 요청하고 받은 것을 풀어서 준다. 그러면 Range로 이어 받을 수 없다.
        for (name, value) in [("Accept-Encoding", Some("identity")), ("Range", range)] {
            let Some(value) = value else { continue };
            let (name, value) = (env.new_string(name)?, env.new_string(value)?);
            let signature = "(Ljava/lang/String;Ljava/lang/String;)V";
            env.call_method(&connection, "setRequestProperty", signature, &[(&name).into(), (&value).into()])?;
        }
        env.new_global_ref(connection)
    })?;
    let connection = Connection(connection);
    let status = with_env(|env, _| env.call_method(&connection.0, "getResponseCode", "()I", &[])?.i())?;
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
    Ok(Answer { status: status as u16, body })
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
