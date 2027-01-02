//! 음성 키보드의 화면을 담은 View.
//!
//! View 하나가 모든 것을 그리고 모든 손가락을 받는다. 무엇을 어디에 그리고 누르면 무엇을 할지는 [`Scene`]이 정하고, 이 파일은
//! Android와 [`Scene`] 사이에서 값을 옮긴다. 화면 낭독기에는 View 안의 키를 하나씩 따로 있는 것처럼 알려 준다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JMethodID, JObject, JValue},
    signature::{Primitive, ReturnType},
    sys::{jboolean, jint, jvalue},
};
use verbatim_core::{
    keyboard::scene::{SWITCH, Scene, Shape},
    paint::Rect,
};

use super::{
    Keyboard, call,
    pen::{Pen, Tools},
    with_keyboard,
};
use crate::platform::android::{
    describe, is_dark, load_class,
    reader::{self, Entry, Focus},
    system_service,
};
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
    focus: Focus,
    /// 시스템에 마지막으로 알린, 고리를 띄운 동안 손가락을 받는 자리.
    footprint: Option<[Rect; 3]>,
    /// 내비게이션 막대의 모습을 앱에 맡겼는지 여부.
    yields_bar: bool,
    /// 화면 낭독기에 알리는 글과, 이때까지 항목으로 둔다는 시각.
    said: Option<(String, u64)>,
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
        // 고리를 띄운 채 키보드를 새로 만들면 창에는 앞의 상태가 남아 있다.
        let window = window(env, service)?;
        draw_bar(env, &window, true)?;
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
            focus: Focus::default(),
            footprint: None,
            yields_bar: false,
            said: None,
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

    /// 고리를 띄우거나 내려 앱이 쓸 수 있는 자리가 바뀌었으면 시스템이 [`tell_insets`]로 다시 묻게 한다.
    pub fn follow_ring(&mut self, scene: &Scene) {
        // 끄는 동안의 손가락은 처음 닿은 View가 끝까지 받는다.
        if scene.is_carried() {
            return;
        }
        let footprint = scene.footprint(super::uptime());
        if self.footprint != footprint || scene.is_misfit() {
            self.footprint = footprint;
            // 그리는 도중에는 배치를 바꿀 수 없다.
            super::post(0, |env| {
                with_keyboard(env, |keyboard, env| {
                    keyboard.view.request_layout(env)?;
                    keyboard.view.yield_bar(env, &keyboard.service)?;
                    let claimed = keyboard.scene.claimed(super::uptime());
                    let claimed = claimed.map(|ring| ring.shifted(0.0, keyboard.scene.headroom()));
                    keyboard.view.claim_edge(env, claimed)?;
                    keyboard.catch_back(env)?;
                    keyboard.watch_caret(env)
                });
                Ok(())
            });
        }
    }

    /// 고리를 띄운 동안 내비게이션 막대의 버튼을 앱이 정한 색으로 둔다. 그때 막대의 뒤에 보이는 것은 키보드가 아니라 앱이므로, 키보드의 색을 쓰면 어두운
    /// 앱에서 버튼이 보이지 않는다. 시스템은 막대의 바탕까지 그린다고 알린 키보드의 색만 쓴다. [`shows_app_behind_bar`]일 때만 한다.
    fn yield_bar(&mut self, env: &mut JNIEnv, service: &JObject) -> JniResult<()> {
        let yields = self.is_raised() && shows_app_behind_bar(env, service)?;
        if std::mem::replace(&mut self.yields_bar, yields) == yields {
            return Ok(());
        }
        let window = window(env, service)?;
        draw_bar(env, &window, !yields)
    }

    /// `area`의 옆면에서 시작한 손짓을 시스템이 뒤로 가기로 가져가지 않게 한다. `None`이면 모두 뒤로 가기로 둔다.
    fn claim_edge(&self, env: &mut JNIEnv, area: Option<Rect>) -> JniResult<()> {
        let areas = env.new_object("java/util/ArrayList", "()V", &[])?;
        if let Some(Rect { x, y, w, h }) = area {
            let sides = [x.floor(), y.floor(), (x + w).ceil(), (y + h).ceil()].map(|side| JValue::Int(side as i32));
            let area = env.new_object("android/graphics/Rect", "(IIII)V", &sides)?;
            env.call_method(&areas, "add", "(Ljava/lang/Object;)Z", &[(&area).into()])?;
        }
        call(env, &self.view, "setSystemGestureExclusionRects", "(Ljava/util/List;)V", &[(&areas).into()])
    }

    /// 시스템에 고리를 띄웠다고 알렸는지 여부.
    pub fn is_raised(&self) -> bool {
        self.footprint.is_some()
    }

    /// 화면에서 View의 위 끝.
    pub fn top_on_screen(&self, env: &mut JNIEnv) -> JniResult<f32> {
        let place = env.new_int_array(2)?;
        call(env, &self.view, "getLocationOnScreen", "([I)V", &[(&place).into()])?;
        let mut at = [0; 2];
        env.get_int_array_region(&place, 0, &mut at)?;
        Ok(at[1] as f32)
    }

    /// 화면 낭독기에 읽을 것이 바뀌었음을 알린다.
    pub fn changed(&mut self, scene: &Scene) {
        let said = self.said.as_ref();
        self.focus.changed(|| entries(scene, said));
    }

    /// 화면 낭독기가 `text`를 읽게 한다. 초점이 없어도 읽는 항목을 잠시 두고, 그 글이 바뀌었다고 알린다.
    pub fn announce(&mut self, text: &str) {
        self.focus.speak(note(text.to_owned()));
        self.said = Some((text.to_owned(), super::uptime() + STAYS));
    }

    /// 화면 낭독기가 읽을 항목.
    fn entries(&self, scene: &Scene) -> Vec<Entry> {
        entries(scene, self.said.as_ref())
    }
}

