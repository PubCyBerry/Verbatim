//! Android가 이름으로 찾아 실행하는 클래스.
//!
//! manifest에 적는 구성 요소(서비스 등)와 시스템에 넘기는 listener는 JVM 클래스여야 한다. Java나 Kotlin으로 컴파일하지 않고
//! 클래스 파일을 직접 쓴다. 클래스 파일에는 부모 클래스와 인터페이스, `native` 메서드의 이름만 있고, 메서드의 내용은 앱의 Rust
//! 함수다.

use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

use anyhow::Result;
use zip::{ZipWriter, write::SimpleFileOptions};

struct Class {
    name: &'static str,
    parent: &'static str,
    interfaces: &'static [&'static str],
    /// Rust로 작성한 메서드의 이름과 형식.
    methods: &'static [(&'static str, &'static str)],
}

/// 메서드의 내용은 app/src/platform/android/에 있다.
const CLASSES: [Class; 4] = [
    Class {
        name: "dev/verbatim/demo/WorkService",
        parent: "android/app/Service",
        interfaces: &[],
        methods: &[
            ("onBind", "(Landroid/content/Intent;)Landroid/os/IBinder;"),
            ("onStartCommand", "(Landroid/content/Intent;II)I"),
            ("onTimeout", "(II)V"),
            ("onDestroy", "()V"),
        ],
    },
    Class {
        name: "dev/verbatim/demo/VoiceKeyboard",
        parent: "android/inputmethodservice/InputMethodService",
        interfaces: &[],
        methods: &[
            ("onCreateInputView", "()Landroid/view/View;"),
            ("onEvaluateFullscreenMode", "()Z"),
            ("onStartInputView", "(Landroid/view/inputmethod/EditorInfo;Z)V"),
            ("onFinishInputView", "(Z)V"),
            ("onDestroy", "()V"),
        ],
    },
    Class {
        name: "dev/verbatim/demo/KeyListener",
        parent: "java/lang/Object",
        interfaces: &[
            "android/view/View$OnClickListener",
            "android/view/View$OnTouchListener",
            "android/os/Handler$Callback",
        ],
        methods: &[
            ("onClick", "(Landroid/view/View;)V"),
            ("onTouch", "(Landroid/view/View;Landroid/view/MotionEvent;)Z"),
            ("handleMessage", "(Landroid/os/Message;)Z"),
        ],
    },
    Class {
        name: "dev/verbatim/demo/InsetsListener",
        parent: "java/lang/Object",
        interfaces: &["android/view/View$OnApplyWindowInsetsListener"],
        methods: &[(
            "onApplyWindowInsets",
            "(Landroid/view/View;Landroid/view/WindowInsets;)Landroid/view/WindowInsets;",
        )],
    },
];

/// 앱의 네이티브 라이브러리. 클래스가 처음 쓰일 때 연다.
const LIBRARY: &str = "verbatim";

/// 모든 클래스를 JAR 파일로 만든다.
pub fn jar(path: &Path) -> Result<()> {
    fs::create_dir_all(path.parent().expect("the file is in a folder"))?;
    let mut jar = ZipWriter::new(File::create(path)?);
    for class in &CLASSES {
        jar.start_file(format!("{}.class", class.name), SimpleFileOptions::default())?;
        jar.write_all(&class.file())?;
    }
    jar.finish()?;
    Ok(())
}

impl Class {
    /// JVM 명세 4장의 ClassFile 구조.
    fn file(&self) -> Vec<u8> {
        const PUBLIC: u16 = 0x0001;
        const STATIC: u16 = 0x0008;
        const SUPER: u16 = 0x0020;
        const NATIVE: u16 = 0x0100;

        let mut pool = Pool::default();
        let (this, parent) = (pool.class(self.name), pool.class(self.parent));
        let interfaces: Vec<u16> = self.interfaces.iter().map(|name| pool.class(name)).collect();

        // static { System.loadLibrary("verbatim"); }
        let library = pool.string(LIBRARY).to_be_bytes();
        let load = pool.method("java/lang/System", "loadLibrary", "(Ljava/lang/String;)V").to_be_bytes();
        let mut methods =
            pool.code(STATIC, "<clinit>", &[LDC_W, library[0], library[1], INVOKESTATIC, load[0], load[1]]);
        // 인자를 받지 않고 부모의 생성자만 부르는 생성자.
        let init = pool.method(self.parent, "<init>", "()V").to_be_bytes();
        methods.extend(pool.code(PUBLIC, "<init>", &[ALOAD_0, INVOKESPECIAL, init[0], init[1]]));
        for (name, form) in self.methods {
            methods.extend(words(&[PUBLIC | NATIVE, pool.text(name), pool.text(form), 0]));
        }

        const JAVA_8: u16 = 52;
        let mut file = 0xcafe_babe_u32.to_be_bytes().to_vec();
        file.extend(words(&[0, JAVA_8, pool.0.len() as u16 + 1]));
        file.extend(pool.0.concat());
        file.extend(words(&[PUBLIC | SUPER, this, parent, interfaces.len() as u16]));
        file.extend(words(&interfaces));
        // 필드는 없다.
        file.extend(words(&[0, self.methods.len() as u16 + 2]));
        file.extend(methods);
        file.extend(words(&[0]));
        file
    }
}

const LDC_W: u8 = 0x13;
const ALOAD_0: u8 = 0x2a;
const RETURN: u8 = 0xb1;
const INVOKESPECIAL: u8 = 0xb7;
const INVOKESTATIC: u8 = 0xb8;

/// 클래스 파일 안에서 번호로 가리키는 이름과 값. 번호는 1부터 시작한다.
#[derive(Default)]
struct Pool(Vec<Vec<u8>>);

impl Pool {
    fn add(&mut self, tag: u8, content: &[u8]) -> u16 {
        let entry = [&[tag], content].concat();
        let known = self.0.iter().position(|e| *e == entry);
        let index = known.unwrap_or_else(|| {
            self.0.push(entry);
            self.0.len() - 1
        });
        index as u16 + 1
    }

    fn text(&mut self, text: &str) -> u16 {
        self.add(1, &[&words(&[text.len() as u16]), text.as_bytes()].concat())
    }

    fn class(&mut self, name: &str) -> u16 {
        let name = self.text(name);
        self.add(7, &words(&[name]))
    }

    fn string(&mut self, value: &str) -> u16 {
        let value = self.text(value);
        self.add(8, &words(&[value]))
    }

    fn method(&mut self, class: &str, name: &str, form: &str) -> u16 {
        let (class, name, form) = (self.class(class), self.text(name), self.text(form));
        let signature = self.add(12, &words(&[name, form]));
        self.add(10, &words(&[class, signature]))
    }

    /// 인자와 반환값이 없는 메서드. stack과 지역 변수를 하나까지 쓸 수 있다.
    fn code(&mut self, access: u16, name: &str, body: &[u8]) -> Vec<u8> {
        let mut method = words(&[access, self.text(name), self.text("()V"), 1, self.text("Code")]);
        let length = body.len() as u32 + 1;
        // 코드 말고도 stack과 지역 변수의 크기(4바이트), 코드의 길이(4), 예외 표와 속성의 수(4)가 들어간다.
        method.extend((length + 12).to_be_bytes());
        method.extend(words(&[1, 1]));
        method.extend(length.to_be_bytes());
        method.extend(body);
        method.push(RETURN);
        method.extend(words(&[0, 0]));
        method
    }
}

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_be_bytes()).collect()
}
