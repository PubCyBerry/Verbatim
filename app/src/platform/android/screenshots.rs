//! 방금 찍은 화면을 클립보드에 넣고, 클립보드에 있는 그림을 버튼에 작게 보여 준다.
//!
//! 기기의 사진 목록이 바뀔 때와 음성 키보드를 열 때 본다. 음성 키보드를 골라 두면 시스템이 이 프로세스를 켜 두므로 키보드가 닫혀
//! 있어도 알아차린다. 고를 때는 폴더와 시각만 본다. 넣은 그림은 버튼에 작게 보여 주려고만 열고, 메모리에만 둔다. 파일의 이름과 주소는
//! 로그에 남기지 않는다.

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JValue},
};
use verbatim_core::{
    keyboard::Setup,
    say,
    screenshot::{self, Image, RECENT_SECONDS},
};
use verbatim_engine::{error, info};

use super::{Permission, allowed, dirs, keyboard, load_class, system_service, to_text, with_env};
use crate::{CONTROLLER, prefs};

/// 사진 목록은 그림 하나에도 여러 번 바뀐다. 이만큼 모아서 한 번 본다.
const GATHER_MS: u64 = 250;

/// 앞서 본 그림의 번호. 보는 동안 잡고 있어 같은 그림을 두 번 넣지 않는다.
static LAST: Mutex<i64> = Mutex::new(0);

/// 버튼에 보여 줄 작은 그림과, 그 그림이 클립보드에 들어간 시각(epoch ms).
static PICTURE: Mutex<Option<(u64, GlobalRef)>> = Mutex::new(None);

/// 마지막으로 넣은 찍은 화면이 클립보드에 들어간 시각.
static SHOT: AtomicU64 = AtomicU64::new(0);

/// 작은 그림의 크기(픽셀). 세로로 긴 화면에서도 버튼을 채울 만큼이다.
const PICTURE_SIZE: [i32; 2] = [192, 432];

/// 클립보드에 `at`에 들어간 그림의 작은 그림(Bitmap).
pub fn picture(at: u64) -> Option<GlobalRef> {
    PICTURE.lock().unwrap().as_ref().filter(|(known, _)| *known == at).map(|(_, picture)| picture.clone())
}

/// 클립보드에 `at`에 들어간 그림이 여기에서 넣은, 찍은 화면인지 여부.
pub fn is_shot(at: u64) -> bool {
    SHOT.load(Ordering::SeqCst) == at
}

/// 클립보드에 `at`에 들어간 그림을 작게 열고, 되면 키보드에 알린다. 그림을 가진 앱의 답을 기다리므로 다른 스레드에서 하고, 그림마다 한 번만
/// 한다.
pub fn open(at: u64) {
    static OPENED: AtomicU64 = AtomicU64::new(0);
    if OPENED.swap(at, Ordering::SeqCst) == at {
        return;
    }
    thread::spawn(move || {
        let opened = with_env(|env, context| {
            let Some(uri) = keyboard::copied_uri(env, context)? else { return Ok(None) };
            let clipboard = system_service(env, context, "clipboard")?;
            if copied_at(env, &clipboard)? != at { Ok(None) } else { shrink(env, context, &uri).map(Some) }
        });
        match opened {
            // 여는 사이에 다른 그림을 복사했으면 그 그림의 자리를 덮지 않는다.
            Ok(Some(picture)) if OPENED.load(Ordering::SeqCst) == at => {
                *PICTURE.lock().unwrap() = Some((at, picture));
                keyboard::look_again();
            }
            Ok(_) => {}
            // 오류의 글에는 그림의 주소가 있을 수 있어 적지 않는다.
            Err(_) => error!("Verbatim", "clipboard: no small picture"),
        }
    });
}

/// 작은 그림을 버린다. `at`에 들어간 것은 남긴다.
pub fn forget_pictures(at: Option<u64>) {
    PICTURE.lock().unwrap().take_if(|(known, _)| Some(*known) != at);
}

