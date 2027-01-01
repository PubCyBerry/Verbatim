//! 글꼴과 글자의 폭. 재는 것과 그리는 것이 같은 Paint를 쓴다.

use std::{
    collections::HashMap,
    ops::Range,
    sync::atomic::{AtomicU32, Ordering},
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JCharArray, JFloatArray, JMethodID, JObject, JValue},
    signature::{Primitive, ReturnType},
    sys::jvalue,
};
use verbatim_core::{
    paint::{Bounds, Color, Face, Han, Letter, Letters, Metrics, Rect, Run, Spot, Tint},
    tokens,
};
use verbatim_screen::most_text;

const VOID: ReturnType = ReturnType::Primitive(Primitive::Void);
const FLOAT: ReturnType = ReturnType::Primitive(Primitive::Float);

/// 오래 쓰지 않은 글을 버리기 시작하는 수와, 쓰지 않은 프레임의 수.
const MOST: usize = 512;
const UNUSED: u64 = 240;

/// 글자의 모양을 정하는 시스템의 설정.
#[derive(Clone, Debug, Default, PartialEq)]
struct Setup {
    scale: f32,
    density: f32,
    /// 좁은 화면에서 글자를 키울 수 있는 한도.
    most: f32,
    /// 시스템의 "굵은 글꼴"이 더하는 굵기. TextView에만 저절로 적용된다.
    heavier: i32,
    languages: String,
}

pub struct Font {
    paint: GlobalRef,
    color: Color,
    metrics: Metrics,
}

/// Java로 옮긴 글과 마지막으로 쓴 프레임.
struct Kept<T> {
    value: T,
    used: u64,
}

/// `StaticLayout`과 거기에 넣은 색.
struct Block {
    layout: GlobalRef,
    tints: Vec<Tint>,
}

/// 같은 글꼴을 다른 스레드에서 만드는 데 필요한 것.
#[derive(Clone)]
pub struct Likeness {
    setup: Setup,
    /// 이 번호가 같으면 같은 글의 폭도 같다.
    pub generation: u32,
    display: Option<GlobalRef>,
}

pub struct Fonts {
    setup: Setup,
    generation: u32,
    /// 지금 화면의 `DisplayMetrics`.
    display: Option<GlobalRef>,
    fonts: HashMap<Face, Font>,
    letters: HashMap<u64, Kept<GlobalRef>>,
    /// 글의 번호, 폭(px), 글자의 모양으로 찾는다.
    blocks: HashMap<(u64, i32, Face), Kept<Block>>,
    turn: u64,
    /// 폭을 받는 배열과 그 길이.
    advances: Option<(GlobalRef, usize)>,
    set_color: JMethodID,
    run_advances: JMethodID,
}

/// `TextView`가 화면의 글과 같은 글꼴, 크기, 자간을 쓰게 한다. 글을 넣기 전에 부른다.
pub fn dress(env: &mut JNIEnv, view: &JObject, face: Face) -> JniResult<()> {
    let Some(brush) = super::with_ui(|ui| ui.tools.fonts.brush(env, face)).transpose()? else { return Ok(()) };
    // setTypeface는 시스템의 "굵은 글꼴"을 한 번 더 더하므로 Paint를 그대로 옮긴다.
    let paint = env.call_method(view, "getPaint", "()Landroid/text/TextPaint;", &[])?.l()?;
    env.call_method(&paint, "set", "(Landroid/text/TextPaint;)V", &[brush.as_obj().into()])?;
    for method in ["setIncludeFontPadding", "setFallbackLineSpacing"] {
        env.call_method(view, method, "(Z)V", &[JValue::Bool(0)])?;
    }
    Ok(())
}

