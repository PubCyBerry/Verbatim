//! 키를 누르는 느낌을 내는 진동.
//!
//! 앱의 화면은 시스템의 터치 진동 설정을 따르지만 키보드는 따르지 않는다. 키보드의 진동은 휴대폰마다 따로 정하는 것이 보통이라,
//! 터치 진동을 꺼 둔 사람도 키를 누르면 울리기를 기대한다. 대신 소리 모드를 따른다. 무음 모드에서만 울리지 않는다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JValue},
};
use verbatim_core::{haptic::Haptic, keyboard::scene::Tap};

use super::{call, system_service};

const EFFECT: &str = "android/os/VibrationEffect";

// VibrationEffect.Composition.PRIMITIVE_CLICK, PRIMITIVE_TICK
const CLICK: i32 = 1;
const TICK: i32 = 7;

/// 진동을 이루는 한 번의 울림. 종류, 세기(0~1), 앞의 울림이 끝난 뒤 쉬는 시간(ms).
type Beat = (i32, f32, i32);

/// 키보드가 내는 진동의 종류.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Feel {
    Tap(Tap),
    Haptic(Haptic),
}

const FEELS: [(Feel, &[Beat]); 8] = [
    (Feel::Tap(Tap::Letter), &[(CLICK, 0.9, 0)]),
    (Feel::Tap(Tap::Function), &[(CLICK, 1.0, 0)]),
    (Feel::Tap(Tap::Delete), &[(CLICK, 1.0, 0)]),
    (Feel::Haptic(Haptic::Tick), &[(TICK, 0.9, 0)]),
    (Feel::Haptic(Haptic::Threshold), &[(CLICK, 0.7, 0)]),
    (Feel::Haptic(Haptic::Start), &[(CLICK, 1.0, 0)]),
    (Feel::Haptic(Haptic::Done), &[(TICK, 0.9, 0), (CLICK, 1.0, 50)]),
    (Feel::Haptic(Haptic::Discard), &[(CLICK, 0.9, 0), (CLICK, 0.9, 70)]),
];

/// 기기의 진동 장치와 미리 만든 진동. 누를 때마다 만들면 그만큼 늦게 울린다.
pub struct Buzzer {
    resolver: GlobalRef,
    vibrator: GlobalRef,
    attributes: GlobalRef,
    /// [`FEELS`]의 순서대로.
    effects: Vec<GlobalRef>,
}

impl Buzzer {
    pub fn new(env: &mut JNIEnv, context: &JObject) -> JniResult<Self> {
        // VibrationAttributes.USAGE_PHYSICAL_EMULATION. USAGE_TOUCH는 시스템의 터치 진동 설정을 따른다.
        const USAGE: i32 = 34;
        let resolver =
            env.call_method(context, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let manager = system_service(env, context, "vibrator_manager")?;
        let vibrator = env.call_method(&manager, "getDefaultVibrator", "()Landroid/os/Vibrator;", &[])?.l()?;
        let (class, form) = ("android/os/VibrationAttributes", "(I)Landroid/os/VibrationAttributes;");
        let attributes = env.call_static_method(class, "createForUsage", form, &[JValue::Int(USAGE)])?.l()?;
        let primitives = env.new_int_array(2)?;
        env.set_int_array_region(&primitives, 0, &[CLICK, TICK])?;
        let rich = env.call_method(&vibrator, "areAllPrimitivesSupported", "([I)Z", &[(&primitives).into()])?.z()?;
        let mut effects = Vec::new();
        for (_, beats) in FEELS {
            let effect = if rich { compose(env, beats)? } else { predefined(env, beats)? };
            effects.push(env.new_global_ref(effect)?);
        }
        Ok(Self {
            resolver: env.new_global_ref(resolver)?,
            vibrator: env.new_global_ref(vibrator)?,
            attributes: env.new_global_ref(attributes)?,
            effects,
        })
    }

    pub fn play(&self, env: &mut JNIEnv, feel: Feel) -> JniResult<()> {
        let Some(index) = FEELS.iter().position(|(kind, _)| *kind == feel) else { return Ok(()) };
        if is_silent(env, &self.resolver)? {
            return Ok(());
        }
        let form = "(Landroid/os/VibrationEffect;Landroid/os/VibrationAttributes;)V";
        let arguments = [(&self.effects[index]).into(), (&self.attributes).into()];
        call(env, &self.vibrator, "vibrate", form, &arguments)
    }
}

fn compose<'a>(env: &mut JNIEnv<'a>, beats: &[Beat]) -> JniResult<JObject<'a>> {
    let form = "()Landroid/os/VibrationEffect$Composition;";
    let composition = env.call_static_method(EFFECT, "startComposition", form, &[])?.l()?;
    for &(kind, scale, delay) in beats {
        let form = "(IFI)Landroid/os/VibrationEffect$Composition;";
        let arguments = [JValue::Int(kind), JValue::Float(scale), JValue::Int(delay)];
        call(env, &composition, "addPrimitive", form, &arguments)?;
    }
    env.call_method(&composition, "compose", "()Landroid/os/VibrationEffect;", &[])?.l()
}

/// 세기를 정할 수 없는 기기에서 쓰는, 시스템이 정해 둔 진동.
fn predefined<'a>(env: &mut JNIEnv<'a>, beats: &[Beat]) -> JniResult<JObject<'a>> {
    // VibrationEffect.EFFECT_CLICK, EFFECT_DOUBLE_CLICK, EFFECT_TICK
    let kind = match beats {
        [(TICK, ..)] => 2,
        [_] => 0,
        _ => 1,
    };
    env.call_static_method(EFFECT, "createPredefined", "(I)Landroid/os/VibrationEffect;", &[JValue::Int(kind)])?.l()
}

/// 사용자가 무음 모드를 골랐는지 여부.
///
/// `AudioManager`는 방해 금지 모드에서 진동 모드도 무음이라고 알린다. 그래서 사용자가 고른 모드를 설정에서 읽는다.
fn is_silent(env: &mut JNIEnv, resolver: &JObject) -> JniResult<bool> {
    // Settings.Global.MODE_RINGER, AudioManager.RINGER_MODE_SILENT, RINGER_MODE_NORMAL
    const SILENT: i32 = 0;
    const NORMAL: i32 = 2;
    let name = env.new_string("mode_ringer")?;
    let form = "(Landroid/content/ContentResolver;Ljava/lang/String;I)I";
    let arguments = [resolver.into(), (&name).into(), JValue::Int(NORMAL)];
    Ok(env.call_static_method("android/provider/Settings$Global", "getInt", form, &arguments)?.i()? == SILENT)
}
