//! 시스템의 공유 창을 열고, 고른 앱에 복사본을 내준다.
//!
//! 복사본은 `Sent`라는 provider로만 내준다. manifest에서 다른 앱이 스스로 열지 못하게 막아 두었으므로, 공유할 때 읽기를 허락한 주소만 열린다.
//! 이름과 글은 로그에 적지 않는다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{JObject, JObjectArray, JString, JValue},
    sys::{jboolean, jint, jobject},
};
use verbatim_engine::error;

use super::{FILES_DIR, SHARE, describe, on_ui_thread, to_text};
use crate::{
    platform::Outgoing,
    sent::{self, Sent},
};

const INTENT: &str = "android/content/Intent";
const URI: &str = "android/net/Uri";

/// 공유 창을 연다.
pub fn send(outgoing: Outgoing) {
    on_ui_thread(move |env, activity| {
        let intent = intent(env, activity, &outgoing)?;
        let form = format!("(L{INTENT};Ljava/lang/CharSequence;)L{INTENT};");
        let none = JObject::null();
        let chooser =
            env.call_static_method(INTENT, "createChooser", form, &[(&intent).into(), (&none).into()])?.l()?;
        exclude_this_app(env, activity, &chooser)?;
        env.call_method(activity, "startActivity", format!("(L{INTENT};)V"), &[(&chooser).into()])?.v()
    });
}

fn intent<'a>(env: &mut JNIEnv<'a>, activity: &JObject, outgoing: &Outgoing) -> JniResult<JObject<'a>> {
    const READ: i32 = 1; // Intent.FLAG_GRANT_READ_URI_PERMISSION
    let action = env.new_string("android.intent.action.SEND")?;
    let intent = env.new_object(INTENT, "(Ljava/lang/String;)V", &[(&action).into()])?;
    let kind = match outgoing {
        Outgoing::Text(text) => {
            let (extra, text) = (env.new_string("android.intent.extra.TEXT")?, env.new_string(text)?);
            let form = format!("(Ljava/lang/String;Ljava/lang/String;)L{INTENT};");
            env.call_method(&intent, "putExtra", form, &[(&extra).into(), (&text).into()])?;
            "text/plain"
        }
        Outgoing::File(file) => {
            let uri = address(env, activity, file)?;
            let extra = env.new_string("android.intent.extra.STREAM")?;
            let form = format!("(Ljava/lang/String;Landroid/os/Parcelable;)L{INTENT};");
            env.call_method(&intent, "putExtra", form, &[(&extra).into(), (&uri).into()])?;
            // 공유 창과 고른 앱이 읽을 수 있으려면 허락할 주소가 ClipData에도 있어야 한다.
            let none = JObject::null();
            let form = format!("(Ljava/lang/CharSequence;L{URI};)Landroid/content/ClipData;");
            let arguments = [(&none).into(), (&uri).into()];
            let clip = env.call_static_method("android/content/ClipData", "newRawUri", form, &arguments)?.l()?;
            env.call_method(&intent, "setClipData", "(Landroid/content/ClipData;)V", &[(&clip).into()])?;
            env.call_method(&intent, "addFlags", format!("(I)L{INTENT};"), &[JValue::Int(READ)])?;
            sent::kind(file.name.as_ref())
        }
    };
    let kind = env.new_string(kind)?;
    env.call_method(&intent, "setType", format!("(Ljava/lang/String;)L{INTENT};"), &[(&kind).into()])?;
    Ok(intent)
}

/// `content://<앱의 패키지>.sent/<token>/<name>`. 이름은 주소의 끝을 파일의 이름으로 쓰는 앱을 위한 것이고, 여는 쪽에서는 읽지 않는다.
fn address<'a>(env: &mut JNIEnv<'a>, activity: &JObject, file: &Sent) -> JniResult<JObject<'a>> {
    let package = env.call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    let authority = to_text(env, &package)? + ".sent";
    let builder = env.new_object("android/net/Uri$Builder", "()V", &[])?;
    let form = "(Ljava/lang/String;)Landroid/net/Uri$Builder;";
    let parts =
        [("scheme", "content"), ("authority", &*authority), ("appendPath", &*file.token), ("appendPath", &file.name)];
    for (method, value) in parts {
        let value = env.new_string(value)?;
        env.call_method(&builder, method, form, &[(&value).into()])?;
    }
    env.call_method(&builder, "build", format!("()L{URI};"), &[])?.l()
}

