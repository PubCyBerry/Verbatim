//! Android의 Canvas에 그린다.
//!
//! 키보드는 키를 누를 때마다 다시 그리므로, 그리는 동안 Java 객체를 만들지 않는다. Paint와 Path와 글자 배열은 처음에 한 번만
//! 만들고, 메서드의 번호도 그때 찾아 둔다.

use std::collections::HashMap;

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JCharArray, JMethodID, JObject, JValue},
    signature::{Primitive, ReturnType},
    sys::jvalue,
};
use verbatim_core::keyboard::paint::{Align, Canvas, Color, Icon, Rect, Step, Type};

use super::call;

/// 한 번에 그릴 수 있는 글의 길이(UTF-16). 키보드의 한 줄에는 이보다 긴 글이 들어가지 않는다.
const TEXT: usize = 192;

/// 글자의 가운데가 기준선보다 위에 있는 정도. 글자 크기에 곱한다. 한글과 로마자의 대문자에 함께 맞는 값이다.
const MIDDLE: f32 = 0.36;

const VOID: ReturnType = ReturnType::Primitive(Primitive::Void);

/// 그리는 데 쓰는 객체와 메서드의 번호.
pub struct Tools {
    fill: Brush,
    stroke: Brush,
    shapes: Shapes,
    regular: Brush,
    medium: Brush,
    /// [`Icon::ALL`]의 순서대로.
    icons: Vec<GlobalRef>,
    letters: GlobalRef,
    /// 글이 칠해지는 자리를 받는 Rect와, 크기가 1일 때의 그 자리(보통 굵기, 중간 굵기). 키에 적는 글은 몇십 개뿐이라 한 번씩만 잰다.
    bounds: GlobalRef,
    inks: [HashMap<String, Rect>; 2],
    picture: Option<Picture>,
    canvas: Methods,
    set_color: JMethodID,
    set_text_size: JMethodID,
    measure: JMethodID,
}

/// 찍은 화면의 작은 그림으로 칠하는 Paint와 그 그림의 크기.
struct Picture {
    bitmap: GlobalRef,
    paint: Brush,
    size: [f32; 2],
}

/// Paint와 지금 정해진 색과, 글자 크기나 아이콘의 선의 굵기. 같은 값을 다시 정하지 않는다.
struct Brush {
    paint: GlobalRef,
    color: Color,
    size: f32,
}

/// 그때그때 만드는 모양을 칠하는 Paint와 Path. 그리는 동안 Java 객체를 만들지 않으려고 하나를 비워 가며 쓴다.
struct Shapes {
    brush: Brush,
    path: GlobalRef,
    round: f32,
    rewind: JMethodID,
    go: JMethodID,
    line: JMethodID,
    curve: JMethodID,
    close: JMethodID,
    set_width: JMethodID,
}

impl Shapes {
    fn new(env: &mut JNIEnv) -> JniResult<Self> {
        const PATH: &str = "android/graphics/Path";
        let path = env.new_object(PATH, "()V", &[])?;
        let mut find = |name: &str, form: &str| env.get_method_id(PATH, name, form);
        Ok(Self {
            rewind: find("rewind", "()V")?,
            go: find("moveTo", "(FF)V")?,
            line: find("lineTo", "(FF)V")?,
            curve: find("cubicTo", "(FFFFFF)V")?,
            close: find("close", "()V")?,
            set_width: env.get_method_id("android/graphics/Paint", "setStrokeWidth", "(F)V")?,
            path: env.new_global_ref(path)?,
            brush: Brush::outline(env, "FILL_AND_STROKE")?,
            round: 0.0,
        })
    }

