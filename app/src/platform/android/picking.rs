//! 시스템의 파일 고르기를 열고, 고른 파일이나 다른 앱이 공유한 파일을 읽을 수 있게 연다.
//!
//! 파일의 이름과 경로는 로그에 적지 않는다. 문서를 내주는 앱의 예외에는 경로가 들어 있을 수 있으므로, 여기에서 난 오류는 예외의 종류만 적는다.

use std::{
    fs::{self, File},
    os::fd::{FromRawFd, OwnedFd},
    thread,
};

use jni::{
    JNIEnv,
    errors::{Error, Result as JniResult},
    objects::{GlobalRef, JObject, JString, JValue},
    sys::jint,
};
use verbatim_engine::error;

use super::{SHARE, app, call_parent, on_ui_thread, opened_as, screen, to_text};
use crate::controller;

/// 파일 고르기의 답을 가리는 번호. 권한을 묻는 일은 0을 쓴다.
const PICK: i32 = 1;

/// 고를 수 있는 형식. ogg를 `audio/ogg`가 아니라 이 이름으로 알리는 앱이 있다.
const KINDS: [&str; 2] = ["audio/*", "application/ogg"];

/// 공유한 것에서 파일의 주소를 읽지 못했을 때의 알림.
const UNOPENED: &str = "공유한 파일을 열 수 없습니다";

/// 다른 앱이 내준 파일.
pub struct Picked {
    pub file: File,
    /// 화면에 보일 이름. 다른 앱이 정한 글이므로 경로나 로그에 쓰지 않는다.
    pub name: Option<String>,
    /// 다른 앱이 알려 준 크기. 틀릴 수 있다.
    pub bytes: Option<u64>,
    descriptor: Descriptor,
}

impl Picked {
    /// 끝까지 읽은 뒤에 부른다. 보내던 앱이 도중에 그만두었으면 `false`다. 그때도 파일은 끝까지 읽힌 것처럼 보인다.
    pub fn is_whole(&self) -> bool {
        quietly("check", |env| {
            let descriptor = &self.descriptor.0;
            if env.call_method(descriptor, "canDetectErrors", "()Z", &[])?.z()? {
                env.call_method(descriptor, "checkError", "()V", &[])?;
            }
            Ok(())
        })
        .is_some()
    }
}

/// `ParcelFileDescriptor`. 닫으면 보내던 앱이 더 보내지 않는다.
struct Descriptor(GlobalRef);

impl Drop for Descriptor {
    fn drop(&mut self) {
        quietly("close", |env| env.call_method(&self.0, "close", "()V", &[])?.v());
    }
}

/// 파일 고르기를 연다. 고르면 [`Controller::import`](crate::controller::Controller::import)로 온다. 고르는 동안 프로세스가 끝나도 새
/// activity가 답을 받으므로 답을 기다린다는 것을 기억하지 않는다.
pub fn pick_file() {
    on_ui_thread(|env, activity| {
        if let Err(e) = open(env, activity) {
            error!("Verbatim", "file picker: {}", kind(env, e));
            controller().view.notice("파일을 고르는 화면을 열 수 없습니다");
        }
        Ok(())
    });
}