/// 녹음을 보낼 때 이 앱의 "음성 파일 받아쓰기"가 공유 창에 나오지 않게 한다.
fn exclude_this_app(env: &mut JNIEnv, activity: &JObject, chooser: &JObject) -> JniResult<()> {
    const COMPONENT: &str = "android/content/ComponentName";
    let class = env.new_string(SHARE)?;
    let form = "(Landroid/content/Context;Ljava/lang/String;)V";
    let own = env.new_object(COMPONENT, form, &[activity.into(), (&class).into()])?;
    let list = env.new_object_array(1, COMPONENT, &own)?;
    let extra = env.new_string("android.intent.extra.EXCLUDE_COMPONENTS")?;
    let form = format!("(Ljava/lang/String;[Landroid/os/Parcelable;)L{INTENT};");
    env.call_method(chooser, "putExtra", form, &[(&extra).into(), (&list).into()]).map(drop)
}

/// `uri`가 가리키는 복사본. 앱의 화면이 없이 이것만 불릴 수 있으므로 폴더를 provider의 context에서 얻는다.
fn copy_at(env: &mut JNIEnv, provider: &JObject, uri: &JObject) -> JniResult<Option<std::path::PathBuf>> {
    let segments = env.call_method(uri, "getPathSegments", "()Ljava/util/List;", &[])?.l()?;
    if env.call_method(&segments, "size", "()I", &[])?.i()? != 2 {
        return Ok(None);
    }
    let token = env.call_method(&segments, "get", "(I)Ljava/lang/Object;", &[JValue::Int(0)])?.l()?;
    let token = to_text(env, &token)?;
    let context = env.call_method(provider, "getContext", "()Landroid/content/Context;", &[])?.l()?;
    let none = JObject::null();
    let external = env.call_method(&context, "getExternalFilesDir", FILES_DIR, &[(&none).into()])?.l()?;
    if external.is_null() {
        // 공유 저장소가 아직 연결되지 않았다.
        return Ok(None);
    }
    Ok(sent::find(to_text(env, &external)?.as_ref(), &token))
}

/// `result`가 오류이면 로그에 종류만 남기고 예외를 지운다.
fn check<T: Default>(env: &mut JNIEnv, what: &str, result: JniResult<T>) -> T {
    result.unwrap_or_else(|e| {
        error!("Verbatim", "sent: {what}: {}", describe(env, e));
        T::default()
    })
}

#[unsafe(export_name = "Java_dev_verbatim_demo_Sent_onCreate")]
extern "system" fn on_create(_: JNIEnv, _: JObject) -> jboolean {
    1
}

#[unsafe(export_name = "Java_dev_verbatim_demo_Sent_getType")]
extern "system" fn get_type(mut env: JNIEnv, provider: JObject, uri: JObject) -> jobject {
    let kind = copy_at(&mut env, &provider, &uri).and_then(|path| match path {
        Some(path) => env.new_string(sent::kind(&path)).map(|kind| kind.into_raw()),
        None => Ok(std::ptr::null_mut()),
    });
    kind.unwrap_or_else(|e| {
        check::<()>(&mut env, "type", Err(e));
        std::ptr::null_mut()
    })
}

/// 받는 앱에 이름과 크기를 알린다.
#[unsafe(export_name = "Java_dev_verbatim_demo_Sent_query")]
extern "system" fn query(
    mut env: JNIEnv,
    provider: JObject,
    uri: JObject,
    projection: JObjectArray,
    _: JString,
    _: JObjectArray,
    _: JString,
) -> jobject {
    let cursor = describe_copy(&mut env, &provider, &uri, &projection);
    cursor.unwrap_or_else(|e| {
        check::<()>(&mut env, "query", Err(e));
        std::ptr::null_mut()
    })
}