/// 밑선에서 글자의 가운데까지의 높이. 글자의 크기에 대한 비율이다.
///
/// 글꼴이 알려 주는 위아래 폭은 다른 나라의 글자까지 담느라 한글의 가운데와 다르고, 사용자가 글꼴을 바꾸면 그 차이도 달라진다. 그래서
/// 실제로 칠해지는 자리를 읽는다. `paint`의 크기는 그대로 둔다.
pub fn middle(env: &mut JNIEnv, paint: &JObject) -> JniResult<f32> {
    // 자리를 정수로 알려 주므로 크게 재서 나눈다.
    const LARGE: f32 = 1000.0;
    let size = env.call_method(paint, "getTextSize", "()F", &[])?.f()?;
    env.call_method(paint, "setTextSize", "(F)V", &[JValue::Float(LARGE)])?;
    let (letter, ink) = (env.new_string("가")?, env.new_object("android/graphics/Rect", "()V", &[])?);
    let form = "(Ljava/lang/String;IILandroid/graphics/Rect;)V";
    let arguments = [(&letter).into(), JValue::Int(0), JValue::Int(1), (&ink).into()];
    env.call_method(paint, "getTextBounds", form, &arguments)?;
    env.call_method(paint, "setTextSize", "(F)V", &[JValue::Float(size)])?;
    let (top, bottom) = (env.get_field(&ink, "top", "I")?.i()?, env.get_field(&ink, "bottom", "I")?.i()?);
    let middle = -(top + bottom) as f32 / 2.0 / LARGE;
    // 글자를 그리지 못하는 글꼴이면 보통의 값을 쓴다.
    Ok(if bottom > top && (0.2..0.6).contains(&middle) { middle } else { tokens::MIDDLE })
}