fn open(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    const INTENT: &str = "android/content/Intent";
    let text = |text: &str| env.new_string(text);
    let action = text("android.intent.action.OPEN_DOCUMENT")?;
    let category = text("android.intent.category.OPENABLE")?;
    let (every, extra) = (text("*/*")?, text("android.intent.extra.MIME_TYPES")?);
    let kinds = env.new_object_array(KINDS.len() as i32, "java/lang/String", JObject::null())?;
    for (i, kind) in (0..).zip(KINDS) {
        let kind = env.new_string(kind)?;
        env.set_object_array_element(&kinds, i, kind)?;
    }
    let intent = env.new_object(INTENT, "(Ljava/lang/String;)V", &[(&action).into()])?;
    let form = format!("(Ljava/lang/String;)L{INTENT};");
    env.call_method(&intent, "addCategory", &form, &[(&category).into()])?;
    env.call_method(&intent, "setType", &form, &[(&every).into()])?;
    let form = format!("(Ljava/lang/String;[Ljava/lang/String;)L{INTENT};");
    env.call_method(&intent, "putExtra", form, &[(&extra).into(), (&kinds).into()])?;
    let arguments = [(&intent).into(), JValue::Int(PICK)];
    env.call_method(activity, "startActivityForResult", "(Landroid/content/Intent;I)V", &arguments)?.v()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onActivityResult")]
extern "system" fn on_activity_result(mut env: JNIEnv, activity: JObject, request: jint, result: jint, data: JObject) {
    let arguments = [JValue::Int(request), JValue::Int(result), (&data).into()];
    let form = "(IILandroid/content/Intent;)V";
    let done = call_parent(&mut env, &activity, "android/app/Activity", "onActivityResult", form, &arguments);
    // Activity.RESULT_OK
    const OK: i32 = -1;
    let chosen = match done {
        Ok(_) if request == PICK && result == OK && !data.is_null() => address(&mut env, &data),
        done => done.map(|_| None),
    };
    match chosen {
        // 클라우드에 있는 파일은 여는 데 오래 걸린다.
        Ok(Some(address)) => drop(thread::spawn(move || receive(&address))),
        Ok(None) => {}
        Err(e) => error!("Verbatim", "file picker: {}", kind(&mut env, e)),
    }
}

/// 다른 앱이 음성 파일을 공유해 앱을 열었으면 그 파일을 받아쓴다.
///
/// 주소를 읽을 권한은 받은 activity가 없어지면 함께 없어지므로 바로 연다.
pub fn share(env: &mut JNIEnv, intent: &JObject) {
    if intent.is_null() {
        return;
    }
    match shared(env, intent) {
        Ok(None) => {}
        Ok(Some(Shared::Sound(address))) => drop(thread::spawn(move || {
            screen::wait_until_drawn();
            receive(&address);
        })),
        Ok(Some(Shared::Refused(why))) => refuse(why),
        Err(e) => {
            error!("Verbatim", "shared file: {}", kind(env, e));
            refuse(UNOPENED);
        }
    }
}

/// 공유한 것을 받지 않는 까닭을 화면에 알린다.
fn refuse(why: &'static str) {
    thread::spawn(move || {
        screen::wait_until_drawn();
        controller().view.notice_on_screen(why);
    });
}

/// 다른 앱이 공유한 것.
enum Shared {
    Sound(GlobalRef),
    /// 받지 않는 까닭.
    Refused(&'static str),
}

fn shared(env: &mut JNIEnv, intent: &JObject) -> JniResult<Option<Shared>> {
    if !opened_as(env, intent, SHARE)? {
        return Ok(None);
    }
    let action = env.call_method(intent, "getAction", "()Ljava/lang/String;", &[])?.l()?;
    let action = if action.is_null() { String::new() } else { to_text(env, &action)? };
    if action == "android.intent.action.SEND_MULTIPLE" {
        return Ok(Some(Shared::Refused("음성 파일은 한 번에 하나만 받아쓸 수 있습니다")));
    }
    if action != "android.intent.action.SEND" {
        return Ok(None);
    }
    let name = env.new_string("android.intent.extra.STREAM")?;
    // 형을 함께 넘기는 메서드는 Android 13에서 예외를 낼 수 있어, 받은 뒤에 형을 본다.
    let form = "(Ljava/lang/String;)Landroid/os/Parcelable;";
    let uri = env.call_method(intent, "getParcelableExtra", form, &[(&name).into()])?.l()?;
    let is_address = !uri.is_null() && env.is_instance_of(&uri, "android/net/Uri")?;
    let address = if is_address { document(env, &uri)? } else { None };
    Ok(Some(address.map_or(Shared::Refused(UNOPENED), Shared::Sound)))
}

/// 고른 파일의 주소.
fn address(env: &mut JNIEnv, data: &JObject) -> JniResult<Option<GlobalRef>> {
    let uri = env.call_method(data, "getData", "()Landroid/net/Uri;", &[])?.l()?;
    if uri.is_null() { Ok(None) } else { document(env, &uri) }
}

/// 다른 앱이 준 주소 가운데 읽어도 되는 것. `file` 주소는 이 앱의 내부 파일을 가리킬 수 있어 받지 않는다.
fn document(env: &mut JNIEnv, uri: &JObject) -> JniResult<Option<GlobalRef>> {
    let scheme = env.call_method(uri, "getScheme", "()Ljava/lang/String;", &[])?.l()?;
    if scheme.is_null() || to_text(env, &scheme)? != "content" {
        error!("Verbatim", "file picker: the address is not a document");
        return Ok(None);
    }
    env.new_global_ref(uri).map(Some)
}

fn receive(address: &GlobalRef) {
    // 여는 동안에도 가져오는 중으로 보이고, 앱을 떠나도 이어 가게 먼저 알린다.
    let controller = controller();
    let ticket = controller.expect_import();
    controller.import(ticket, quietly("open", |env| read(env, address)).flatten());
}

fn read(env: &mut JNIEnv, address: &GlobalRef) -> JniResult<Option<Picked>> {
    let form = "()Landroid/content/ContentResolver;";
    let resolver = env.call_method(&app().context, "getContentResolver", form, &[])?.l()?;
    let (name, bytes) = describe_file(env, &resolver, address).unwrap_or_else(|e| {
        // 이름을 몰라도 받아쓸 수 있다.
        error!("Verbatim", "file picker: name: {}", kind(env, e));
        (None, None)
    });
    let mode = env.new_string("r")?;
    let form = "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;";
    let arguments = [address.as_obj().into(), (&mode).into()];
    let descriptor = env.call_method(&resolver, "openFileDescriptor", form, &arguments)?.l()?;
    if descriptor.is_null() {
        return Ok(None);
    }
    let descriptor = Descriptor(env.new_global_ref(descriptor)?);
    let fd = env.call_method(&descriptor.0, "getFd", "()I", &[])?.i()?;
    // SAFETY: 열려 있는 fd를 복사해 그 복사본만 갖는다. 원래 것은 descriptor가 닫는다.
    let fd = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    if fd < 0 {
        error!("Verbatim", "file picker: {}", std::io::Error::last_os_error());
        return Ok(None);
    }
    // SAFETY: 위에서 새로 얻은 fd이고 다른 곳에서 닫지 않는다.
    let file = File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    // 어떤 주소로 왔든 이 앱의 내부 파일이면 받지 않는다. 기록과 설정이 들어 있다.
    let place = fs::read_link(format!("/proc/self/fd/{fd}"));
    let inside = controller().dirs.files.parent().and_then(|folder| folder.canonicalize().ok());
    if place.is_ok_and(|place| inside.is_some_and(|inside| place.starts_with(inside))) {
        error!("Verbatim", "file picker: the file belongs to this app");
        return Ok(None);
    }
    Ok(Some(Picked { file, name, bytes, descriptor }))
}

/// 문서를 내주는 앱이 알려 준 이름과 크기.
fn describe_file(
    env: &mut JNIEnv,
    resolver: &JObject,
    address: &GlobalRef,
) -> JniResult<(Option<String>, Option<u64>)> {
    // OpenableColumns.DISPLAY_NAME, SIZE
    const COLUMNS: [&str; 2] = ["_display_name", "_size"];
    let columns = env.new_object_array(COLUMNS.len() as i32, "java/lang/String", JObject::null())?;
    for (i, column) in (0..).zip(COLUMNS) {
        let column = env.new_string(column)?;
        env.set_object_array_element(&columns, i, column)?;
    }
    let none = JObject::null();
    let form = "(Landroid/net/Uri;[Ljava/lang/String;Landroid/os/Bundle;Landroid/os/CancellationSignal;)Landroid/database/Cursor;";
    let arguments = [address.as_obj().into(), (&columns).into(), (&none).into(), (&none).into()];
    let cursor = env.call_method(resolver, "query", form, &arguments)?.l()?;
    if cursor.is_null() {
        return Ok((None, None));
    }
    let read = (|| {
        if !env.call_method(&cursor, "moveToFirst", "()Z", &[])?.z()? {
            return Ok((None, None));
        }
        // 부탁한 차례대로 주지 않거나 빼고 주는 앱이 있다.
        let place = |env: &mut JNIEnv, name: &str| -> JniResult<Option<i32>> {
            let name = env.new_string(name)?;
            let at = env.call_method(&cursor, "getColumnIndex", "(Ljava/lang/String;)I", &[(&name).into()])?.i()?;
            let empty = at < 0 || env.call_method(&cursor, "isNull", "(I)Z", &[JValue::Int(at)])?.z()?;
            Ok((!empty).then_some(at))
        };
        let (name, size) = (place(env, COLUMNS[0])?, place(env, COLUMNS[1])?);
        let name = match name {
            Some(at) => {
                let name = env.call_method(&cursor, "getString", "(I)Ljava/lang/String;", &[JValue::Int(at)])?.l()?;
                Some(env.get_string(&JString::from(name))?.into())
            }
            None => None,
        };
        let size = match size {
            Some(at) => u64::try_from(env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(at)])?.j()?).ok(),
            None => None,
        };
        Ok((name, size))
    })();
    // 예외가 나 있으면 지운 뒤에야 닫을 수 있다.
    let failed = env.exception_occurred().ok().filter(|exception| !exception.is_null());
    env.exception_clear()?;
    env.call_method(&cursor, "close", "()V", &[])?;
    if let Some(exception) = failed {
        env.throw(exception)?;
    }
    read
}