/// 키보드가 앱을 가리는 높이와 손가락을 받는 자리를 `insets`(`InputMethodService.Insets`)에 적는다. View의 위쪽은 띄운 고리를 그리려고 비워 둔 것이다.
pub fn tell_insets(env: &mut JNIEnv, insets: &JObject) -> JniResult<()> {
    // InputMethodService.Insets.TOUCHABLE_INSETS_CONTENT, TOUCHABLE_INSETS_REGION
    const CONTENT: i32 = 1;
    const REGION: i32 = 3;
    let known = super::KEYBOARD.with(|keyboard| {
        let keyboard = keyboard.try_borrow().ok()?;
        let Keyboard { view, scene, .. } = keyboard.as_ref()?;
        Some((view.view.clone(), scene.headroom(), view.footprint))
    });
    let Some((view, headroom, footprint)) = known else { return Ok(()) };
    if !env.call_method(&view, "isShown", "()Z", &[])?.z()? {
        return Ok(());
    }
    let place = env.new_int_array(2)?;
    call(env, &view, "getLocationInWindow", "([I)V", &[(&place).into()])?;
    let mut at = [0; 2];
    env.get_int_array_region(&place, 0, &mut at)?;
    let top = at[1] + headroom as i32;
    // 떠 있는 키보드는 아무것도 가리지 않는다고 알린다. 그러면 시스템이 나타날 때와 사라질 때 살짝 밀며 투명하게 바꿔 준다. 조금이라도 가린다고
    // 하면 그만큼만 밀고 투명도는 바꾸지 않아 갑자기 나타난다.
    let height = env.call_method(&view, "getHeight", "()I", &[])?.i()?;
    let covered = if footprint.is_some() { at[1] + height } else { top };
    for name in ["contentTopInsets", "visibleTopInsets"] {
        env.set_field(insets, name, "I", JValue::Int(covered))?;
    }
    let Some(footprint) = footprint else {
        return env.set_field(insets, "touchableInsets", "I", JValue::Int(CONTENT));
    };
    let region = env.get_field(insets, "touchableRegion", "Landroid/graphics/Region;")?.l()?;
    call(env, &region, "setEmpty", "()V", &[])?;
    for Rect { x, y, w, h } in footprint {
        // Region.Op.UNION
        let op = env.get_static_field("android/graphics/Region$Op", "UNION", "Landroid/graphics/Region$Op;")?.l()?;
        let sides = [x.floor(), y.floor(), (x + w).ceil(), (y + h).ceil()].map(|side| side as i32);
        let [left, upper, right, lower] = [sides[0] + at[0], sides[1] + top, sides[2] + at[0], sides[3] + top];
        let sides = [left, upper, right, lower].map(JValue::Int);
        let [a, b, c, d] = sides;
        env.call_method(&region, "op", "(IIIILandroid/graphics/Region$Op;)Z", &[a, b, c, d, (&op).into()])?;
    }
    env.set_field(insets, "touchableInsets", "I", JValue::Int(REGION))
}

