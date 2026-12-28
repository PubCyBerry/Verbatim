//! 저장한 소리를 듣는 것. Android의 `MediaPlayer`를 쓴다.
//!
//! listener를 달지 않는다. 달려면 xtask가 만드는 클래스가 더 필요하고, 들은 자리는 어차피 물어보아야 안다. 듣는 동안 [`Player::now`]를 되풀이해
//! 부르는 쪽이 끝난 것, 오류, 이어폰이 빠진 것을 함께 안다.

use std::path::Path;

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JValue},
};
use verbatim_engine::error;

use super::{system_service, with_env};
use crate::platform::Heard;

/// 열어 둔 소리 하나. 버리면 닫힌다. 어느 스레드에서 불러도 되지만 한 번에 한 스레드에서만 부른다.
pub struct Player {
    player: GlobalRef,
    /// 다른 앱이 내던 소리를 멈추게 한 부탁. 듣기를 멈추면 거둔다.
    focus: Option<GlobalRef>,
    /// 듣기 시작했을 때 소리가 나던 장치의 번호.
    route: Option<i32>,
}

const PLAYER: &str = "android/media/MediaPlayer";

impl Player {
    /// 파일을 열어 바로 들을 수 있게 한다. 파일을 읽으므로 UI 스레드에서 부르지 않는다.
    pub fn open(path: &Path) -> Result<Self, String> {
        let player = with_env(|env, _| {
            let player = env.new_object(PLAYER, "()V", &[])?;
            env.new_global_ref(player)
        })?;
        // 여는 도중에 실패해도 닫히게 먼저 감싼다.
        let opened = Self { player, focus: None, route: None };
        with_env(|env, _| {
            let attributes = attributes(env)?;
            let form = "(Landroid/media/AudioAttributes;)V";
            env.call_method(&opened.player, "setAudioAttributes", form, &[(&attributes).into()])?;
            let path = env.new_string(path.to_string_lossy())?;
            env.call_method(&opened.player, "setDataSource", "(Ljava/lang/String;)V", &[(&path).into()])?;
            env.call_method(&opened.player, "prepare", "()V", &[])?.v()
        })?;
        Ok(opened)
    }

    /// 전체 길이(ms).
    pub fn length_ms(&self) -> Result<u64, String> {
        with_env(|env, _| self.number(env, "getDuration")).map(|ms| ms.max(0) as u64)
    }

    /// `at_ms`부터 듣는다. 다른 앱이 소리를 놓아 주지 않으면(통화 중) `false`이고 듣지 않는다.
    pub fn play(&mut self, at_ms: u64) -> Result<bool, String> {
        if !self.take_focus()? {
            return Ok(false);
        }
        with_env(|env, _| {
            // MediaPlayer.SEEK_CLOSEST. 자리를 찾는 동안 start를 부르면 다 찾은 뒤에 시작한다.
            const CLOSEST: i32 = 3;
            let arguments = [JValue::Long(at_ms as i64), JValue::Int(CLOSEST)];
            env.call_method(&self.player, "seekTo", "(JI)V", &arguments)?;
            env.call_method(&self.player, "start", "()V", &[])?.v()
        })?;
        self.route = None;
        Ok(true)
    }

    /// 멈추고 그 자리(ms)를 돌려준다.
    pub fn pause(&mut self) -> Result<u64, String> {
        let at = with_env(|env, _| {
            // 끝까지 들었으면 멈출 것이 없고, 부르면 예외가 난다.
            if env.call_method(&self.player, "isPlaying", "()Z", &[])?.z()? {
                env.call_method(&self.player, "pause", "()V", &[])?;
            }
            self.number(env, "getCurrentPosition")
        });
        self.drop_focus();
        at.map(|ms| ms.max(0) as u64)
    }

