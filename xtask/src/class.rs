//! Android가 이름으로 찾아 실행하는 클래스.
//!
//! manifest에 적는 구성 요소(activity, 서비스)와 시스템에 넘기는 listener는 JVM 클래스여야 한다. Java나 Kotlin으로 컴파일하지
//! 않고 클래스를 직접 쓴다(dex.rs). 클래스에는 부모 클래스와 인터페이스, `native` 메서드의 이름만 있고, 메서드의 내용은
//! 앱의 Rust 함수다.

pub struct Class {
    pub name: &'static str,
    pub parent: &'static str,
    pub interfaces: &'static [&'static str],
    /// 생성자의 형식과 그 안에서 부르는 부모 생성자의 형식. 부모의 생성자에는 받은 인자를 앞에서부터 넘긴다. 둘 다 `long`과
    /// `double`은 받지 못한다.
    pub new: (&'static str, &'static str),
    /// Rust로 작성한 메서드의 이름과 형식.
    pub methods: &'static [(&'static str, &'static str)],
}

impl Class {
    /// 적지 않은 항목의 값.
    pub const PLAIN: Self =
        Self { name: "", parent: "java/lang/Object", interfaces: &[], new: ("()V", "()V"), methods: &[] };
}

/// 시험판에만 넣는 클래스. 받아쓴 글을 꺼낼 수 있으므로 공개하는 APK에는 넣지 않는다. manifest에 적는 것은 android.rs의 `RECEIVER`다.
pub const TRIAL: [Class; 1] = [Class {
    name: "dev/verbatim/demo/Export",
    parent: "android/content/BroadcastReceiver",
    methods: &[("onReceive", "(Landroid/content/Context;Landroid/content/Intent;)V")],
    ..Class::PLAIN
}];