    /// `steps`를 담은 Path와 칠할 Paint.
    fn load(
        &mut self,
        env: &mut JNIEnv,
        set_color: JMethodID,
        steps: &[Step],
        round: f32,
        color: Color,
    ) -> JniResult<[jvalue; 2]> {
        // SAFETY: 모두 `new`가 Path와 Paint에서 찾은, 반환값이 없는 메서드이고 그 형식대로 인자를 넘긴다.
        unsafe {
            env.call_method_unchecked(&self.path, self.rewind, VOID, &[])?;
            for step in steps {
                let (method, points): (_, &[f32]) = match step {
                    Step::Move(x, y) => (self.go, &[*x, *y]),
                    Step::Line(x, y) => (self.line, &[*x, *y]),
                    Step::Curve(points) => (self.curve, points),
                    Step::Close => (self.close, &[]),
                };
                let mut values = [float(0.0); 6];
                for (value, point) in values.iter_mut().zip(points) {
                    *value = float(*point);
                }
                env.call_method_unchecked(&self.path, method, VOID, &values[..points.len()])?;
            }
            env.call_method_unchecked(&self.path, self.close, VOID, &[])?;
            if self.round != round {
                env.call_method_unchecked(&self.brush.paint, self.set_width, VOID, &[float(2.0 * round)])?;
                self.round = round;
            }
        }
        let paint = dip(env, set_color, &mut self.brush, color)?;
        Ok([jvalue { l: self.path.as_raw() }, paint])
    }
}

struct Methods {
    round_rect: JMethodID,
    path: JMethodID,
    text: JMethodID,
    save: JMethodID,
    restore: JMethodID,
    translate: JMethodID,
    scale: JMethodID,
    clip: JMethodID,
}

impl Tools {
    pub fn new(env: &mut JNIEnv) -> JniResult<Self> {
        const CLASS: &str = "android/graphics/Canvas";
        let mut find = |name: &str, form: &str| env.get_method_id(CLASS, name, form);
        let canvas = Methods {
            round_rect: find("drawRoundRect", "(FFFFFFLandroid/graphics/Paint;)V")?,
            path: find("drawPath", "(Landroid/graphics/Path;Landroid/graphics/Paint;)V")?,
            text: find("drawText", "([CIIFFLandroid/graphics/Paint;)V")?,
            save: find("save", "()I")?,
            restore: find("restore", "()V")?,
            translate: find("translate", "(FF)V")?,
            scale: find("scale", "(FF)V")?,
            clip: find("clipRect", "(FFFF)Z")?,
        };
        let icons = Icon::ALL.into_iter().map(|icon| path(env, icon)).collect::<JniResult<_>>()?;
        let letters = env.new_char_array(TEXT as i32)?;
        let bounds = env.new_object("android/graphics/Rect", "()V", &[])?;
        Ok(Self {
            fill: Brush::new(env)?,
            stroke: Brush::stroke(env)?,
            shapes: Shapes::new(env)?,
            regular: Brush::text(env, 400)?,
            medium: Brush::text(env, 500)?,
            icons,
            letters: env.new_global_ref(letters)?,
            bounds: env.new_global_ref(bounds)?,
            inks: Default::default(),
            picture: None,
            canvas,
            set_color: env.get_method_id("android/graphics/Paint", "setColor", "(I)V")?,
            set_text_size: env.get_method_id("android/graphics/Paint", "setTextSize", "(F)V")?,
            measure: env.get_method_id("android/graphics/Paint", "measureText", "([CII)F")?,
        })
    }

    /// 아이콘을 `color`와 24 x 24에서의 굵기 `width`로 그리는 Paint.
    fn line(&mut self, env: &mut JNIEnv, width: f32, color: Color) -> JniResult<jvalue> {
        if self.stroke.size != width {
            self.stroke.size = width;
            // SAFETY: setStrokeWidth(float)다.
            unsafe { env.call_method_unchecked(&self.stroke.paint, self.shapes.set_width, VOID, &[float(width)])? };
        }
        dip(env, self.set_color, &mut self.stroke, color)
    }

