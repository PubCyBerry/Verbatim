//! 음성 키보드의 화면을 담은 View.
//!
//! View 하나가 모든 것을 그리고 모든 손가락을 받는다. 무엇을 어디에 그리고 누르면 무엇을 할지는 [`Scene`]이 정하고, 이 파일은
//! Android와 [`Scene`] 사이에서 값을 옮긴다. 화면 낭독기에는 View 안의 키를 하나씩 따로 있는 것처럼 알려 준다.

use std::time::{SystemTime, UNIX_EPOCH};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JMethodID, JObject, JValue},
    signature::{Primitive, ReturnType},
    sys::{jboolean, jint, jvalue},
};
use verbatim_core::keyboard::scene::{Node, Scene, Shape};

use super::{
    Keyboard, call,
    pen::{Pen, Tools},
    with_keyboard,
};
use crate::platform::android::{describe, load_class, system_service};
use verbatim_engine::error;

/// Android가 만든 View와, 부를 때마다 찾지 않으려고 미리 찾아 둔 메서드.
pub struct View {
    pub view: GlobalRef,
    nodes: GlobalRef,
    tools: Tools,
    event: Event,
    invalidate: JMethodID,
    next_frame: JMethodID,
    drawing_time: JMethodID,
    /// 화면 낭독기가 가리키는 것과 손가락이 닿아 있는 것의 번호.
    focused: Option<i32>,
    hovered: Option<i32>,
    /// 화면 낭독기에 아직 알리지 않은 일.
    told: Vec<Told>,
}

/// 화면 낭독기에 알릴 일.
enum Told {
    /// `AccessibilityEvent`의 종류와 그 일이 일어난 키.
    Key(i32, Node),
    /// 읽을 것이 바뀌었다.
    Content,
}

/// `MotionEvent`의 메서드.
#[derive(Clone, Copy)]
struct Event {
    action: JMethodID,
    flags: JMethodID,
    index: JMethodID,
    count: JMethodID,
    id: JMethodID,
    x: JMethodID,
    y: JMethodID,
    time: JMethodID,
}

const INT: ReturnType = ReturnType::Primitive(Primitive::Int);
const FLOAT: ReturnType = ReturnType::Primitive(Primitive::Float);
const LONG: ReturnType = ReturnType::Primitive(Primitive::Long);
const VOID: ReturnType = ReturnType::Primitive(Primitive::Void);

impl Event {
    fn find(env: &mut JNIEnv) -> JniResult<Self> {
        let mut find = |name: &str, form: &str| env.get_method_id("android/view/MotionEvent", name, form);
        Ok(Self {
            action: find("getActionMasked", "()I")?,
            flags: find("getFlags", "()I")?,
            index: find("getActionIndex", "()I")?,
            count: find("getPointerCount", "()I")?,
            id: find("getPointerId", "(I)I")?,
            x: find("getX", "(I)F")?,
            y: find("getY", "(I)F")?,
            time: find("getEventTime", "()J")?,
        })
    }

    fn int(env: &mut JNIEnv, event: &JObject, method: JMethodID, arguments: &[jvalue]) -> JniResult<i32> {
        // SAFETY: `find`가 찾은, int를 돌려주는 메서드다.
        unsafe { env.call_method_unchecked(event, method, INT, arguments)?.i() }
    }

    fn time(self, env: &mut JNIEnv, event: &JObject) -> JniResult<u64> {
        // SAFETY: getEventTime()은 long을 돌려준다.
        Ok(unsafe { env.call_method_unchecked(event, self.time, LONG, &[])?.j()? } as u64)
    }

    /// `index`번째 손가락의 번호와 자리.
    fn finger(self, env: &mut JNIEnv, event: &JObject, index: i32) -> JniResult<(i32, f32, f32)> {
        let index = [jvalue { i: index }];
        let id = Self::int(env, event, self.id, &index)?;
        // SAFETY: getX(int)와 getY(int)는 float을 돌려준다.
        let mut read = |method| unsafe { env.call_method_unchecked(event, method, FLOAT, &index)?.f() };
        Ok((id, read(self.x)?, read(self.y)?))
    }
}