/// 사진 목록이 바뀌면 알게 한다. 프로세스가 끝날 때까지 듣는다. 권한이 없어도 들을 수 있고, 볼 수 있는지는 볼 때마다 확인한다.
pub fn listen(env: &mut JNIEnv, app: &JObject, handler: &JObject) -> JniResult<()> {
    let class = load_class(env, app, "dev.verbatim.demo.ImagesObserver")?;
    let observer = env.new_object(class, "(Landroid/os/Handler;)V", &[handler.into()])?;
    let resolver = env.call_method(app, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
    let images = images(env)?;
    let form = "(Landroid/net/Uri;ZLandroid/database/ContentObserver;)V";
    let arguments = [(&images).into(), JValue::Bool(1), (&observer).into()];
    env.call_method(&resolver, "registerContentObserver", form, &arguments)?.v()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ImagesObserver_onChange")]
extern "system" fn on_change(_: JNIEnv, _: JObject, _: u8, _: JObject) {
    static GATHERING: AtomicBool = AtomicBool::new(false);
    if !GATHERING.swap(true, Ordering::SeqCst) {
        keyboard::post(GATHER_MS, |_| {
            GATHERING.store(false, Ordering::SeqCst);
            look();
            Ok(())
        });
    }
}

/// 방금 찍은 화면이 있으면 클립보드에 넣는다. 다른 앱의 답을 기다리므로 다른 스레드에서 한다.
pub fn look() {
    thread::spawn(|| {
        let mut last = LAST.lock().unwrap();
        if !wanted() {
            return;
        }
        let put = with_env(|env, context| {
            let images = recent(env, context)?;
            let clipboard = system_service(env, context, "clipboard")?;
            let copied = copied_at(env, &clipboard)?;
            let Some(id) = screenshot::choose(&images, *last, now(), copied) else { return Ok(None) };
            put(env, context, &clipboard, id)?;
            Ok(Some(id))
        });
        match put {
            Ok(Some(id)) => {
                *last = id;
                info!("Verbatim", "a screenshot was put on the clipboard");
                // 오류의 글에는 그림의 주소가 있을 수 있어 적지 않는다.
                let shrunk = with_env(|env, context| {
                    let clipboard = system_service(env, context, "clipboard")?;
                    let at = copied_at(env, &clipboard)?;
                    SHOT.store(at, Ordering::SeqCst);
                    let uri = address(env, id)?;
                    Ok((at, shrink(env, context, &uri)?))
                });
                match shrunk {
                    Ok(picture) => *PICTURE.lock().unwrap() = Some(picture),
                    Err(_) => error!("Verbatim", "screenshots: no small picture"),
                }
                keyboard::look_again();
            }
            Ok(None) => {}
            Err(e) => error!("Verbatim", "screenshots: {e}"),
        }
    });
}

/// 지금까지 찍은 것은 넣지 않는다. 이 기능을 켜거나 사진을 볼 수 있게 되었을 때 부른다.
pub fn skip() {
    thread::spawn(|| {
        let mut last = LAST.lock().unwrap();
        match with_env(recent) {
            Ok(images) => *last = (*last).max(screenshot::newest(&images)),
            Err(e) => error!("Verbatim", "screenshots: {e}"),
        }
    });
}

/// 설정이 켜져 있고, 음성 키보드를 골랐고, 사진을 볼 수 있는지 여부.
fn wanted() -> bool {
    // 사진을 찍을 때마다 제어부를 만들면 모델까지 연다.
    let on = match CONTROLLER.get() {
        Some(controller) => controller.view.settings().screenshots,
        None => prefs::saved_settings(&dirs().files).screenshots,
    };
    on && allowed(Permission::Images) && keyboard::setup() == Setup::Chosen
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |past| past.as_secs())
}

/// 기기의 사진 목록의 주소.
fn images<'a>(env: &mut JNIEnv<'a>) -> JniResult<JObject<'a>> {
    let class = "android/provider/MediaStore$Images$Media";
    env.get_static_field(class, "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;")?.l()
}