    /// 버튼에 보여 줄 작은 그림(Bitmap)을 정한다.
    pub fn set_picture(&mut self, env: &mut JNIEnv, bitmap: Option<GlobalRef>) -> JniResult<()> {
        let Some(bitmap) = bitmap else {
            self.picture = None;
            return Ok(());
        };
        if let Some(known) = &self.picture
            && env.is_same_object(&known.bitmap, &bitmap)?
        {
            return Ok(());
        }
        const MODE: &str = "android/graphics/Shader$TileMode";
        let clamp = env.get_static_field(MODE, "CLAMP", format!("L{MODE};"))?.l()?;
        let form = format!("(Landroid/graphics/Bitmap;L{MODE};L{MODE};)V");
        let arguments = [(&bitmap).into(), (&clamp).into(), (&clamp).into()];
        let shader = env.new_object("android/graphics/BitmapShader", form, &arguments)?;
        // Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG
        let paint = env.new_object("android/graphics/Paint", "(I)V", &[JValue::Int(1 | 2)])?;
        let form = "(Landroid/graphics/Shader;)Landroid/graphics/Shader;";
        env.call_method(&paint, "setShader", form, &[(&shader).into()])?.l()?;
        let mut side = |name| env.call_method(&bitmap, name, "()I", &[])?.i();
        let size = [side("getWidth")? as f32, side("getHeight")? as f32];
        self.picture = Some(Picture {
            paint: Brush { paint: env.new_global_ref(paint)?, color: Color(0xff00_0000), size: 0.0 },
            bitmap,
            size,
        });
        Ok(())
    }
}

impl Brush {
    fn new(env: &mut JNIEnv) -> JniResult<Self> {
        // Paint.ANTI_ALIAS_FLAG
        let paint = env.new_object("android/graphics/Paint", "(I)V", &[JValue::Int(1)])?;
        Ok(Self { paint: env.new_global_ref(paint)?, color: Color(0xff00_0000), size: 0.0 })
    }

    fn stroke(env: &mut JNIEnv) -> JniResult<Self> {
        let brush = Self::outline(env, "STROKE")?;
        call(env, &brush.paint, "setStrokeWidth", "(F)V", &[JValue::Float(Icon::STROKE)])?;
        Ok(Self { size: Icon::STROKE, ..brush })
    }

    /// 끝과 모서리가 둥근 선을 그리는 붓. `style`은 `Paint.Style`의 이름이다.
    fn outline(env: &mut JNIEnv, style: &str) -> JniResult<Self> {
        let brush = Self::new(env)?;
        for (method, kind, value) in [
            ("setStyle", "android/graphics/Paint$Style", style),
            ("setStrokeCap", "android/graphics/Paint$Cap", "ROUND"),
            ("setStrokeJoin", "android/graphics/Paint$Join", "ROUND"),
        ] {
            let value = env.get_static_field(kind, value, format!("L{kind};"))?.l()?;
            call(env, &brush.paint, method, &format!("(L{kind};)V"), &[(&value).into()])?;
        }
        Ok(brush)
    }

    fn text(env: &mut JNIEnv, weight: i32) -> JniResult<Self> {
        const FACE: &str = "android/graphics/Typeface";
        let brush = Self::new(env)?;
        let usual = env.get_static_field(FACE, "DEFAULT", "Landroid/graphics/Typeface;")?.l()?;
        let form = "(Landroid/graphics/Typeface;IZ)Landroid/graphics/Typeface;";
        let arguments = [(&usual).into(), JValue::Int(weight), JValue::Bool(0)];
        let face = env.call_static_method(FACE, "create", form, &arguments)?.l()?;
        let form = "(Landroid/graphics/Typeface;)Landroid/graphics/Typeface;";
        call(env, &brush.paint, "setTypeface", form, &[(&face).into()])?;
        // 시간이 바뀔 때 글자가 흔들리지 않게 숫자의 폭을 같게 한다.
        let features = env.new_string("tnum")?;
        call(env, &brush.paint, "setFontFeatureSettings", "(Ljava/lang/String;)V", &[(&features).into()])?;
        Ok(brush)
    }
}