/// 지금 스레드에서 실행한다. 오류가 나면 종류만 적고 `None`을 돌려준다.
fn quietly<T>(what: &str, run: impl FnOnce(&mut JNIEnv) -> JniResult<T>) -> Option<T> {
    let mut env = match app().vm.attach_current_thread_permanently() {
        Ok(env) => env,
        Err(e) => {
            error!("Verbatim", "file picker: {what}: {e}");
            return None;
        }
    };
    let result = env.with_local_frame(32, |env| run(env));
    result.map_err(|e| error!("Verbatim", "file picker: {what}: {}", kind(&mut env, e))).ok()
}

/// 오류의 종류. 예외가 났으면 그 클래스의 이름이고, 예외의 글은 읽지 않는다. 예외를 지운다.
fn kind(env: &mut JNIEnv, error: Error) -> String {
    let exception = env.exception_occurred();
    let _ = env.exception_clear();
    let Some(exception) = exception.ok().filter(|exception| !exception.is_null()) else { return error.to_string() };
    let name = env.get_object_class(&exception).and_then(|class| {
        let name = env.call_method(&class, "getName", "()Ljava/lang/String;", &[])?.l()?;
        to_text(env, &name)
    });
    name.unwrap_or_else(|_| {
        let _ = env.exception_clear();
        error.to_string()
    })
}