/// 키보드의 창을 화면 전체가 아니라 필요한 만큼만 둬야 하는지 여부.
///
/// Android 15까지는 시스템이 키보드의 창과 내비게이션 막대의 창이 겹친 곳을, 키보드가 가린다고 알린 높이에 합친다. 넓은 화면에서 막대의 일을 하는
/// 작업 표시줄의 창이 화면 전체이면 키보드가 화면을 다 가린 것이 되어, 앱의 내용이 화면의 위로 밀려난다.
pub fn is_snug(env: &mut JNIEnv, service: &JObject) -> JniResult<bool> {
    const FIXED: i32 = 36;
    // 작업 표시줄이 나오는 가장 작은 화면(dp).
    const LARGE: i32 = 600;
    let version = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
    let resources = env.call_method(service, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let form = "()Landroid/content/res/Configuration;";
    let configuration = env.call_method(&resources, "getConfiguration", form, &[])?.l()?;
    Ok(version < FIXED && env.get_field(&configuration, "smallestScreenWidthDp", "I")?.i()? >= LARGE)
}

fn whole_screen<'a>(env: &mut JNIEnv<'a>, service: &JObject) -> JniResult<JObject<'a>> {
    let windows = system_service(env, service, "window")?;
    env.call_method(&windows, "getMaximumWindowMetrics", "()Landroid/view/WindowMetrics;", &[])?.l()
}

/// 시스템의 `kinds`가 화면(`whole`)의 가장자리를 가리는 폭. 잠시 숨어 있는 것도 센다.
fn covered<'a>(env: &mut JNIEnv<'a>, whole: &JObject, kinds: &[&str]) -> JniResult<JObject<'a>> {
    let insets = env.call_method(whole, "getWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()?;
    let mut all = 0;
    for kind in kinds {
        all |= env.call_static_method("android/view/WindowInsets$Type", kind, "()I", &[])?.i()?;
    }
    let form = "(I)Landroid/graphics/Insets;";
    env.call_method(&insets, "getInsetsIgnoringVisibility", form, &[JValue::Int(all)])?.l()
}

/// 키보드의 창이 내비게이션 막대를 그리지 않아도 막대의 자리에 앱이 보이는지 여부.
///
/// 아니면 시스템이 그 자리를 검게 칠한다. 제스처 내비게이션에서는 키보드의 창이 막대의 버튼까지 그리고, Android 13에서는 버튼 세 개 방식에서도 칠한다.
fn shows_app_behind_bar(env: &mut JNIEnv, service: &JObject) -> JniResult<bool> {
    // Android 14
    const FIRST: i32 = 34;
    if env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()? < FIRST {
        return Ok(false);
    }
    // 누르는 버튼이 있는 막대만 여기에 든다.
    let whole = whole_screen(env, service)?;
    let buttons = covered(env, &whole, &["tappableElement"])?;
    Ok(env.get_field(&buttons, "bottom", "I")?.i()? > 0)
}