fn path(env: &mut JNIEnv, icon: Icon) -> JniResult<GlobalRef> {
    let path = env.new_object("android/graphics/Path", "()V", &[])?;
    let half = Icon::BOX / 2.0;
    for step in icon.steps() {
        let (method, form, points): (_, _, &[f32]) = match step {
            Step::Move(x, y) => ("moveTo", "(FF)V", &[*x, *y]),
            Step::Line(x, y) => ("lineTo", "(FF)V", &[*x, *y]),
            Step::Curve(points) => ("cubicTo", "(FFFFFF)V", points),
            Step::Close => ("close", "()V", &[]),
        };
        let points: Vec<_> = points.iter().map(|point| JValue::Float(point - half)).collect();
        call(env, &path, method, form, &points)?;
    }
    env.new_global_ref(path)
}

/// `onDraw`가 받은 Canvas. 오류가 나면 그 뒤로는 그리지 않고 [`Pen::finish`]가 돌려준다.
pub struct Pen<'p, 'e> {
    env: &'p mut JNIEnv<'e>,
    canvas: &'p JObject<'p>,
    tools: &'p mut Tools,
    result: JniResult<()>,
}

impl<'p, 'e> Pen<'p, 'e> {
    pub fn new(env: &'p mut JNIEnv<'e>, canvas: &'p JObject<'p>, tools: &'p mut Tools) -> Self {
        Self { env, canvas, tools, result: Ok(()) }
    }

    pub fn finish(self) -> JniResult<()> {
        self.result
    }

    fn draw(&mut self, method: JMethodID, returns: ReturnType, arguments: &[jvalue]) {
        if self.result.is_ok() {
            // SAFETY: method는 `Tools::new`가 Canvas에서 찾은 것이고, 부르는 곳마다 그 형식대로 인자를 넘긴다.
            let drawn = unsafe { self.env.call_method_unchecked(self.canvas, method, returns, arguments) };
            self.result = drawn.map(drop);
        }
    }

    /// 글을 글자 배열에 옮긴다. 옮긴 글자의 수를 돌려준다.
    fn load(&mut self, text: &str) -> i32 {
        let mut letters = [0; TEXT];
        let mut length = 0;
        for (slot, letter) in letters.iter_mut().zip(text.encode_utf16()) {
            *slot = letter;
            length += 1;
        }
        if self.result.is_ok() {
            // SAFETY: letters는 `Tools::new`가 만든 char 배열이고, 전역 참조가 살아 있는 동안만 쓴다.
            let array = unsafe { JCharArray::from_raw(self.tools.letters.as_raw()) };
            self.result = self.env.set_char_array_region(&array, 0, &letters[..length]);
        }
        length as i32
    }

    /// 글자의 모양을 정하고 Paint를 돌려준다.
    fn brush(&mut self, kind: Type) -> &mut Brush {
        let set = self.tools.set_text_size;
        let brush = if kind.medium { &mut self.tools.medium } else { &mut self.tools.regular };
        if brush.size != kind.size && self.result.is_ok() {
            brush.size = kind.size;
            // SAFETY: setTextSize(float)다.
            let done = unsafe { self.env.call_method_unchecked(&brush.paint, set, VOID, &[jvalue { f: kind.size }]) };
            self.result = done.map(drop);
        }
        brush
    }

    /// [`Self::load`]로 옮긴 글의 폭.
    fn measure(&mut self, length: i32, kind: Type) -> f32 {
        let (letters, measure) = (self.tools.letters.as_raw(), self.tools.measure);
        let paint = self.brush(kind).paint.clone();
        if self.result.is_err() {
            return 0.0;
        }
        let arguments = [jvalue { l: letters }, jvalue { i: 0 }, jvalue { i: length }];
        // SAFETY: measureText(char[], int, int)다.
        let width = unsafe {
            self.env.call_method_unchecked(&paint, measure, ReturnType::Primitive(Primitive::Float), &arguments)
        };
        width.and_then(|width| width.f()).unwrap_or_else(|e| {
            self.result = Err(e);
            0.0
        })
    }
}