    /// 듣는 중에 되풀이해 부른다.
    pub fn now(&mut self) -> Result<Heard, String> {
        let (playing, at, route, called) = with_env(|env, context| {
            let playing = env.call_method(&self.player, "isPlaying", "()Z", &[])?.z()?;
            let at = self.number(env, "getCurrentPosition")?.max(0) as u64;
            // AudioManager.MODE_NORMAL. 전화나 인터넷 통화를 하는 동안에는 다른 값이다.
            const NORMAL: i32 = 0;
            let manager = system_service(env, context, "audio")?;
            let called = env.call_method(&manager, "getMode", "()I", &[])?.i()? != NORMAL;
            Ok((playing, at, self.route(env)?, called))
        })?;
        if !playing {
            return Ok(Heard::Ended);
        }
        // 이어폰을 빼면 듣던 소리가 스피커로 나온다. 녹음에는 남에게 들리면 안 되는 말이 있을 수 있다.
        let moved = self.route.zip(route).is_some_and(|(was, now)| was != now);
        self.route = route.or(self.route);
        Ok(if moved || called { Heard::Interrupted(at) } else { Heard::At(at) })
    }

    fn number(&self, env: &mut JNIEnv, name: &str) -> JniResult<i32> {
        env.call_method(&self.player, name, "()I", &[])?.i()
    }

    /// 소리가 나는 장치의 번호. 아직 소리가 나지 않으면 `None`이다.
    fn route(&self, env: &mut JNIEnv) -> JniResult<Option<i32>> {
        let form = "()Landroid/media/AudioDeviceInfo;";
        let device = env.call_method(&self.player, "getRoutedDevice", form, &[])?.l()?;
        if device.is_null() { Ok(None) } else { env.call_method(&device, "getId", "()I", &[])?.i().map(Some) }
    }

    fn take_focus(&mut self) -> Result<bool, String> {
        if self.focus.is_some() {
            return Ok(true);
        }
        let taken = with_env(|env, context| {
            // AudioManager.AUDIOFOCUS_GAIN_TRANSIENT, AUDIOFOCUS_REQUEST_GRANTED. 다 들으면 멈췄던 음악이 다시 나온다.
            const TRANSIENT: i32 = 2;
            const GRANTED: i32 = 1;
            let builder = "android/media/AudioFocusRequest$Builder";
            let request = env.new_object(builder, "(I)V", &[JValue::Int(TRANSIENT)])?;
            let attributes = attributes(env)?;
            let form = "(Landroid/media/AudioAttributes;)Landroid/media/AudioFocusRequest$Builder;";
            env.call_method(&request, "setAudioAttributes", form, &[(&attributes).into()])?;
            let request = env.call_method(&request, "build", "()Landroid/media/AudioFocusRequest;", &[])?.l()?;
            let manager = system_service(env, context, "audio")?;
            let form = "(Landroid/media/AudioFocusRequest;)I";
            let answer = env.call_method(&manager, "requestAudioFocus", form, &[(&request).into()])?.i()?;
            if answer == GRANTED { env.new_global_ref(request).map(Some) } else { Ok(None) }
        })?;
        self.focus = taken;
        Ok(self.focus.is_some())
    }

    fn drop_focus(&mut self) {
        let Some(request) = self.focus.take() else { return };
        let dropped = with_env(|env, context| {
            let manager = system_service(env, context, "audio")?;
            let form = "(Landroid/media/AudioFocusRequest;)I";
            env.call_method(&manager, "abandonAudioFocusRequest", form, &[(&request).into()]).map(drop)
        });
        if let Err(e) = dropped {
            error!("Verbatim", "player: {e}");
        }
    }
}

/// 말소리를 듣는 것으로 알린다. 크기는 미디어 음량을 따른다.
fn attributes<'a>(env: &mut JNIEnv<'a>) -> JniResult<JObject<'a>> {
    // AudioAttributes.USAGE_MEDIA, CONTENT_TYPE_SPEECH
    const MEDIA: i32 = 1;
    const SPEECH: i32 = 1;
    let builder = env.new_object("android/media/AudioAttributes$Builder", "()V", &[])?;
    let form = "(I)Landroid/media/AudioAttributes$Builder;";
    env.call_method(&builder, "setUsage", form, &[JValue::Int(MEDIA)])?;
    env.call_method(&builder, "setContentType", form, &[JValue::Int(SPEECH)])?;
    env.call_method(&builder, "build", "()Landroid/media/AudioAttributes;", &[])?.l()
}

impl Drop for Player {
    fn drop(&mut self) {
        self.drop_focus();
        if let Err(e) = with_env(|env, _| env.call_method(&self.player, "release", "()V", &[])?.v()) {
            error!("Verbatim", "player: {e}");
        }
    }
}
