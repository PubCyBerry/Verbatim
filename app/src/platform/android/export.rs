//! adb가 보낸 방송을 받아 기록을 꺼낸다. 화면이 꺼져 있어도 된다.
//!
//! 시험판의 manifest에만 있고, `android.permission.DUMP`로 막아 둔다. 이 권한은 adb와 시스템, 사용자가 adb로 허락한 앱이 갖는다.

use std::thread;

use jni::{JNIEnv, errors::Result as JniResult, objects::JObject};
use verbatim_engine::{error, info};

use super::{APP, App, describe, dirs, to_text, with_env};
use crate::export;

/// 기록이 많으면 읽는 데 몇 초가 걸리고 음성 키보드도 같은 메인 스레드를 쓰므로 다른 스레드에서 한다. `goAsync`가 돌려준 것을 끝낼 때까지는
/// 시스템이 프로세스를 끝내지 않는다.
fn receive(env: &mut JNIEnv, receiver: &JObject, context: &JObject, intent: &JObject) -> JniResult<()> {
    let context = env.call_method(context, "getApplicationContext", "()Landroid/content/Context;", &[])?.l()?;
    let _ = APP.set(App { vm: env.get_java_vm()?, context: env.new_global_ref(context)? });
    let key = env.new_string("export")?;
    let form = "(Ljava/lang/String;)Ljava/lang/String;";
    let what = env.call_method(intent, "getStringExtra", form, &[(&key).into()])?.l()?;
    let what = if what.is_null() { String::new() } else { to_text(env, &what)? };
    let form = "()Landroid/content/BroadcastReceiver$PendingResult;";
    let pending = env.call_method(receiver, "goAsync", form, &[])?.l()?;
    let pending = env.new_global_ref(pending)?;
    thread::spawn(move || {
        let dirs = dirs();
        match export::run(&dirs.files, &dirs.external, &what) {
            Ok(lines) => lines.iter().for_each(|line| info!("Verbatim", "{line}")),
            Err(e) => error!("Verbatim", "EXPORT_FAIL {e}"),
        }
        if let Err(e) = with_env(|env, _| env.call_method(&pending, "finish", "()V", &[])?.v()) {
            error!("Verbatim", "EXPORT_FAIL {e}");
        }
        drop(pending);
        // 음성 키보드 때문에 프로세스가 며칠씩 이어질 수 있다. 그 전에 끝나면 다음에 시작할 때 지운다.
        thread::sleep(export::KEPT);
        export::tidy(&dirs.files, &dirs.external);
    });
    Ok(())
}

#[unsafe(export_name = "Java_dev_verbatim_demo_Export_onReceive")]
extern "system" fn on_receive<'a>(
    mut env: JNIEnv<'a>,
    receiver: JObject<'a>,
    context: JObject<'a>,
    intent: JObject<'a>,
) {
    if let Err(e) = receive(&mut env, &receiver, &context, &intent) {
        error!("Verbatim", "EXPORT_FAIL {}", describe(&mut env, e));
    }
}