impl Pen<'_, '_> {
    /// 크기가 1일 때 `text`가 칠해지는 자리. 밑선에서 잰다.
    fn measure_ink(&mut self, text: &str, medium: bool) -> Rect {
        // 자리는 정수로 오므로 크게 그린 것으로 잰다.
        const SIZE: f32 = 500.0;
        let length = self.load(text);
        let paint = self.brush(Type { size: SIZE, medium }).paint.clone();
        if self.result.is_err() {
            return Rect::default();
        }
        let (letters, bounds) = (&self.tools.letters, &self.tools.bounds);
        let mut measure = || {
            let form = "([CIILandroid/graphics/Rect;)V";
            let arguments = [letters.into(), JValue::Int(0), JValue::Int(length), bounds.into()];
            call(self.env, &paint, "getTextBounds", form, &arguments)?;
            let mut side = |name| JniResult::Ok(self.env.get_field(bounds, name, "I")?.i()? as f32 / SIZE);
            let (left, top) = (side("left")?, side("top")?);
            Ok(Rect::new(left, top, side("right")? - left, side("bottom")? - top))
        };
        measure().unwrap_or_else(|e| {
            self.result = Err(e);
            Rect::default()
        })
    }
}

/// `brush`의 색을 정하고 Paint를 돌려준다.
fn dip(env: &mut JNIEnv, set_color: JMethodID, brush: &mut Brush, color: Color) -> JniResult<jvalue> {
    if brush.color != color {
        brush.color = color;
        // SAFETY: setColor(int)다.
        unsafe { env.call_method_unchecked(&brush.paint, set_color, VOID, &[jvalue { i: color.0 as i32 }])? };
    }
    Ok(jvalue { l: brush.paint.as_raw() })
}

const fn float(f: f32) -> jvalue {
    jvalue { f }
}

