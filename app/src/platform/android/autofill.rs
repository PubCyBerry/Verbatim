//! 시스템에서 고른 자동 완성 서비스의 이름을 읽고, 그것을 고르는 설정을 연다. 앱이 직접 바꾸지는 않는다.

use jni::{
    JNIEnv,
    objects::{JObject, JValue},
};
use verbatim_core::say;
use verbatim_engine::info;

use super::{describe, on_ui_thread, system_service, to_text, with_env};

/// 자동 완성 서비스를 고르는 설정. 앞의 것이 없는 기기에서는 다음 것을 연다. 둘째까지는 앱의 이름을 함께 넘겨야 열린다.
///
/// 첫째는 Android 14부터 있고 비밀번호와 자동 완성의 설정 전체를, 둘째는 서비스를 고르는 화면만 연다. 셋째는 설정의 첫 화면이다.
const SCREENS: [(&str, bool); 3] = [
    ("android.settings.CREDENTIAL_PROVIDER", true),
    ("android.settings.REQUEST_SET_AUTOFILL_SERVICE", true),
    ("android.settings.SETTINGS", false),
];

/// 고른 자동 완성 서비스의 이름. 읽을 수 없으면 `None`이다.
pub fn name() -> Option<String> {
    let read = with_env(|env, context| {
        let manager = system_service(env, context, "autofill")?;
        if manager.is_null() {
            return Ok(None);
        }
        let form = "()Landroid/content/ComponentName;";
        let component = env.call_method(&manager, "getAutofillServiceComponentName", form, &[])?.l()?;
        if component.is_null() {
            return Ok(Some(say::settings::autofill_none().to_owned()));
        }
        let packages =
            env.call_method(context, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let form = "(Landroid/content/ComponentName;I)Landroid/content/pm/ServiceInfo;";
        let service =
            env.call_method(&packages, "getServiceInfo", form, &[(&component).into(), JValue::Int(0)])?.l()?;
        let form = "(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;";
        let label = env.call_method(&service, "loadLabel", form, &[(&packages).into()])?.l()?;
        let label = env.call_method(&label, "toString", "()Ljava/lang/String;", &[])?.l()?;
        to_text(env, &label).map(Some)
    });
    read.unwrap_or_default().filter(|name| !name.trim().is_empty())
}

/// 자동 완성 서비스를 고르는 시스템 설정을 연다.
pub fn open() {
    on_ui_thread(|env, activity| {
        for (action, named) in SCREENS {
            match start(env, activity, action, named) {
                Ok(()) => break,
                Err(e) => info!("Verbatim", "{action} did not open: {}", describe(env, e)),
            }
        }
        Ok(())
    });
}

fn start(env: &mut JNIEnv, activity: &JObject, action: &str, named: bool) -> jni::errors::Result<()> {
    let action = env.new_string(action)?;
    let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])?;
    if named {
        let address = env.new_string("package:dev.verbatim.demo")?;
        let form = "(Ljava/lang/String;)Landroid/net/Uri;";
        let address = env.call_static_method("android/net/Uri", "parse", form, &[(&address).into()])?.l()?;
        let form = "(Landroid/net/Uri;)Landroid/content/Intent;";
        env.call_method(&intent, "setData", form, &[(&address).into()])?;
    }
    env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])?.v()
}