impl View {
    pub fn new(env: &mut JNIEnv, service: &JObject) -> JniResult<Self> {
        let class = load_class(env, service, "dev.verbatim.demo.KeyboardView")?;
        let view = env.new_object(class, "(Landroid/content/Context;)V", &[service.into()])?;
        let class = load_class(env, service, "dev.verbatim.demo.KeyNodes")?;
        let nodes = env.new_object(class, "()V", &[])?;
        // View.IMPORTANT_FOR_ACCESSIBILITY_YES
        call(env, &view, "setImportantForAccessibility", "(I)V", &[JValue::Int(1)])?;
        let mut find = |name: &str, form: &str| env.get_method_id("android/view/View", name, form);
        Ok(Self {
            invalidate: find("invalidate", "()V")?,
            next_frame: find("postInvalidateOnAnimation", "()V")?,
            drawing_time: find("getDrawingTime", "()J")?,
            view: env.new_global_ref(view)?,
            nodes: env.new_global_ref(nodes)?,
            tools: Tools::new(env)?,
            event: Event::find(env)?,
            focused: None,
            hovered: None,
            told: Vec::new(),
        })
    }

    pub fn invalidate(&self, env: &mut JNIEnv) -> JniResult<()> {
        // SAFETY: invalidate()는 인자와 반환값이 없다.
        unsafe { env.call_method_unchecked(&self.view, self.invalidate, VOID, &[]).map(drop) }
    }

    /// 붙여넣기 버튼에 보여 줄 작은 그림을 정한다.
    pub fn set_picture(&mut self, env: &mut JNIEnv, bitmap: Option<GlobalRef>) -> JniResult<()> {
        self.tools.set_picture(env, bitmap)
    }

    pub fn request_layout(&self, env: &mut JNIEnv) -> JniResult<()> {
        call(env, &self.view, "requestLayout", "()V", &[])
    }

    /// 시스템이 가리는 폭을 다시 받는다. 이미 있는 창에 새로 넣은 View에는 시스템이 스스로 알리지 않는다.
    pub fn request_insets(&self, env: &mut JNIEnv) -> JniResult<()> {
        call(env, &self.view, "requestApplyInsets", "()V", &[])
    }

    /// 화면 낭독기에 읽을 것이 바뀌었음을 알린다.
    pub fn changed(&mut self, scene: &Scene) {
        // 시스템도 초점을 기억하므로, 초점이 있던 키가 없어졌을 때만 지운다.
        if self.focused.is_some() || self.hovered.is_some() {
            let nodes = scene.nodes(super::uptime());
            let here = |id: &i32| nodes.iter().any(|node| node.target.id() == *id);
            (self.focused, self.hovered) = (self.focused.filter(here), self.hovered.filter(here));
        }
        self.told.push(Told::Content);
    }

    /// 화면 낭독기가 `text`를 읽게 한다.
    pub fn announce(&self, env: &mut JNIEnv, text: &str) -> JniResult<()> {
        let text = env.new_string(text)?;
        call(env, &self.view, "announceForAccessibility", "(Ljava/lang/CharSequence;)V", &[(&text).into()])
    }
}

/// 화면 낭독기처럼 화면의 내용을 읽는 서비스가 켜져 있는지 여부.
fn reads_aloud(env: &mut JNIEnv, service: &JObject) -> JniResult<bool> {
    let manager = system_service(env, service, "accessibility")?;
    env.call_method(&manager, "isEnabled", "()Z", &[])?.z()
}

