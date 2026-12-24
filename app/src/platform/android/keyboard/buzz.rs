//! 키를 누르는 느낌을 내는 진동.
//!
//! 앱의 화면은 시스템의 터치 진동 설정을 따르지만 키보드는 따르지 않는다. 키보드의 진동은 휴대폰마다 따로 정하는 것이 보통이라,
//! 터치 진동을 꺼 둔 사람도 키를 누르면 울리기를 기대한다. 대신 소리 모드를 따른다. 무음 모드에서만 울리지 않는다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JValue},
};
use verbatim_core::{haptic::Haptic, keyboard::scene::Tap, keys::Gestures};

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

/// 기본 세기에서의 진동. 다른 세기는 [`SCALES`]를 곱한다.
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

/// 설정에서 고른 세기(1부터)마다 [`FEELS`]의 세기에 곱하는 값. 가장 센 것은 울림의 종류도 바꾼다.
const SCALES: [f32; Gestures::STRONGEST as usize] = [0.35, 0.55, 0.75, 1.0, 1.0];

/// 기기의 진동 장치와 미리 만든 진동. 누를 때마다 만들면 그만큼 늦게 울린다.
pub struct Buzzer {
    resolver: GlobalRef,
    vibrator: GlobalRef,
    attributes: GlobalRef,
    /// 기기가 울림의 종류와 세기를 정할 수 있는지 여부.
    rich: bool,
    level: u8,
    /// [`FEELS`]의 순서대로. 울리지 않으면 비어 있다.
    effects: Vec<GlobalRef>,
}

impl Buzzer {
    /// `level`은 [`Gestures::buzz`]다.
    pub fn new(env: &mut JNIEnv, context: &JObject, level: u8) -> JniResult<Self> {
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
        Ok(Self {
            resolver: env.new_global_ref(resolver)?,
            vibrator: env.new_global_ref(vibrator)?,
            attributes: env.new_global_ref(attributes)?,
            rich,
            level,
            effects: effects(env, rich, level)?,
        })
    }

    pub fn set_level(&mut self, env: &mut JNIEnv, level: u8) -> JniResult<()> {
        if self.level != level {
            (self.effects, self.level) = (effects(env, self.rich, level)?, level);
        }
        Ok(())
    }

    pub fn play(&self, env: &mut JNIEnv, feel: Feel) -> JniResult<()> {
        let index = FEELS.iter().position(|(kind, _)| *kind == feel);
        let Some(effect) = index.and_then(|index| self.effects.get(index)) else { return Ok(()) };
        if is_silent(env, &self.resolver)? {
            return Ok(());
        }
        let form = "(Landroid/os/VibrationEffect;Landroid/os/VibrationAttributes;)V";
        let arguments = [effect.into(), (&self.attributes).into()];
        call(env, &self.vibrator, "vibrate", form, &arguments)
    }
}

fn effects(env: &mut JNIEnv, rich: bool, level: u8) -> JniResult<Vec<GlobalRef>> {
    let Some(scale) = usize::from(level).checked_sub(1).and_then(|at| SCALES.get(at)) else { return Ok(Vec::new()) };
    let strongest = level >= Gestures::STRONGEST;
    let mut effects = Vec::new();
    for (_, beats) in FEELS {
        let effect = match beats {
            // VibrationEffect.EFFECT_HEAVY_CLICK
            [(CLICK, ..)] if strongest => create_predefined(env, 5)?,
            _ if rich => compose(env, beats, *scale)?,
            // 세기를 정할 수 없으면 약한 종류로 바꾼다. EFFECT_TICK
            [_] if *scale < 0.6 => create_predefined(env, 2)?,
            _ => predefined(env, beats)?,
        };
        effects.push(env.new_global_ref(effect)?);
    }
    Ok(effects)
}

fn compose<'a>(env: &mut JNIEnv<'a>, beats: &[Beat], scale: f32) -> JniResult<JObject<'a>> {
    let form = "()Landroid/os/VibrationEffect$Composition;";
    let composition = env.call_static_method(EFFECT, "startComposition", form, &[])?.l()?;
    for &(kind, strength, delay) in beats {
        let form = "(IFI)Landroid/os/VibrationEffect$Composition;";
        let arguments = [JValue::Int(kind), JValue::Float((strength * scale).min(1.0)), JValue::Int(delay)];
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
    create_predefined(env, kind)
}

fn create_predefined<'a>(env: &mut JNIEnv<'a>, kind: i32) -> JniResult<JObject<'a>> {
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