/// 화면의 크기와 배율을 읽는다. 폭과 시스템이 가리는 폭은 배치할 때 정해진다. 함께 돌려주는 값은 어두운 모드인지 여부다.
pub fn read_shape(env: &mut JNIEnv, service: &JObject) -> JniResult<(Shape, bool)> {
    let resources = env.call_method(service, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let metrics = env.call_method(&resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
    let form = "()Landroid/content/res/Configuration;";
    let configuration = env.call_method(&resources, "getConfiguration", form, &[])?.l()?;
    let night = is_dark(env, &configuration)?;
    // 앱을 나눈 창에서 써도 키보드는 화면 전체에 놓인다. 시스템 막대가 잠시 숨어 있어도 창은 그 아래에 있다.
    let whole = whole_screen(env, service)?;
    let bounds = env.call_method(&whole, "getBounds", "()Landroid/graphics/Rect;", &[])?.l()?;
    let covered = covered(env, &whole, &["statusBars", "displayCutout"])?;
    let shape = Shape {
        width: env.get_field(&metrics, "widthPixels", "I")?.i()? as f32,
        insets: [0.0; 3],
        dp: env.get_field(&metrics, "density", "F")?.f()?,
        font: env.get_field(&configuration, "fontScale", "F")?.f()?,
        screen: env.call_method(&bounds, "height", "()I", &[])?.i()? as f32,
        top: env.get_field(&covered, "top", "I")?.i()? as f32,
    };
    Ok((shape, night))
}

fn window<'a>(env: &mut JNIEnv<'a>, service: &JObject) -> JniResult<JObject<'a>> {
    let dialog = env.call_method(service, "getWindow", "()Landroid/app/Dialog;", &[])?.l()?;
    env.call_method(&dialog, "getWindow", "()Landroid/view/Window;", &[])?.l()
}

/// 내비게이션 막대의 바탕까지 키보드가 그리는지 시스템에 알린다.
fn draw_bar(env: &mut JNIEnv, window: &JObject, draws: bool) -> JniResult<()> {
    // WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS
    const DRAWS: i32 = i32::MIN;
    let flags = [if draws { DRAWS } else { 0 }, DRAWS].map(JValue::Int);
    call(env, window, "setFlags", "(II)V", &flags)
}

/// 내비게이션 막대가 키보드의 바탕과 이어지게 한다. 시스템은 버튼이 있는 막대의 뒤에 반투명한 면을 깐다.
pub fn match_bar(env: &mut JNIEnv, service: &JObject, dark: bool) -> JniResult<()> {
    // WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
    const LIGHT: i32 = 16;
    let window = window(env, service)?;
    call(env, &window, "setNavigationBarContrastEnforced", "(Z)V", &[JValue::Bool(0)])?;
    let bars = env.call_method(&window, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[])?.l()?;
    if bars.is_null() {
        return Ok(());
    }
    let looks = [JValue::Int(if dark { 0 } else { LIGHT }), JValue::Int(LIGHT)];
    call(env, &bars, "setSystemBarsAppearance", "(II)V", &looks)
}