fn describe_copy(env: &mut JNIEnv, provider: &JObject, uri: &JObject, wanted: &JObjectArray) -> JniResult<jobject> {
    // OpenableColumns.DISPLAY_NAME, SIZE
    const NAME: &str = "_display_name";
    const SIZE: &str = "_size";
    let Some(path) = copy_at(env, provider, uri)? else { return Ok(std::ptr::null_mut()) };
    let columns = if wanted.is_null() {
        vec![NAME.to_owned(), SIZE.to_owned()]
    } else {
        let mut columns = Vec::new();
        for i in 0..env.get_array_length(wanted)? {
            let column = env.get_object_array_element(wanted, i)?;
            columns.push(to_text(env, &column)?);
        }
        columns
    };
    let none = JObject::null();
    let names = env.new_object_array(columns.len() as i32, "java/lang/String", &none)?;
    let row = env.new_object_array(columns.len() as i32, "java/lang/Object", &none)?;
    for (i, column) in (0..).zip(&columns) {
        let name = env.new_string(column)?;
        env.set_object_array_element(&names, i, name)?;
        let value: JObject = match column.as_str() {
            NAME => env.new_string(path.file_name().unwrap_or_default().to_string_lossy())?.into(),
            SIZE => {
                let bytes = path.metadata().map_or(0, |file| file.len());
                let form = "(J)Ljava/lang/Long;";
                env.call_static_method("java/lang/Long", "valueOf", form, &[JValue::Long(bytes as i64)])?.l()?
            }
            // 모르는 열은 비워 둔다.
            _ => continue,
        };
        env.set_object_array_element(&row, i, value)?;
    }
    let cursor = env.new_object("android/database/MatrixCursor", "([Ljava/lang/String;)V", &[(&names).into()])?;
    env.call_method(&cursor, "addRow", "([Ljava/lang/Object;)V", &[(&row).into()])?;
    Ok(cursor.into_raw())
}

/// 복사본을 읽기 전용으로 연다. 쓰려고 하거나 없는 주소이면 `FileNotFoundException`을 던진다.
#[unsafe(export_name = "Java_dev_verbatim_demo_Sent_openFile")]
extern "system" fn open_file(mut env: JNIEnv, provider: JObject, uri: JObject, mode: JString) -> jobject {
    let opened = open_copy(&mut env, &provider, &uri, &mode);
    let opened = check(&mut env, "open", opened);
    opened.unwrap_or_else(|| {
        let _ = env.throw_new("java/io/FileNotFoundException", "");
        std::ptr::null_mut()
    })
}

fn open_copy(env: &mut JNIEnv, provider: &JObject, uri: &JObject, mode: &JString) -> JniResult<Option<jobject>> {
    const READ_ONLY: i32 = 0x1000_0000; // ParcelFileDescriptor.MODE_READ_ONLY
    if to_text(env, mode)? != "r" {
        return Ok(None);
    }
    let Some(path) = copy_at(env, provider, uri)? else { return Ok(None) };
    let path = env.new_string(path.to_string_lossy())?;
    let file = env.new_object("java/io/File", "(Ljava/lang/String;)V", &[(&path).into()])?;
    let form = "(Ljava/io/File;I)Landroid/os/ParcelFileDescriptor;";
    let arguments = [(&file).into(), JValue::Int(READ_ONLY)];
    let opened = env.call_static_method("android/os/ParcelFileDescriptor", "open", form, &arguments)?.l()?;
    Ok(Some(opened.into_raw()))
}

// 내주기만 하므로 바꾸는 요청은 모두 받지 않는다.

#[unsafe(export_name = "Java_dev_verbatim_demo_Sent_insert")]
extern "system" fn insert(_: JNIEnv, _: JObject, _: JObject, _: JObject) -> jobject {
    std::ptr::null_mut()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_Sent_delete")]
extern "system" fn delete(_: JNIEnv, _: JObject, _: JObject, _: JString, _: JObjectArray) -> jint {
    0
}

#[unsafe(export_name = "Java_dev_verbatim_demo_Sent_update")]
extern "system" fn update(_: JNIEnv, _: JObject, _: JObject, _: JObject, _: JString, _: JObjectArray) -> jint {
    0
}