/// 메서드의 내용은 app/src/platform/android/에 있다. 다른 클래스의 부모는 그 클래스보다 먼저 적는다.
pub const CLASSES: [Class; 16] = [
    Class {
        name: "dev/verbatim/demo/WorkService",
        parent: "android/app/Service",
        methods: &[
            ("onBind", "(Landroid/content/Intent;)Landroid/os/IBinder;"),
            ("onStartCommand", "(Landroid/content/Intent;II)I"),
            ("onTimeout", "(II)V"),
            ("onDestroy", "()V"),
        ],
        ..Class::PLAIN
    },
    // 둘의 메서드는 update.rs에 있다.
    Class {
        name: "dev/verbatim/demo/Updated",
        parent: "android/content/BroadcastReceiver",
        methods: &[("onReceive", "(Landroid/content/Context;Landroid/content/Intent;)V")],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/UpdateJob",
        parent: "android/app/job/JobService",
        methods: &[
            ("onStartJob", "(Landroid/app/job/JobParameters;)Z"),
            ("onStopJob", "(Landroid/app/job/JobParameters;)Z"),
        ],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/Sent",
        parent: "android/content/ContentProvider",
        methods: &[
            ("onCreate", "()Z"),
            ("getType", "(Landroid/net/Uri;)Ljava/lang/String;"),
            (
                "query",
                "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
            ),
            ("openFile", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;"),
            ("insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;"),
            ("delete", "(Landroid/net/Uri;Ljava/lang/String;[Ljava/lang/String;)I"),
            ("update", "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I"),
        ],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/VoiceKeyboard",
        parent: "android/inputmethodservice/InputMethodService",
        interfaces: &["android/window/OnBackInvokedCallback"],
        methods: &[
            ("onCreate", "()V"),
            ("onCreateInputView", "()Landroid/view/View;"),
            ("onEvaluateFullscreenMode", "()Z"),
            ("onConfigureWindow", "(Landroid/view/Window;ZZ)V"),
            ("requestHideSelf", "(I)V"),
            ("onBackInvoked", "()V"),
            ("onComputeInsets", "(Landroid/inputmethodservice/InputMethodService$Insets;)V"),
            ("onStartInput", "(Landroid/view/inputmethod/EditorInfo;Z)V"),
            ("onStartInputView", "(Landroid/view/inputmethod/EditorInfo;Z)V"),
            ("onUpdateSelection", "(IIIIII)V"),
            ("onUpdateCursorAnchorInfo", "(Landroid/view/inputmethod/CursorAnchorInfo;)V"),
            (
                "onCreateInlineSuggestionsRequest",
                "(Landroid/os/Bundle;)Landroid/view/inputmethod/InlineSuggestionsRequest;",
            ),
            ("onInlineSuggestionsResponse", "(Landroid/view/inputmethod/InlineSuggestionsResponse;)Z"),
            ("onFinishInputView", "(Z)V"),
            ("onFinishInput", "()V"),
            ("onDestroy", "()V"),
        ],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/KeyboardView",
        parent: "android/view/View",
        new: ("(Landroid/content/Context;)V", "(Landroid/content/Context;)V"),
        methods: &[
            ("onDraw", "(Landroid/graphics/Canvas;)V"),
            ("onMeasure", "(II)V"),
            ("onApplyWindowInsets", "(Landroid/view/WindowInsets;)Landroid/view/WindowInsets;"),
            ("onTouchEvent", "(Landroid/view/MotionEvent;)Z"),
            ("dispatchHoverEvent", "(Landroid/view/MotionEvent;)Z"),
            ("getAccessibilityNodeProvider", "()Landroid/view/accessibility/AccessibilityNodeProvider;"),
        ],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/KeyNodes",
        parent: "android/view/accessibility/AccessibilityNodeProvider",
        methods: &[
            ("createAccessibilityNodeInfo", "(I)Landroid/view/accessibility/AccessibilityNodeInfo;"),
            ("performAction", "(IILandroid/os/Bundle;)Z"),
        ],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/KeyTasks",
        interfaces: &["android/os/Handler$Callback", "android/content/ClipboardManager$OnPrimaryClipChangedListener"],
        methods: &[("handleMessage", "(Landroid/os/Message;)Z"), ("onPrimaryClipChanged", "()V")],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/InlineReady",
        interfaces: &["java/util/function/Consumer"],
        methods: &[("accept", "(Ljava/lang/Object;)V")],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/ImagesObserver",
        parent: "android/database/ContentObserver",
        new: ("(Landroid/os/Handler;)V", "(Landroid/os/Handler;)V"),
        methods: &[("onChange", "(ZLandroid/net/Uri;)V")],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/ScreenView",
        parent: "android/view/View",
        new: ("(Landroid/content/Context;)V", "(Landroid/content/Context;)V"),
        methods: &[
            ("onDraw", "(Landroid/graphics/Canvas;)V"),
            ("onSizeChanged", "(IIII)V"),
            ("onConfigurationChanged", "(Landroid/content/res/Configuration;)V"),
            ("onApplyWindowInsets", "(Landroid/view/WindowInsets;)Landroid/view/WindowInsets;"),
            ("onTouchEvent", "(Landroid/view/MotionEvent;)Z"),
            ("dispatchHoverEvent", "(Landroid/view/MotionEvent;)Z"),
            ("getAccessibilityNodeProvider", "()Landroid/view/accessibility/AccessibilityNodeProvider;"),
        ],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/ScreenNodes",
        parent: "android/view/accessibility/AccessibilityNodeProvider",
        interfaces: &["android/view/accessibility/AccessibilityManager$AccessibilityStateChangeListener"],
        methods: &[
            ("onAccessibilityStateChanged", "(Z)V"),
            ("createAccessibilityNodeInfo", "(I)Landroid/view/accessibility/AccessibilityNodeInfo;"),
            ("performAction", "(IILandroid/os/Bundle;)Z"),
        ],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/FieldText",
        parent: "android/widget/EditText",
        interfaces: &["android/widget/TextView$OnEditorActionListener"],
        new: ("(Landroid/content/Context;)V", "(Landroid/content/Context;)V"),
        methods: &[
            ("onTextChanged", "(Ljava/lang/CharSequence;III)V"),
            ("onEditorAction", "(Landroid/widget/TextView;ILandroid/view/KeyEvent;)Z"),
        ],
    },
    Class {
        name: "dev/verbatim/demo/CoverText",
        parent: "android/widget/TextView",
        interfaces: &["android/view/ActionMode$Callback", "android/view/View$OnTouchListener"],
        new: ("(Landroid/content/Context;)V", "(Landroid/content/Context;)V"),
        methods: &[
            ("onTextContextMenuItem", "(I)Z"),
            ("onCreateActionMode", "(Landroid/view/ActionMode;Landroid/view/Menu;)Z"),
            ("onPrepareActionMode", "(Landroid/view/ActionMode;Landroid/view/Menu;)Z"),
            ("onActionItemClicked", "(Landroid/view/ActionMode;Landroid/view/MenuItem;)Z"),
            ("onDestroyActionMode", "(Landroid/view/ActionMode;)V"),
            ("onSelectionChanged", "(II)V"),
            ("onTouch", "(Landroid/view/View;Landroid/view/MotionEvent;)Z"),
            ("dispatchTouchEvent", "(Landroid/view/MotionEvent;)Z"),
            ("dispatchHoverEvent", "(Landroid/view/MotionEvent;)Z"),
        ],
    },
    Class {
        name: "dev/verbatim/demo/ScreenTick",
        interfaces: &["android/view/Choreographer$VsyncCallback", "java/lang/Runnable"],
        methods: &[("onVsync", "(Landroid/view/Choreographer$FrameData;)V"), ("run", "()V")],
        ..Class::PLAIN
    },
    // 메서드의 내용은 activity.rs에 있고, onActivityResult만 picking.rs에 있다.
    Class {
        name: "dev/verbatim/demo/MainActivity",
        parent: "android/app/Activity",
        interfaces: &["android/window/OnBackInvokedCallback"],
        methods: &[
            ("onCreate", "(Landroid/os/Bundle;)V"),
            ("onStart", "()V"),
            ("onResume", "()V"),
            ("onStop", "()V"),
            ("onDestroy", "()V"),
            ("onNewIntent", "(Landroid/content/Intent;)V"),
            ("onActivityResult", "(IILandroid/content/Intent;)V"),
            ("onWindowFocusChanged", "(Z)V"),
            ("onBackInvoked", "()V"),
            ("onBackPressed", "()V"),
        ],
        ..Class::PLAIN
    },
];

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::*;

    /// Android 14까지는 예전 방식만 온다. 하나만 받으면 거기에서 앱 밖으로 나간다.
    #[test]
    fn an_activity_hears_both_ways_to_go_back() {
        for class in CLASSES.iter().filter(|class| class.parent == "android/app/Activity") {
            let hears = |name: &str| class.methods.iter().any(|(method, _)| *method == name);
            assert_eq!(hears("onBackInvoked"), hears("onBackPressed"), "{}", class.name);
        }
    }

    /// 새 방식의 뒤로 가기는 Android 15부터만 켠다. 13에서 켜면 키보드를 바꾼 뒤 앱의 뒤로 가기가 듣지 않는다.
    #[test]
    fn the_new_way_back_starts_with_android_15() {
        let manifest = include_str!("../../app/android/AndroidManifest.xml");
        assert!(manifest.contains(r#"android:enableOnBackInvokedCallback="@bool/back""#));
        let [old, new] = [
            include_str!("../../app/android/res/values/back.xml"),
            include_str!("../../app/android/res/values-v35/back.xml"),
        ];
        assert!(old.contains(r#"<bool name="back">false</bool>"#) && new.contains(r#"<bool name="back">true</bool>"#));
    }

    /// Java가 부르는 메서드가 Rust에 없으면 부르는 순간에 앱이 끝난다.
    #[test]
    fn every_method_java_calls_is_written_in_rust() {
        fn read(folder: &Path, code: &mut String) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => read(&path, code),
                    false => code.push_str(&fs::read_to_string(&path).unwrap()),
                }
            }
        }
        let mut code = String::new();
        read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/src/platform/android"), &mut code);
        for class in &CLASSES {
            for (method, _) in class.methods {
                let name = format!("\"Java_{}_{method}\"", class.name.replace('/', "_"));
                assert!(code.contains(&name), "{name}");
            }
        }
    }
}