/// 모아 둔 일을 화면 낭독기에 알린다. 키보드를 빌린 채로 부르지 않는다.
pub fn report(env: &mut JNIEnv) {
    let told = super::KEYBOARD.with(|keyboard| {
        let mut keyboard = keyboard.try_borrow_mut().ok()?;
        let view = &mut keyboard.as_mut()?.view;
        Some((view.view.clone(), view.focus.take()))
    });
    let Some((view, told)) = told.filter(|(_, told)| !told.is_empty()) else { return };
    if let Err(e) = reader::tell(env, &view, &told) {
        error!("Verbatim", "keyboard: {}", describe(env, e));
    }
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
        super::revive::stumble("draw");
        // 장면은 비워 둔 높이의 아래를 0으로 본다.
        call(env, &canvas, "translate", "(FF)V", &[JValue::Float(0.0), JValue::Float(scene.headroom())])?;
        let mut pen = Pen::new(env, &canvas, &mut view.tools);
        scene.draw(&mut pen, now);
        pen.finish()?;
        view.follow_ring(scene);
        super::inline::carry(env, &view.view, scene.offer_moving(now), scene.headroom())?;
        if scene.moves(now) {
            // SAFETY: postInvalidateOnAnimation()은 인자와 반환값이 없다.
            unsafe { env.call_method_unchecked(&view.view, view.next_frame, VOID, &[])? };
        }
        Ok(())
    });
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyboardView_onMeasure")]
extern "system" fn on_measure(mut env: JNIEnv, this: JObject, width: jint, tall: jint) {
    // MeasureSpec의 크기 부분.
    const SIZE: i32 = 0x3fff_ffff;
    let (width, tall) = (width & SIZE, tall & SIZE);
    let mut height = 0;
    with_keyboard(&mut env, |keyboard, _| {
        keyboard.shape.width = width as f32;
        height = keyboard.scene.measure(keyboard.shape, tall as f32) as i32;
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
        // 접는 기기를 펼친 직후에는 화면의 위를 가리는 높이가 접은 화면의 값으로 읽힌다. 시스템이 막대를 다시 놓은 뒤에 여기로 온다.
        let top = read_shape(env, &keyboard.service)?.0.top;
        if keyboard.shape.insets != sides || keyboard.shape.top != top {
            keyboard.shape.insets = sides;
            keyboard.shape.top = top;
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
        super::revive::stumble("touch");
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
                let y = y - keyboard.scene.headroom();
                keyboard.scene.down(id, x, y, now);
            }
            MOVE => {
                for index in 0..Event::int(env, &event, methods.count, &[])? {
                    let (id, x, y) = methods.finger(env, &event, index)?;
                    let y = y - keyboard.scene.headroom();
                    keyboard.scene.drag(id, x, y, now);
                }
            }
            UP | POINTER_UP => {
                let index = Event::int(env, &event, methods.index, &[])?;
                let (id, x, y) = methods.finger(env, &event, index)?;
                let y = y - keyboard.scene.headroom();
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

/// 알리는 글을 읽는 항목의 번호. 자판의 항목이 쓰는 번호보다 크다.
const NOTE: i32 = 1_000_000;

/// 알리는 글을 항목으로 두는 시간(ms). 화면 낭독기는 알림을 받은 뒤에 항목의 내용을 다시 묻는다.
const STAYS: u64 = 5000;

/// 알리는 글을 읽는 항목. 보이지 않으므로 자리는 왼쪽 위의 한 점이다.
fn note(text: String) -> Entry {
    let class = "android.widget.TextView";
    let corner = Rect::new(0.0, 0.0, 1.0, 1.0);
    Entry { class, is_text: true, clicks: false, live: true, ..Entry::button(NOTE, corner, text) }
}

fn entries(scene: &Scene, said: Option<&(String, u64)>) -> Vec<Entry> {
    let now = super::uptime();
    // 손가락 아래에서는 뒤에 적은 것이 먼저 잡히므로, 키를 가리지 않게 맨 앞에 둔다.
    let note = said.filter(|(_, until)| now < *until).map(|(text, _)| note(text.clone()));
    note.into_iter().chain(scene.entries(now)).collect()
}

/// 화면 낭독기를 켜고 손가락으로 화면을 더듬는 중이다. 손가락 아래의 키를 읽게 한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_KeyboardView_dispatchHoverEvent")]
extern "system" fn on_hover(mut env: JNIEnv, _: JObject, event: JObject) -> jboolean {
    with_keyboard(&mut env, |keyboard, env| {
        // MotionEvent.ACTION_HOVER_EXIT
        const EXIT: i32 = 10;
        let methods = keyboard.view.event;
        let action = Event::int(env, &event, methods.action, &[])?;
        // 화면 낭독기의 항목은 View의 자리로 적혀 있어 그대로 견준다.
        let (_, x, y) = methods.finger(env, &event, 0)?;
        let entries = keyboard.view.entries(&keyboard.scene);
        keyboard.view.focus.hover(&entries, (action != EXIT).then_some((x, y)));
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
        let View { view, focus, .. } = &keyboard.view;
        let info = reader::node_info(env, view, &keyboard.view.entries(&keyboard.scene), id, focus.is_on(id), false)?;
        made = info.map(|info| env.new_global_ref(info)).transpose()?;
        Ok(())
    });
    let Some(made) = made else { return JObject::null() };
    env.new_local_ref(&made).unwrap_or_default()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyNodes_performAction")]
extern "system" fn perform_action(mut env: JNIEnv, _: JObject, id: jint, action: jint, _: JObject) -> jboolean {
    let mut done = false;
    with_keyboard(&mut env, |keyboard, env| {
        let entries = keyboard.view.entries(&keyboard.scene);
        let Keyboard { view, scene, .. } = keyboard;
        done = view.focus.perform(&entries, id, action, || {
            if action == SWITCH {
                scene.switch_language(super::uptime());
                return true;
            }
            action == reader::CLICK && scene.press_id(id, super::uptime())
        });
        if done && matches!(action, reader::CLICK | SWITCH) { keyboard.follow(env) } else { Ok(()) }
    });
    done.into()
}
