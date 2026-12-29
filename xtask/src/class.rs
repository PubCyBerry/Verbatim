//! Android가 이름으로 찾아 실행하는 클래스.
//!
//! manifest에 적는 구성 요소(activity, 서비스)와 시스템에 넘기는 listener는 JVM 클래스여야 한다. Java나 Kotlin으로 컴파일하지
//! 않고 클래스를 직접 쓴다(dex.rs). 클래스에는 부모 클래스와 인터페이스, 필드, `native` 메서드의 이름만 있고, 메서드의 내용은
//! 앱의 Rust 함수다.

pub struct Class {
    pub name: &'static str,
    pub parent: &'static str,
    pub interfaces: &'static [&'static str],
    /// 생성자의 형식과 그 안에서 부르는 부모 생성자의 형식. 부모의 생성자에는 받은 인자를 앞에서부터 넘긴다. 둘 다 `long`과
    /// `double`은 받지 못한다.
    pub new: (&'static str, &'static str),
    /// Rust가 읽고 쓰는 필드의 이름과 형식.
    pub fields: &'static [(&'static str, &'static str)],
    /// Rust로 작성한 메서드의 이름과 형식.
    pub methods: &'static [(&'static str, &'static str)],
    /// `methods` 가운데 웹 페이지가 부를 수 있는 것.
    pub callable: Option<(&'static str, &'static str)>,
}

impl Class {
    /// 적지 않은 항목의 값.
    pub const PLAIN: Self = Self {
        name: "",
        parent: "java/lang/Object",
        interfaces: &[],
        new: ("()V", "()V"),
        fields: &[],
        methods: &[],
        callable: None,
    };
}

/// 시험판에만 넣는 클래스. 받아쓴 글을 꺼낼 수 있으므로 공개하는 APK에는 넣지 않는다. manifest에 적는 것은 android.rs의 `RECEIVER`다.
pub const TRIAL: [Class; 1] = [Class {
    name: "dev/verbatim/demo/Export",
    parent: "android/content/BroadcastReceiver",
    methods: &[("onReceive", "(Landroid/content/Context;Landroid/content/Intent;)V")],
    ..Class::PLAIN
}];

/// 메서드의 내용은 app/src/platform/android/에 있다. 다른 클래스의 부모는 그 클래스보다 먼저 적는다.
pub const CLASSES: [Class; 23] = [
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
        name: "dev/verbatim/demo/ImagesObserver",
        parent: "android/database/ContentObserver",
        new: ("(Landroid/os/Handler;)V", "(Landroid/os/Handler;)V"),
        methods: &[("onChange", "(ZLandroid/net/Uri;)V")],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/InsetsListener",
        parent: "java/lang/Object",
        interfaces: &["android/view/View$OnApplyWindowInsetsListener"],
        methods: &[(
            "onApplyWindowInsets",
            "(Landroid/view/View;Landroid/view/WindowInsets;)Landroid/view/WindowInsets;",
        )],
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
        ..Class::PLAIN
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
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/ScreenTick",
        interfaces: &["android/view/Choreographer$VsyncCallback", "java/lang/Runnable"],
        methods: &[("onVsync", "(Landroid/view/Choreographer$FrameData;)V"), ("run", "()V")],
        ..Class::PLAIN
    },
    // 아래는 wry와 tauri의 Rust 코드가 이름과 형식으로 찾는 클래스다. 두 crate에 들어 있는 Kotlin 클래스를 대신한다. 앱이 쓰지 않는
    // 기능의 메서드는 없으므로, 그 기능을 쓰면 NoSuchMethodError가 난다. 내용은 activity.rs에 있다.
    Class {
        name: "dev/verbatim/demo/WryActivity",
        parent: "android/app/Activity",
        interfaces: &["android/window/OnBackInvokedCallback"],
        fields: &[("id", "I"), ("webView", "Landroid/webkit/WebView;"), ("lost", "Z")],
        methods: &[
            ("onCreate", "(Landroid/os/Bundle;)V"),
            ("onStart", "()V"),
            ("onResume", "()V"),
            ("onPause", "()V"),
            ("onStop", "()V"),
            ("onDestroy", "()V"),
            ("onSaveInstanceState", "(Landroid/os/Bundle;)V"),
            ("onNewIntent", "(Landroid/content/Intent;)V"),
            ("onActivityResult", "(IILandroid/content/Intent;)V"),
            ("onWindowFocusChanged", "(Z)V"),
            ("onBackInvoked", "()V"),
            ("getId", "()I"),
            ("getVersion", "()Ljava/lang/String;"),
            ("getAppClass", "(Ljava/lang/String;)Ljava/lang/Class;"),
            ("getPluginManager", "()Lapp/tauri/plugin/PluginManager;"),
            ("setWebView", "(Ldev/verbatim/demo/RustWebView;)V"),
        ],
        ..Class::PLAIN
    },
    Class { name: "dev/verbatim/demo/MainActivity", parent: "dev/verbatim/demo/WryActivity", ..Class::PLAIN },
    Class {
        name: "dev/verbatim/demo/RustWebView",
        parent: "android/webkit/WebView",
        new: ("(Landroid/content/Context;[Ljava/lang/String;Ljava/lang/String;)V", "(Landroid/content/Context;)V"),
        fields: &[("url", "Ljava/lang/String;")],
        methods: &[("loadUrlMainThread", "(Ljava/lang/String;)V"), ("evalScript", "(ILjava/lang/String;)V")],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/RustWebViewClient",
        parent: "android/webkit/WebViewClient",
        new: ("(Ldev/verbatim/demo/RustWebView;Landroid/content/Context;)V", "()V"),
        methods: &[
            (
                "shouldInterceptRequest",
                "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Landroid/webkit/WebResourceResponse;",
            ),
            ("onRenderProcessGone", "(Landroid/webkit/WebView;Landroid/webkit/RenderProcessGoneDetail;)Z"),
            ("shouldOverrideUrlLoading", "(Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Z"),
        ],
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/RustWebChromeClient",
        parent: "android/webkit/WebChromeClient",
        new: ("(Ldev/verbatim/demo/WryActivity;Ljava/lang/String;)V", "()V"),
        ..Class::PLAIN
    },
    Class {
        name: "dev/verbatim/demo/Ipc",
        new: ("(Ldev/verbatim/demo/RustWebView;Ldev/verbatim/demo/RustWebViewClient;)V", "()V"),
        methods: &[("postMessage", "(Ljava/lang/String;)V")],
        callable: Some(("postMessage", "(Ljava/lang/String;)V")),
        ..Class::PLAIN
    },
    Class {
        name: "app/tauri/plugin/PluginManager",
        methods: &[
            ("onWebViewCreated", "(Landroid/webkit/WebView;)V"),
            ("load", "(Landroid/webkit/WebView;Ljava/lang/String;Lapp/tauri/plugin/Plugin;Ljava/lang/String;)V"),
        ],
        ..Class::PLAIN
    },
    Class { name: "app/tauri/plugin/Plugin", ..Class::PLAIN },
    Class {
        name: "app/tauri/AppPlugin",
        parent: "app/tauri/plugin/Plugin",
        new: ("(Landroid/app/Activity;)V", "()V"),
        ..Class::PLAIN
    },
    Class {
        name: "app/tauri/PathPlugin",
        parent: "app/tauri/plugin/Plugin",
        new: ("(Landroid/app/Activity;)V", "()V"),
        ..Class::PLAIN
    },
];