/// 화면은 이 구조체보다 오래 남아 번호가 같으면 앞서 잰 폭을 다시 쓰므로, 프로세스에서 같은 번호를 두 번 쓰지 않는다.
fn next_generation() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Fonts {
    pub fn new(env: &mut JNIEnv) -> JniResult<Self> {
        const PAINT: &str = "android/graphics/Paint";
        Ok(Self {
            setup: Setup::default(),
            generation: next_generation(),
            display: None,
            fonts: HashMap::new(),
            letters: HashMap::new(),
            blocks: HashMap::new(),
            turn: 0,
            advances: None,
            set_color: env.get_method_id(PAINT, "setColor", "(I)V")?,
            run_advances: env.get_method_id(PAINT, "getTextRunAdvances", "([CIIIIZ[FI)F")?,
        })
    }

    pub fn likeness(&self) -> Likeness {
        Likeness { setup: self.setup.clone(), generation: self.generation, display: self.display.clone() }
    }

    /// `likeness`와 같은 글꼴. 번호도 같다.
    pub fn like(env: &mut JNIEnv, Likeness { setup, generation, display }: Likeness) -> JniResult<Self> {
        Ok(Self { setup, generation, display, ..Self::new(env)? })
    }

    /// Java로 옮긴 글을 버린다.
    pub fn drop_texts(&mut self) {
        self.letters.clear();
    }

    /// 시스템의 글꼴 설정을 다시 읽는다. 달라졌으면 만들어 둔 글꼴을 버린다.
    pub fn refresh(&mut self, env: &mut JNIEnv, context: &JObject) -> JniResult<()> {
        let resources = env.call_method(context, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
        let display = env.call_method(&resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
        let form = "()Landroid/content/res/Configuration;";
        let configuration = env.call_method(&resources, "getConfiguration", form, &[])?.l()?;
        let heavier = env.get_field(&configuration, "fontWeightAdjustment", "I")?.i()?;
        let languages = env.call_method(&configuration, "getLocales", "()Landroid/os/LocaleList;", &[])?.l()?;
        let setup = Setup {
            scale: env.get_field(&configuration, "fontScale", "F")?.f()?,
            density: env.get_field(&display, "density", "F")?.f()?,
            most: most_text(env.get_field(&configuration, "screenWidthDp", "I")?.i()? as f32),
            // Configuration.FONT_WEIGHT_ADJUSTMENT_UNDEFINED
            heavier: if heavier == i32::MAX { 0 } else { heavier },
            languages: super::super::to_text(env, &languages)?,
        };
        self.display = Some(env.new_global_ref(display)?);
        if self.setup != setup {
            self.setup = setup;
            self.forget();
        }
        Ok(())
    }

    /// 만들어 둔 글꼴과 글을 버린다. 화면은 앞서 잰 폭을 쓰지 않는다.
    pub fn forget(&mut self) {
        self.generation = next_generation();
        self.fonts.clear();
        self.letters.clear();
        self.blocks.clear();
    }

    /// 프레임을 새로 시작한다. 오래 쓰지 않은 글을 버린다.
    pub fn turn(&mut self) {
        self.turn += 1;
        let old = self.turn.saturating_sub(UNUSED);
        if self.letters.len() > MOST {
            self.letters.retain(|_, kept| kept.used >= old);
        }
        if self.blocks.len() > MOST / 8 {
            self.blocks.retain(|_, kept| kept.used >= old);
        }
    }

    fn font(&mut self, env: &mut JNIEnv, face: Face) -> JniResult<&mut Font> {
        if !self.fonts.contains_key(&face) {
            let font = env.with_local_frame(16, |env| self.open(env, face))?;
            self.fonts.insert(face, font);
        }
        Ok(self.fonts.get_mut(&face).expect("it was just added"))
    }

    fn open(&self, env: &mut JNIEnv, face: Face) -> JniResult<Font> {
        const TYPEFACE: &str = "android/graphics/Typeface";
        // Paint.ANTI_ALIAS_FLAG, LINEAR_TEXT_FLAG, SUBPIXEL_TEXT_FLAG
        let paint = env.new_object("android/text/TextPaint", "(I)V", &[JValue::Int(1 | 64 | 128)])?;
        let kind = face.style.value();
        // TypedValue.COMPLEX_UNIT_SP. 큰 글자가 덜 커지는 설정까지 시스템이 계산한다.
        const SP: i32 = 2;
        let display = self.display.as_ref().expect("the fonts were refreshed");
        let arguments = [JValue::Int(SP), JValue::Float(kind.size), display.as_obj().into()];
        let form = "(IFLandroid/util/DisplayMetrics;)F";
        let em = env.call_static_method("android/util/TypedValue", "applyDimension", form, &arguments)?.f()?;
        let em = em.min(kind.size * self.setup.density * self.setup.most);
        env.call_method(&paint, "setTextSize", "(F)V", &[JValue::Float(em)])?;

        let usual = env.get_static_field(TYPEFACE, "DEFAULT", "Landroid/graphics/Typeface;")?.l()?;
        let weight = (i32::from(face.weight()) + self.setup.heavier).clamp(1, 1000);
        let form = "(Landroid/graphics/Typeface;IZ)Landroid/graphics/Typeface;";
        let arguments = [(&usual).into(), JValue::Int(weight), JValue::Bool(0)];
        let typeface = env.call_static_method(TYPEFACE, "create", form, &arguments)?.l()?;
        let form = "(Landroid/graphics/Typeface;)Landroid/graphics/Typeface;";
        env.call_method(&paint, "setTypeface", form, &[(&typeface).into()])?;
        env.call_method(&paint, "setLetterSpacing", "(F)V", &[JValue::Float(kind.spacing)])?;
        if face.even_digits {
            let features = env.new_string("tnum")?;
            env.call_method(&paint, "setFontFeatureSettings", "(Ljava/lang/String;)V", &[(&features).into()])?;
        }
        let language = match face.han {
            Han::System => None,
            Han::Korean => Some("ko"),
            Han::Japanese => Some("ja"),
            Han::Chinese => Some("zh"),
        };
        if let Some(language) = language {
            let language = env.new_string(language)?;
            let form = "(Ljava/lang/String;)Ljava/util/Locale;";
            let locale =
                env.call_static_method("java/util/Locale", "forLanguageTag", form, &[(&language).into()])?.l()?;
            env.call_method(&paint, "setTextLocale", "(Ljava/util/Locale;)V", &[(&locale).into()])?;
        }

        let line = (kind.line * em / kind.size).round();
        let baseline = (line / 2.0 + middle(env, &paint)? * em).round();
        let metrics = Metrics { em, line, baseline, fonts: self.generation };
        Ok(Font { paint: env.new_global_ref(paint)?, color: Color(0xff00_0000), metrics })
    }

    /// 시스템의 View가 화면의 글과 같은 모양을 쓰게 할 때 넘기는 Paint.
    fn brush(&mut self, env: &mut JNIEnv, face: Face) -> JniResult<GlobalRef> {
        self.font(env, face).map(|font| font.paint.clone())
    }

    pub fn metrics(&mut self, env: &mut JNIEnv, face: Face) -> JniResult<Metrics> {
        self.font(env, face).map(|font| font.metrics)
    }

    /// 색을 정한 Paint. 다음에 이 구조체를 쓸 때까지만 유효하다.
    pub fn paint(&mut self, env: &mut JNIEnv, face: Face, color: Color) -> JniResult<jvalue> {
        let set_color = self.set_color;
        let font = self.font(env, face)?;
        if font.color != color {
            // SAFETY: setColor(int)다.
            unsafe { env.call_method_unchecked(&font.paint, set_color, VOID, &[jvalue { i: color.0 as i32 }])? };
            font.color = color;
        }
        Ok(jvalue { l: font.paint.as_raw() })
    }

    /// 글을 담은 Java의 글자 배열. 다음에 이 구조체를 쓸 때까지만 유효하다.
    pub fn letters(&mut self, env: &mut JNIEnv, text: &Letters) -> JniResult<jvalue> {
        let turn = self.turn;
        if let Some(kept) = self.letters.get_mut(&text.id()) {
            kept.used = turn;
            return Ok(jvalue { l: kept.value.as_raw() });
        }
        let array = env.with_local_frame(4, |env| {
            let array = env.new_char_array(text.units().len() as i32)?;
            env.set_char_array_region(&array, 0, text.units())?;
            env.new_global_ref(array)
        })?;
        let raw = array.as_raw();
        self.letters.insert(text.id(), Kept { value: array, used: turn });
        Ok(jvalue { l: raw })
    }

    pub fn widths(&mut self, env: &mut JNIEnv, text: &Letters, face: Face, out: &mut Vec<f32>) -> JniResult<()> {
        let length = text.units().len();
        out.resize(length, 0.0);
        for Run { range, backwards } in text.runs(0..length) {
            self.advance(env, text, range.clone(), backwards, face, &mut out[range])?;
        }
        Ok(())
    }

    /// 한 방향으로 쓰는 `range`의 폭.
    pub fn run_width(
        &mut self,
        env: &mut JNIEnv,
        text: &Letters,
        range: Range<usize>,
        backwards: bool,
        face: Face,
    ) -> JniResult<f32> {
        let mut each = vec![0.0; range.len()];
        self.advance(env, text, range, backwards, face, &mut each)
    }

    /// `range`의 폭을 모두 더한 값. 글자마다의 폭은 `out`에 적는다. `out`은 `range`와 길이가 같아야 한다.
    fn advance(
        &mut self,
        env: &mut JNIEnv,
        text: &Letters,
        range: Range<usize>,
        right_to_left: bool,
        face: Face,
        out: &mut [f32],
    ) -> JniResult<f32> {
        if range.is_empty() {
            return Ok(0.0);
        }
        if self.advances.as_ref().is_none_or(|(_, room)| *room < range.len()) {
            let room = range.len().next_power_of_two().max(256);
            let array = env.new_float_array(room as i32)?;
            self.advances = Some((env.new_global_ref(&array)?, room));
            env.delete_local_ref(array)?;
        }
        let letters = self.letters(env, text)?;
        let method = self.run_advances;
        let paint = self.font(env, face)?.paint.clone();
        let (advances, _) = self.advances.as_ref().expect("it was just made");
        let int = |value: usize| jvalue { i: value as i32 };
        let arguments = [
            letters,
            int(range.start),
            int(range.len()),
            int(0),
            int(text.units().len()),
            jvalue { z: right_to_left.into() },
            jvalue { l: advances.as_raw() },
            int(0),
        ];
        // SAFETY: getTextRunAdvances(char[], int, int, int, int, boolean, float[], int)다.
        let whole = unsafe { env.call_method_unchecked(&paint, method, FLOAT, &arguments)?.f()? };
        let advances: &JFloatArray = advances.as_obj().into();
        env.get_float_array_region(advances, 0, out)?;
        Ok(whole)
    }

    /// 시스템이 줄을 나눈 글. 색은 자리에 영향을 주지 않으므로, 잴 때는 `tints`를 넘기지 않고 있던 것을 그대로 쓴다.
    pub fn layout(
        &mut self,
        env: &mut JNIEnv,
        text: &Letters,
        width: f32,
        face: Face,
        tints: Option<&[Tint]>,
    ) -> JniResult<GlobalRef> {
        let (key, turn) = ((text.id(), width.max(0.0) as i32, face), self.turn);
        if let Some(kept) = self.blocks.get_mut(&key)
            && tints.is_none_or(|tints| tints == kept.value.tints)
        {
            kept.used = turn;
            return Ok(kept.value.layout.clone());
        }
        let tints = tints.unwrap_or_default();
        let letters = self.letters(env, text)?;
        let line = self.metrics(env, face)?.line;
        let paint = self.font(env, face)?.paint.clone();
        let layout = env.with_local_frame(16 + 2 * tints.len() as i32, |env| {
            // SAFETY: 위에서 만든 char 배열이고 전역 참조가 살아 있다.
            let letters = unsafe { JCharArray::from_raw(letters.l) };
            let form = "([C)Ljava/lang/String;";
            let string = env.call_static_method("java/lang/String", "valueOf", form, &[(&letters).into()])?.l()?;
            let spanned = "android/text/SpannableString";
            let spanned = env.new_object(spanned, "(Ljava/lang/CharSequence;)V", &[(&string).into()])?;
            let mark = |env: &mut JNIEnv, class: &str, form: &str, value: &[JValue], range: Range<usize>| {
                // Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
                const EXCLUSIVE: i32 = 33;
                let span = env.new_object(class, form, value)?;
                let (from, to) = (JValue::Int(range.start as i32), JValue::Int(range.end as i32));
                let arguments = [(&span).into(), from, to, JValue::Int(EXCLUSIVE)];
                env.call_method(&spanned, "setSpan", "(Ljava/lang/Object;III)V", &arguments).map(drop)
            };
            let all = 0..text.units().len();
            if !all.is_empty() {
                let height = [JValue::Int(line as i32)];
                mark(env, "android/text/style/LineHeightSpan$Standard", "(I)V", &height, all)?;
            }
            for Tint { range, color, strike } in tints {
                let color = [JValue::Int(color.0 as i32)];
                mark(env, "android/text/style/ForegroundColorSpan", "(I)V", &color, range.clone())?;
                if *strike {
                    mark(env, "android/text/style/StrikethroughSpan", "()V", &[], range.clone())?;
                }
            }
            const BUILDER: &str = "android/text/StaticLayout$Builder";
            let form = "(Ljava/lang/CharSequence;IILandroid/text/TextPaint;I)Landroid/text/StaticLayout$Builder;";
            let arguments = [
                (&spanned).into(),
                JValue::Int(0),
                JValue::Int(text.units().len() as i32),
                paint.as_obj().into(),
                JValue::Int(key.1),
            ];
            let builder = env.call_static_method(BUILDER, "obtain", form, &arguments)?.l()?;
            let form = "(Z)Landroid/text/StaticLayout$Builder;";
            env.call_method(&builder, "setIncludePad", form, &[JValue::Bool(0)])?;
            let layout = env.call_method(&builder, "build", "()Landroid/text/StaticLayout;", &[])?.l()?;
            env.new_global_ref(layout)
        })?;
        let block = Block { layout: layout.clone(), tints: tints.to_vec() };
        self.blocks.insert(key, Kept { value: block, used: turn });
        Ok(layout)
    }

    pub fn block(&mut self, env: &mut JNIEnv, text: &Letters, width: f32, face: Face) -> JniResult<Bounds> {
        let layout = Layout(self.layout(env, text, width, face, None)?);
        let end = text.units().len();
        let line = layout.int(env, "getLineForOffset", end as i32)?;
        let at = layout.place(env, "getPrimaryHorizontal", end)?;
        let height = env.call_method(&layout.0, "getHeight", "()I", &[])?.i()? as f32;
        Ok(Bounds { height, end: (at, layout.int(env, "getLineTop", line)? as f32) })
    }

    pub fn block_letter(
        &mut self,
        env: &mut JNIEnv,
        text: &Letters,
        width: f32,
        face: Face,
        at: (f32, f32),
    ) -> JniResult<Letter> {
        let layout = Layout(self.layout(env, text, width, face, None)?);
        let line = layout.int(env, "getLineForVertical", at.1 as i32)?;
        let arguments = [JValue::Int(line), JValue::Float(at.0)];
        let near = env.call_method(&layout.0, "getOffsetForHorizontal", "(IF)I", &arguments)?.i()?;
        let range = layout.int(env, "getLineStart", line)?..=layout.int(env, "getLineEnd", line)?;
        // 누른 자리는 가장 가까운 글자의 끝과, 누른 쪽에 있는 이웃한 끝의 사이에 있다.
        let left = at.0 < layout.place(env, "getPrimaryHorizontal", near as usize)?;
        let beside = layout.int(env, if left { "getOffsetToLeftOf" } else { "getOffsetToRightOf" }, near)?;
        let start = if range.contains(&beside) { near.min(beside) } else { near.min(range.end() - 1).max(0) };
        let height = env.call_method(&layout.0, "getHeight", "()I", &[])?.i()? as f32;
        let mut edge = |name| env.call_method(&layout.0, name, "(I)F", &[JValue::Int(line)])?.f();
        let sides = edge("getLineLeft")?..edge("getLineRight")?;
        let hit = sides.contains(&at.0) && (0.0..height).contains(&at.1);
        Ok(Letter { start: start as usize, near: near as usize, hit })
    }

    pub fn block_spots(
        &mut self,
        env: &mut JNIEnv,
        text: &Letters,
        width: f32,
        face: Face,
        range: Range<usize>,
        out: &mut Vec<Spot>,
    ) -> JniResult<()> {
        if range.is_empty() {
            return Ok(());
        }
        let layout = Layout(self.layout(env, text, width, face, None)?);
        let first = layout.int(env, "getLineForOffset", range.start as i32)?;
        let last = layout.int(env, "getLineForOffset", range.end as i32 - 1)?;
        let mut widths = Vec::new();
        for line in first..=last {
            let whole =
                layout.int(env, "getLineStart", line)? as usize..layout.int(env, "getLineVisibleEnd", line)? as usize;
            let (top, bottom) = (layout.int(env, "getLineTop", line)?, layout.int(env, "getLineBottom", line)?);
            let known = out.len();
            // 방향이 바뀌는 곳에는 자리가 둘 있어 시스템에 물으면 어느 쪽인지 알 수 없다. 줄의 왼쪽부터 폭을 더한다.
            let mut left = layout.place(env, "getLineLeft", line as usize)?;
            for Run { range: run, backwards } in text.runs(whole) {
                widths.clear();
                widths.resize(run.len(), 0.0);
                let wide = self.advance(env, text, run.clone(), backwards, face, &mut widths)?;
                let part = range.start.max(run.start)..range.end.min(run.end);
                if !part.is_empty() {
                    let sum = |range: Range<usize>| widths[range.start - run.start..range.end - run.start].iter().sum();
                    let (before, own): (f32, f32) = (sum(run.start..part.start), sum(part.clone()));
                    let x = if backwards { left + wide - before - own } else { left + before };
                    let rect = Rect::new(x, top as f32, own, (bottom - top) as f32);
                    out.push(Spot { range: part, line: line as usize, rect });
                }
                left += wide;
            }
            out[known..].sort_by_key(|spot| spot.range.start);
        }
        Ok(())
    }
}

/// `android.text.Layout`.
struct Layout(GlobalRef);

impl Layout {
    /// 정수 하나를 받아 정수를 돌려주는 메서드.
    fn int(&self, env: &mut JNIEnv, name: &str, value: i32) -> JniResult<i32> {
        env.call_method(&self.0, name, "(I)I", &[JValue::Int(value)])?.i()
    }

    fn place(&self, env: &mut JNIEnv, name: &str, offset: usize) -> JniResult<f32> {
        env.call_method(&self.0, name, "(I)F", &[JValue::Int(offset as i32)])?.f()
    }
}