/// 방금 목록에 들어간 그림.
fn recent(env: &mut JNIEnv, context: &JObject) -> JniResult<Vec<Image>> {
    const COLUMNS: [&str; 4] = ["_id", "relative_path", "date_added", "is_pending"];
    let resolver = env.call_method(context, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
    let columns = env.new_object_array(COLUMNS.len() as i32, "java/lang/String", JObject::null())?;
    for (i, name) in COLUMNS.iter().enumerate() {
        let name = env.new_string(name)?;
        env.set_object_array_element(&columns, i as i32, &name)?;
        env.delete_local_ref(name)?;
    }
    let images = images(env)?;
    let since = env.new_string(format!("date_added >= {}", now().saturating_sub(RECENT_SECONDS)))?;
    let none = JObject::null();
    let form = "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)\
                Landroid/database/Cursor;";
    let arguments = [(&images).into(), (&columns).into(), (&since).into(), (&none).into(), (&none).into()];
    let rows = env.call_method(&resolver, "query", form, &arguments)?.l()?;
    if rows.is_null() {
        return Ok(Vec::new());
    }
    let read = read_rows(env, &rows);
    // 읽다가 난 예외가 남아 있으면 JNI를 부를 수 없다. 그때는 커서를 시스템이 닫게 둔다.
    if read.is_ok() {
        env.call_method(&rows, "close", "()V", &[])?;
    }
    read
}

fn read_rows(env: &mut JNIEnv, rows: &JObject) -> JniResult<Vec<Image>> {
    let mut images = Vec::new();
    while env.call_method(rows, "moveToNext", "()Z", &[])?.z()? {
        let mut long = |column| env.call_method(rows, "getLong", "(I)J", &[JValue::Int(column)])?.j();
        let (id, added, pending) = (long(0)?, long(2)?, long(3)? != 0);
        let folder = env.call_method(rows, "getString", "(I)Ljava/lang/String;", &[JValue::Int(1)])?.l()?;
        let name = if folder.is_null() { String::new() } else { to_text(env, &folder)? };
        env.delete_local_ref(folder)?;
        images.push(Image { id, folder: name, added: added.max(0) as u64, pending });
    }
    Ok(images)
}

/// 클립보드가 마지막으로 바뀐 시각(epoch ms). 비어 있으면 0이다.
fn copied_at(env: &mut JNIEnv, clipboard: &JObject) -> JniResult<u64> {
    let form = "()Landroid/content/ClipDescription;";
    let description = env.call_method(clipboard, "getPrimaryClipDescription", form, &[])?.l()?;
    if description.is_null() {
        return Ok(0);
    }
    Ok(env.call_method(&description, "getTimestamp", "()J", &[])?.j()?.max(0) as u64)
}

/// 그림 `uri`를 작게 연다.
fn shrink(env: &mut JNIEnv, context: &JObject, uri: &JObject) -> JniResult<GlobalRef> {
    let size = env.new_object("android/util/Size", "(II)V", &PICTURE_SIZE.map(JValue::Int))?;
    let resolver = env.call_method(context, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
    let none = JObject::null();
    let form = "(Landroid/net/Uri;Landroid/util/Size;Landroid/os/CancellationSignal;)Landroid/graphics/Bitmap;";
    let arguments = [uri.into(), (&size).into(), (&none).into()];
    let picture = env.call_method(&resolver, "loadThumbnail", form, &arguments)?.l()?;
    env.new_global_ref(picture)
}

fn address<'a>(env: &mut JNIEnv<'a>, id: i64) -> JniResult<JObject<'a>> {
    let images = images(env)?;
    let form = "(Landroid/net/Uri;J)Landroid/net/Uri;";
    let arguments = [(&images).into(), JValue::Long(id)];
    env.call_static_method("android/content/ContentUris", "withAppendedId", form, &arguments)?.l()
}

/// 그림의 주소를 클립보드에 넣는다. 붙여넣는 앱에는 시스템이 이 그림만 읽을 권한을 준다.
fn put(env: &mut JNIEnv, context: &JObject, clipboard: &JObject, id: i64) -> JniResult<()> {
    let uri = address(env, id)?;
    let resolver = env.call_method(context, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
    let label = env.new_string(say::app::screenshot())?;
    let form = "(Landroid/content/ContentResolver;Ljava/lang/CharSequence;Landroid/net/Uri;)Landroid/content/ClipData;";
    let arguments = [(&resolver).into(), (&label).into(), (&uri).into()];
    let clip = env.call_static_method("android/content/ClipData", "newUri", form, &arguments)?.l()?;
    env.call_method(clipboard, "setPrimaryClip", "(Landroid/content/ClipData;)V", &[(&clip).into()])?.v()
}