impl Canvas for Pen<'_, '_> {
    fn round_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        if self.result.is_err() || color.0 >> 24 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let radius = radius.min(rect.w / 2.0).min(rect.h / 2.0);
        match dip(self.env, self.tools.set_color, &mut self.tools.fill, color) {
            Ok(paint) => {
                let Rect { x, y, w, h } = rect;
                let corners = [x, y, x + w, y + h, radius, radius].map(float);
                let [a, b, c, d, e, f] = corners;
                self.draw(self.tools.canvas.round_rect, VOID, &[a, b, c, d, e, f, paint]);
            }
            Err(e) => self.result = Err(e),
        }
    }

    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, line: f32, color: Color) {
        if self.result.is_err() || color.0 >> 24 == 0 {
            return;
        }
        let scale = size / Icon::BOX;
        let paint = match self.tools.line(self.env, line / scale, color) {
            Ok(paint) => paint,
            Err(e) => return self.result = Err(e),
        };
        let path = jvalue { l: self.tools.icons[icon as usize].as_raw() };
        self.draw(self.tools.canvas.save, ReturnType::Primitive(Primitive::Int), &[]);
        self.draw(self.tools.canvas.translate, VOID, &[float(center.0), float(center.1)]);
        self.draw(self.tools.canvas.scale, VOID, &[float(scale), float(scale)]);
        self.draw(self.tools.canvas.path, VOID, &[path, paint]);
        self.draw(self.tools.canvas.restore, VOID, &[]);
    }

    fn shape(&mut self, steps: &[Step], round: f32, color: Color) {
        if self.result.is_err() || color.0 >> 24 == 0 {
            return;
        }
        match self.tools.shapes.load(self.env, self.tools.set_color, steps, round, color) {
            Ok(arguments) => self.draw(self.tools.canvas.path, VOID, &arguments),
            Err(e) => self.result = Err(e),
        }
    }

    fn picture(&mut self, rect: Rect, radius: f32, alpha: f32) {
        let Some(Picture { paint, size: [w, h], .. }) = &mut self.tools.picture else { return };
        let (w, h) = (*w, *h);
        if self.result.is_err() || w <= 0.0 || h <= 0.0 {
            return;
        }
        // 그림으로 칠하는 Paint에서는 색의 투명도만 쓰인다.
        let paint = match dip(self.env, self.tools.set_color, paint, Color(0xff00_0000).fade(alpha)) {
            Ok(paint) => paint,
            Err(e) => return self.result = Err(e),
        };
        let scale = (rect.w / w).max(rect.h / h);
        // 그림의 좌표에서 보이는 부분.
        let shown = [rect.w, rect.h].map(|side| side / scale);
        let (left, top) = ((w - shown[0]) / 2.0, (h - shown[1]) / 2.0);
        self.draw(self.tools.canvas.save, ReturnType::Primitive(Primitive::Int), &[]);
        self.draw(self.tools.canvas.translate, VOID, &[rect.x - left * scale, rect.y - top * scale].map(float));
        self.draw(self.tools.canvas.scale, VOID, &[scale, scale].map(float));
        let round = float(radius / scale);
        let [a, b, c, d] = [left, top, left + shown[0], top + shown[1]].map(float);
        self.draw(self.tools.canvas.round_rect, VOID, &[a, b, c, d, round, round, paint]);
        self.draw(self.tools.canvas.restore, VOID, &[]);
    }

    fn text(&mut self, text: &str, at: (f32, f32), align: Align, kind: Type, color: Color) {
        if self.result.is_err() || color.0 >> 24 == 0 || text.is_empty() {
            return;
        }
        let length = self.load(text);
        let shift = match align {
            Align::Start => 0.0,
            Align::Center => self.measure(length, kind) / 2.0,
            Align::End => self.measure(length, kind),
        };
        let set_color = self.tools.set_color;
        self.brush(kind);
        let brush = if kind.medium { &mut self.tools.medium } else { &mut self.tools.regular };
        match dip(self.env, set_color, brush, color) {
            Ok(paint) => {
                let letters = jvalue { l: self.tools.letters.as_raw() };
                let (x, y) = (float(at.0 - shift), float(at.1 + kind.size * MIDDLE));
                let arguments = [letters, jvalue { i: 0 }, jvalue { i: length }, x, y, paint];
                self.draw(self.tools.canvas.text, VOID, &arguments);
            }
            Err(e) => self.result = Err(e),
        }
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        let length = self.load(text);
        self.measure(length, kind)
    }

    fn ink(&mut self, text: &str, kind: Type) -> Rect {
        let known = self.tools.inks[usize::from(kind.medium)].get(text).copied();
        let unit = known.unwrap_or_else(|| {
            let unit = self.measure_ink(text, kind.medium);
            // 재지 못한 것을 기억하면 그 글자가 계속 치우친다.
            if self.result.is_ok() {
                self.tools.inks[usize::from(kind.medium)].insert(text.to_owned(), unit);
            }
            unit
        });
        let Rect { x, y, w, h } = unit;
        Rect::new(x * kind.size, (y + MIDDLE) * kind.size, w * kind.size, h * kind.size)
    }

    fn clipped(&mut self, rect: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        let Rect { x, y, w, h } = rect;
        self.draw(self.tools.canvas.save, ReturnType::Primitive(Primitive::Int), &[]);
        let clip = self.tools.canvas.clip;
        self.draw(clip, ReturnType::Primitive(Primitive::Boolean), &[x, y, x + w, y + h].map(float));
        draw(self);
        self.draw(self.tools.canvas.restore, VOID, &[]);
    }
}