/// 화면의 크기와 배율을 읽는다. 폭과 시스템이 가리는 폭은 배치할 때 정해진다. 함께 돌려주는 값은 어두운 모드인지 여부다.
pub fn read_shape(env: &mut JNIEnv, service: &JObject) -> JniResult<(Shape, bool)> {
    // Configuration.UI_MODE_NIGHT_MASK, UI_MODE_NIGHT_YES
    const NIGHT_MASK: i32 = 0x30;
    const NIGHT: i32 = 0x20;
    let resources = env.call_method(service, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let metrics = env.call_method(&resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
    let form = "()Landroid/content/res/Configuration;";
    let configuration = env.call_method(&resources, "getConfiguration", form, &[])?.l()?;
    let night = env.get_field(&configuration, "uiMode", "I")?.i()? & NIGHT_MASK == NIGHT;
    let shape = Shape {
        width: env.get_field(&metrics, "widthPixels", "I")?.i()? as f32,
        insets: [0.0; 3],
        dp: env.get_field(&metrics, "density", "F")?.f()?,
        font: env.get_field(&configuration, "fontScale", "F")?.f()?,
        screen: env.get_field(&metrics, "heightPixels", "I")?.i()? as f32,
    };
    Ok((shape, night))
}

/// 내비게이션 막대가 키보드의 바탕과 이어지게 한다. 시스템은 버튼이 있는 막대의 뒤에 반투명한 면을 깐다.
pub fn match_bar(env: &mut JNIEnv, service: &JObject, dark: bool) -> JniResult<()> {
    // WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
    const LIGHT: i32 = 16;
    let dialog = env.call_method(service, "getWindow", "()Landroid/app/Dialog;", &[])?.l()?;
    let window = env.call_method(&dialog, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    call(env, &window, "setNavigationBarContrastEnforced", "(Z)V", &[JValue::Bool(0)])?;
    let bars = env.call_method(&window, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[])?.l()?;
    if bars.is_null() {
        return Ok(());
    }
    let looks = [JValue::Int(if dark { 0 } else { LIGHT }), JValue::Int(LIGHT)];
    call(env, &bars, "setSystemBarsAppearance", "(II)V", &looks)
}

/// 모아 둔 일을 화면 낭독기에 알린다.
///
/// 시스템은 알림을 받는 도중에 다시 View에 키의 내용을 묻는다. 키보드를 빌린 채로 알리면 답하지 못해 초점을 잃는다.
pub fn report(env: &mut JNIEnv) {
    let told = super::KEYBOARD.with(|keyboard| {
        let mut keyboard = keyboard.try_borrow_mut().ok()?;
        let keyboard = keyboard.as_mut().filter(|keyboard| !keyboard.view.told.is_empty())?;
        let told = std::mem::take(&mut keyboard.view.told);
        Some((keyboard.view.view.clone(), keyboard.service.clone(), told))
    });
    let Some((view, service, told)) = told else { return };
    let sent = env.with_local_frame(64, |env| {
        if reads_aloud(env, &service)? {
            told.iter().try_for_each(|told| tell(env, &view, &service, told))?;
        }
        Ok(())
    });
    if let Err(e) = sent {
        error!("Verbatim", "keyboard: {}", describe(env, e));
    }
}

fn tell(env: &mut JNIEnv, view: &GlobalRef, service: &GlobalRef, told: &Told) -> JniResult<()> {
    const EVENT: &str = "android/view/accessibility/AccessibilityEvent";
    let (kind, node) = match told {
        // AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED
        Told::Content => return call(env, view, "sendAccessibilityEvent", "(I)V", &[JValue::Int(0x800)]),
        Told::Key(kind, node) => (*kind, node),
    };
    let event = env.call_static_method(EVENT, "obtain", format!("(I)L{EVENT};"), &[JValue::Int(kind)])?.l()?;
    let source = [view.into(), JValue::Int(node.target.id())];
    call(env, &event, "setSource", "(Landroid/view/View;I)V", &source)?;
    describe_node(env, service, &event, node)?;
    let parent = env.call_method(view, "getParent", "()Landroid/view/ViewParent;", &[])?.l()?;
    if parent.is_null() {
        return Ok(());
    }
    let form = format!("(Landroid/view/View;L{EVENT};)Z");
    call(env, &parent, "requestSendAccessibilityEvent", &form, &[view.into(), (&event).into()])
}

/// 움직임을 줄이도록 설정했는지 여부.
pub fn is_still(env: &mut JNIEnv) -> JniResult<bool> {
    Ok(!env.call_static_method("android/animation/ValueAnimator", "areAnimatorsEnabled", "()Z", &[])?.z()?)
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyboardView_onDraw")]
extern "system" fn on_draw(mut env: JNIEnv, _: JObject, canvas: JObject) {
    with_keyboard(&mut env, |keyboard, env| {
        let Keyboard { view, scene, .. } = keyboard;
        // SAFETY: getDrawingTime()은 long을 돌려준다.
        let now = unsafe { env.call_method_unchecked(&view.view, view.drawing_time, LONG, &[])?.j()? } as u64;
        let clock = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let mut pen = Pen::new(env, &canvas, &mut view.tools);
        scene.draw(&mut pen, now, clock);
        pen.finish()?;
        if scene.moves(now) {
            // SAFETY: postInvalidateOnAnimation()은 인자와 반환값이 없다.
            unsafe { env.call_method_unchecked(&view.view, view.next_frame, VOID, &[])? };
        }
        Ok(())
    });
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyboardView_onMeasure")]
extern "system" fn on_measure(mut env: JNIEnv, this: JObject, width: jint, _: jint) {
    // MeasureSpec의 크기 부분.
    const SIZE: i32 = 0x3fff_ffff;
    let width = width & SIZE;
    let mut height = 0;
    with_keyboard(&mut env, |keyboard, _| {
        keyboard.shape.width = width as f32;
        keyboard.scene.resize(keyboard.shape);
        height = keyboard.scene.height() as i32;
        Ok(())
    });
    // 크기를 정하지 않고 돌아가면 시스템이 예외를 낸다.
    let _ = call(&mut env, &this, "setMeasuredDimension", "(II)V", &[JValue::Int(width), JValue::Int(height)]);
}

/// 시스템의 내비게이션 막대와 화면의 파인 곳이 키를 가리지 않게 한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_KeyboardView_onApplyWindowInsets")]
extern "system" fn on_insets<'a>(mut env: JNIEnv<'a>, _: JObject<'a>, insets: JObject<'a>) -> JObject<'a> {
    with_keyboard(&mut env, |keyboard, env| {
        const TYPES: &str = "android/view/WindowInsets$Type";
        let kinds = env.call_static_method(TYPES, "systemBars", "()I", &[])?.i()?
            | env.call_static_method(TYPES, "displayCutout", "()I", &[])?.i()?;
        let form = "(I)Landroid/graphics/Insets;";
        let covered = env.call_method(&insets, "getInsets", form, &[JValue::Int(kinds)])?.l()?;
        let mut side = |name| env.get_field(&covered, name, "I")?.i();
        let sides = [side("left")?, side("right")?, side("bottom")?];
        let sides = sides.map(|side| side as f32);
        if keyboard.shape.insets != sides {
            keyboard.shape.insets = sides;
            keyboard.scene.resize(keyboard.shape);
            keyboard.view.request_layout(env)?;
            // 창을 처음 배치하는 도중에 오면 위의 요청은 View의 크기만 바꾸고 창의 크기는 그대로 둔다. 그러면 창의 아래로 넘친
            // 만큼 키보드가 내려가므로, 배치가 끝난 뒤에 창의 크기도 다시 정하게 한다.
            super::post(0, |env| {
                with_keyboard(env, |keyboard, env| keyboard.view.request_layout(env));
                Ok(())
            });
        }
        Ok(())
    });
    insets
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyboardView_onTouchEvent")]
extern "system" fn on_touch(mut env: JNIEnv, this: JObject, event: JObject) -> jboolean {
    with_keyboard(&mut env, |keyboard, env| {
        // MotionEvent.ACTION_*
        const DOWN: i32 = 0;
        const UP: i32 = 1;
        const MOVE: i32 = 2;
        const CANCEL: i32 = 3;
        const POINTER_DOWN: i32 = 5;
        const POINTER_UP: i32 = 6;
        // MotionEvent.FLAG_CANCELED. 시스템이 손바닥으로 본 손가락에 붙인다.
        const CANCELED: i32 = 0x20;
        let methods = keyboard.view.event;
        let now = methods.time(env, &event)?;
        let action = Event::int(env, &event, methods.action, &[])?;
        match action {
            DOWN | POINTER_DOWN => {
                if action == DOWN {
                    // 시스템은 움직임을 화면의 주사율에 맞춰 모아 보낸다. 모으지 않으면 손가락을 더 빨리 따라간다.
                    call(env, &this, "requestUnbufferedDispatch", "(Landroid/view/MotionEvent;)V", &[(&event).into()])?;
                }
                let index = Event::int(env, &event, methods.index, &[])?;
                let (id, x, y) = methods.finger(env, &event, index)?;
                keyboard.scene.down(id, x, y, now);
            }
            MOVE => {
                for index in 0..Event::int(env, &event, methods.count, &[])? {
                    let (id, x, y) = methods.finger(env, &event, index)?;
                    keyboard.scene.drag(id, x, y, now);
                }
            }
            UP | POINTER_UP => {
                let index = Event::int(env, &event, methods.index, &[])?;
                let (id, x, y) = methods.finger(env, &event, index)?;
                if Event::int(env, &event, methods.flags, &[])? & CANCELED != 0 {
                    keyboard.scene.cancel_finger(id, now);
                } else {
                    keyboard.scene.up(id, x, y, now);
                }
            }
            CANCEL => keyboard.scene.cancel(now),
            _ => {}
        }
        keyboard.follow(env)
    });
    1
}

// 화면 낭독기 --------------------------------------------------------------

/// AccessibilityNodeProvider.HOST_VIEW_ID
const HOST: i32 = -1;

/// AccessibilityEvent.TYPE_*
const CLICKED: i32 = 0x1;
const HOVER_ENTER: i32 = 0x80;
const HOVER_EXIT: i32 = 0x100;
const FOCUSED: i32 = 0x8000;
const UNFOCUSED: i32 = 0x1_0000;

fn find_node(scene: &Scene, id: i32) -> Option<Node> {
    scene.nodes(super::uptime()).into_iter().find(|node| node.target.id() == id)
}

impl Keyboard {
    /// View 안의 키에서 일어난 일을 화면 낭독기에 알리게 한다.
    fn tell(&mut self, kind: i32, id: i32) {
        let node = find_node(&self.scene, id);
        self.view.told.extend(node.map(|node| Told::Key(kind, node)));
    }
}

/// `AccessibilityEvent`와 `AccessibilityNodeInfo`에 함께 있는 것을 적는다.
fn describe_node(env: &mut JNIEnv, service: &JObject, object: &JObject, node: &Node) -> JniResult<()> {
    const TEXT: &str = "(Ljava/lang/CharSequence;)V";
    let package = env.call_method(service, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    call(env, object, "setPackageName", TEXT, &[(&package).into()])?;
    for (method, text) in [("setClassName", "android.widget.Button"), ("setContentDescription", &node.label)] {
        let text = env.new_string(text)?;
        call(env, object, method, TEXT, &[(&text).into()])?;
    }
    Ok(())
}

/// 화면 낭독기를 켜고 손가락으로 화면을 더듬는 중이다. 손가락 아래의 키를 읽게 한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_KeyboardView_dispatchHoverEvent")]
extern "system" fn on_hover(mut env: JNIEnv, _: JObject, event: JObject) -> jboolean {
    with_keyboard(&mut env, |keyboard, env| {
        // MotionEvent.ACTION_HOVER_EXIT
        const EXIT: i32 = 10;
        let methods = keyboard.view.event;
        let action = Event::int(env, &event, methods.action, &[])?;
        let (_, x, y) = methods.finger(env, &event, 0)?;
        let nodes = if action == EXIT { Vec::new() } else { keyboard.scene.nodes(super::uptime()) };
        let next = nodes.iter().find(|node| node.rect.contains(x, y)).map(|node| node.target.id());
        let last = std::mem::replace(&mut keyboard.view.hovered, next);
        if last != next {
            if let Some(id) = next {
                keyboard.tell(HOVER_ENTER, id);
            }
            if let Some(id) = last {
                keyboard.tell(HOVER_EXIT, id);
            }
        }
        Ok(())
    });
    1
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyboardView_getAccessibilityNodeProvider")]
extern "system" fn node_provider<'a>(env: JNIEnv<'a>, _: JObject<'a>) -> JObject<'a> {
    let mut nodes = JObject::null();
    // 시스템이 다른 일을 하는 도중에 물을 수 있으므로 화면을 빌리지 못하면 다음에 답한다.
    let found = super::peek(|keyboard| env.new_local_ref(keyboard.view.nodes.as_obj()));
    if let Some(Ok(found)) = found {
        nodes = found;
    }
    nodes
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyNodes_createAccessibilityNodeInfo")]
extern "system" fn create_node<'a>(mut env: JNIEnv<'a>, _: JObject<'a>, id: jint) -> JObject<'a> {
    let mut made = None;
    with_keyboard(&mut env, |keyboard, env| {
        made = keyboard.node_info(env, id)?.map(|info| env.new_global_ref(info)).transpose()?;
        Ok(())
    });
    let Some(made) = made else { return JObject::null() };
    env.new_local_ref(&made).unwrap_or_default()
}

/// 띄어쓰기에 더한 "한/영 바꾸기"의 번호. 시스템이 쓰는 번호와 겹치지 않게 앱의 자원 번호 모양으로 둔다.
const SWITCH: i32 = 0x7f0f_0001;

impl Keyboard {
    fn node_info<'a>(&self, env: &mut JNIEnv<'a>, id: i32) -> JniResult<Option<JObject<'a>>> {
        const INFO: &str = "android/view/accessibility/AccessibilityNodeInfo";
        // AccessibilityNodeInfo.ACTION_CLICK, ACTION_ACCESSIBILITY_FOCUS, ACTION_CLEAR_ACCESSIBILITY_FOCUS
        const ACTIONS: [i32; 3] = [16, 64, 128];
        let view = &self.view.view;
        let nodes = self.scene.nodes(super::uptime());
        if id == HOST {
            let form = format!("(Landroid/view/View;)L{INFO};");
            let info = env.call_static_method(INFO, "obtain", form, &[view.into()])?.l()?;
            call(env, view, "onInitializeAccessibilityNodeInfo", &format!("(L{INFO};)V"), &[(&info).into()])?;
            for node in nodes {
                let child = [view.into(), JValue::Int(node.target.id())];
                call(env, &info, "addChild", "(Landroid/view/View;I)V", &child)?;
            }
            return Ok(Some(info));
        }
        let Some(node) = nodes.into_iter().find(|node| node.target.id() == id) else { return Ok(None) };
        let form = format!("(Landroid/view/View;I)L{INFO};");
        let info = env.call_static_method(INFO, "obtain", form, &[view.into(), JValue::Int(id)])?.l()?;
        describe_node(env, &self.service, &info, &node)?;
        call(env, &info, "setParent", "(Landroid/view/View;)V", &[view.into()])?;

        let corner = env.new_int_array(2)?;
        call(env, view, "getLocationOnScreen", "([I)V", &[(&corner).into()])?;
        let mut origin = [0; 2];
        env.get_int_array_region(&corner, 0, &mut origin)?;
        let sides = [node.rect.x, node.rect.y, node.rect.x + node.rect.w, node.rect.y + node.rect.h];
        let sides = sides.map(|side| side.round() as i32);
        let [left, top, right, bottom] = sides;
        for (method, [x, y]) in [("setBoundsInParent", [0, 0]), ("setBoundsInScreen", origin)] {
            let sides = [left + x, top + y, right + x, bottom + y].map(JValue::Int);
            let rect = env.new_object("android/graphics/Rect", "(IIII)V", &sides)?;
            call(env, &info, method, "(Landroid/graphics/Rect;)V", &[(&rect).into()])?;
        }
        let focused = self.view.focused == Some(id);
        for (method, on) in [
            ("setEnabled", true),
            ("setVisibleToUser", true),
            ("setClickable", true),
            ("setFocusable", true),
            ("setAccessibilityFocused", focused),
            // 화면 낭독기의 설정에 따라 손을 떼는 것만으로 글자를 넣게 한다.
            ("setTextEntryKey", node.types),
        ] {
            call(env, &info, method, "(Z)V", &[JValue::Bool(on.into())])?;
        }
        for action in ACTIONS {
            call(env, &info, "addAction", "(I)V", &[JValue::Int(action)])?;
        }
        if node.switches {
            const ACTION: &str = "android/view/accessibility/AccessibilityNodeInfo$AccessibilityAction";
            let name = env.new_string("한/영 바꾸기")?;
            let arguments = [JValue::Int(SWITCH), (&name).into()];
            let action = env.new_object(ACTION, "(ILjava/lang/CharSequence;)V", &arguments)?;
            call(env, &info, "addAction", &format!("(L{ACTION};)V"), &[(&action).into()])?;
        }
        Ok(Some(info))
    }

    fn perform(&mut self, env: &mut JNIEnv, id: i32, action: i32) -> JniResult<bool> {
        match action {
            16 => {
                let Some(node) = find_node(&self.scene, id) else { return Ok(false) };
                self.tell(CLICKED, id);
                self.scene.press(node.target, super::uptime());
                self.follow(env)?;
            }
            SWITCH => {
                self.scene.switch_language(super::uptime());
                self.follow(env)?;
            }
            64 if self.view.focused != Some(id) => {
                self.view.focused = Some(id);
                self.tell(FOCUSED, id);
            }
            128 if self.view.focused == Some(id) => {
                self.view.focused = None;
                self.tell(UNFOCUSED, id);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyNodes_performAction")]
extern "system" fn perform_action(mut env: JNIEnv, _: JObject, id: jint, action: jint, _: JObject) -> jboolean {
    let mut done = false;
    with_keyboard(&mut env, |keyboard, env| {
        done = keyboard.perform(env, id, action)?;
        Ok(())
    });
    done.into()
}
