//! 층을 RenderNode로 갖고 있는 곳과, Android의 Canvas에 그리는 것.
//!
//! 층의 자리와 투명도만 바꾸면 시스템의 RenderThread가 그려 둔 것을 옮기기만 한다. HWUI에서 지킬 것은 다음과 같다.
//!
//! - RenderNode에 elevation을 주거나 자르기를 끄지 않는다. 층이 바뀔 때마다 화면 전체를 다시 그리게 된다. 그림자는 Paint로 그린다.
//! - 층의 범위 밖은 잘린다. 밖으로 나가는 폭은 화면이 `bleed`로 알려 준다.
//! - 겹친 것이 있다고 알리지 않는다(`setHasOverlappingRendering`). 알리면 투명도를 바꾸는 층마다 화면 크기의 텍스처가 생긴다.

use std::{
    collections::{HashMap, hash_map::Entry},
    ops::Range,
};

use jni::{
    JNIEnv,
    errors::{Error, Result as JniResult},
    objects::{GlobalRef, JMethodID, JObject, JValue},
    signature::{Primitive, ReturnType},
    sys::jvalue,
};
use verbatim_core::paint::{
    Bounds, Color, Face, Icon, LayerId, Letter, Letters, Metrics, Painter, Pose, Rect, Ruler, Run, Shadow, Spot, Step,
    Tint,
};
use verbatim_engine::error;
use verbatim_screen::{ROOT, Stage};

use super::text::Fonts;

const VOID: ReturnType = ReturnType::Primitive(Primitive::Void);
const INT: ReturnType = ReturnType::Primitive(Primitive::Int);
const BOOL: ReturnType = ReturnType::Primitive(Primitive::Boolean);

/// 크기를 맞추는 단위의 역수. HWUI는 글자의 크기마다 모양을 새로 만들어 쌓아 두므로, 같은 모양을 다시 쓰게 한다.
const STEPS: f32 = 64.0;

/// 그리는 데 쓰는 객체와 메서드의 번호. UI 스레드에서만 쓴다.
pub struct Tools {
    pub fonts: Fonts,
    layers: HashMap<u32, Layer>,
    density: f32,
    fill: Brush,
    stroke: Brush,
    /// 그림자와 이어지는 색처럼 가끔 바뀌는 것이 든 Paint.
    raised: (Brush, Option<Shadow>),
    shade: (Brush, Option<Shade>),
    icons: Vec<GlobalRef>,
    canvas: CanvasMethods,
    node: NodeMethods,
    set_color: JMethodID,
    set_stroke: JMethodID,
}

struct Brush {
    paint: GlobalRef,
    color: Color,
    stroke: f32,
}

type Shade = (Rect, bool, Color, Color);

struct CanvasMethods {
    round_rect: JMethodID,
    path: JMethodID,
    run: JMethodID,
    save: JMethodID,
    restore: JMethodID,
    translate: JMethodID,
    scale: JMethodID,
    rotate: JMethodID,
    clip: JMethodID,
    node: JMethodID,
}

struct NodeMethods {
    begin: JMethodID,
    end: JMethodID,
    holds: JMethodID,
    position: JMethodID,
    x: JMethodID,
    y: JMethodID,
    scale_x: JMethodID,
    scale_y: JMethodID,
    pivot_x: JMethodID,
    pivot_y: JMethodID,
    alpha: JMethodID,
}

/// RenderNode 하나. 같은 값을 다시 정하지 않으려고 지금 값을 함께 둔다.
struct Layer {
    node: GlobalRef,
    /// 그려 둔 범위의 폭과 높이, 밖으로 나가는 폭.
    size: (i32, i32),
    bleed: i32,
    pose: Pose,
    flat: bool,
}

impl Layer {
    fn new(env: &mut JNIEnv) -> JniResult<Self> {
        let node = env.with_local_frame(4, |env| {
            let name = env.new_string("layer")?;
            let node = env.new_object("android/graphics/RenderNode", "(Ljava/lang/String;)V", &[(&name).into()])?;
            env.call_method(&node, "setHasOverlappingRendering", "(Z)Z", &[JValue::Bool(0)])?;
            env.new_global_ref(node)
        })?;
        Ok(Self { node, size: (0, 0), bleed: 0, pose: Pose::default(), flat: false })
    }

    fn set(&self, env: &mut JNIEnv, method: JMethodID, value: f32) -> JniResult<()> {
        // SAFETY: 이 함수를 부르는 곳은 float 하나를 받고 boolean을 돌려주는 메서드만 넘긴다.
        unsafe { env.call_method_unchecked(&self.node, method, BOOL, &[jvalue { f: value }]) }.map(drop)
    }
}

impl Brush {
    fn new(env: &mut JNIEnv) -> JniResult<Self> {
        // Paint.ANTI_ALIAS_FLAG
        let paint = env.new_object("android/graphics/Paint", "(I)V", &[JValue::Int(1)])?;
        Ok(Self { paint: env.new_global_ref(paint)?, color: Color(0xff00_0000), stroke: 0.0 })
    }

    fn stroke(env: &mut JNIEnv) -> JniResult<Self> {
        let brush = Self::new(env)?;
        for (method, kind, value) in [
            ("setStyle", "android/graphics/Paint$Style", "STROKE"),
            ("setStrokeCap", "android/graphics/Paint$Cap", "ROUND"),
            ("setStrokeJoin", "android/graphics/Paint$Join", "ROUND"),
        ] {
            let value = env.get_static_field(kind, value, format!("L{kind};"))?.l()?;
            env.call_method(&brush.paint, method, format!("(L{kind};)V"), &[(&value).into()])?;
        }
        Ok(brush)
    }

    fn dip(&mut self, env: &mut JNIEnv, set_color: JMethodID, color: Color) -> JniResult<jvalue> {
        if self.color != color {
            // SAFETY: setColor(int)다.
            unsafe { env.call_method_unchecked(&self.paint, set_color, VOID, &[jvalue { i: color.0 as i32 }])? };
            self.color = color;
        }
        Ok(jvalue { l: self.paint.as_raw() })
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
        env.call_method(&path, method, form, &points)?;
    }
    let kept = env.new_global_ref(&path)?;
    env.delete_local_ref(path)?;
    Ok(kept)
}

impl Tools {
    pub fn new(env: &mut JNIEnv) -> JniResult<Self> {
        let mut find = |name: &str, form: &str| env.get_method_id("android/graphics/Canvas", name, form);
        let canvas = CanvasMethods {
            round_rect: find("drawRoundRect", "(FFFFFFLandroid/graphics/Paint;)V")?,
            path: find("drawPath", "(Landroid/graphics/Path;Landroid/graphics/Paint;)V")?,
            run: find("drawTextRun", "([CIIIIFFZLandroid/graphics/Paint;)V")?,
            save: find("save", "()I")?,
            restore: find("restore", "()V")?,
            translate: find("translate", "(FF)V")?,
            scale: find("scale", "(FF)V")?,
            rotate: find("rotate", "(F)V")?,
            clip: find("clipRect", "(FFFF)Z")?,
            node: find("drawRenderNode", "(Landroid/graphics/RenderNode;)V")?,
        };
        let mut find = |name: &str, form: &str| env.get_method_id("android/graphics/RenderNode", name, form);
        let node = NodeMethods {
            begin: find("beginRecording", "(II)Landroid/graphics/RecordingCanvas;")?,
            end: find("endRecording", "()V")?,
            holds: find("hasDisplayList", "()Z")?,
            position: find("setPosition", "(IIII)Z")?,
            x: find("setTranslationX", "(F)Z")?,
            y: find("setTranslationY", "(F)Z")?,
            scale_x: find("setScaleX", "(F)Z")?,
            scale_y: find("setScaleY", "(F)Z")?,
            pivot_x: find("setPivotX", "(F)Z")?,
            pivot_y: find("setPivotY", "(F)Z")?,
            alpha: find("setAlpha", "(F)Z")?,
        };
        Ok(Self {
            fonts: Fonts::new(env)?,
            layers: HashMap::new(),
            density: 1.0,
            fill: Brush::new(env)?,
            stroke: Brush::stroke(env)?,
            raised: (Brush::new(env)?, None),
            shade: (Brush::new(env)?, None),
            icons: Icon::ALL.into_iter().map(|icon| path(env, icon)).collect::<JniResult<_>>()?,
            canvas,
            node,
            set_color: env.get_method_id("android/graphics/Paint", "setColor", "(I)V")?,
            set_stroke: env.get_method_id("android/graphics/Paint", "setStrokeWidth", "(F)V")?,
        })
    }

    pub fn set_density(&mut self, density: f32) {
        if self.density != density {
            self.density = density;
            self.raised.1 = None;
        }
    }

    fn layer(&mut self, env: &mut JNIEnv, id: LayerId) -> JniResult<&mut Layer> {
        Ok(match self.layers.entry(id.0) {
            Entry::Occupied(layer) => layer.into_mut(),
            Entry::Vacant(place) => place.insert(Layer::new(env)?),
        })
    }

    pub fn holds(&mut self, env: &mut JNIEnv, id: LayerId) -> JniResult<bool> {
        let method = self.node.holds;
        let Some(layer) = self.layers.get(&id.0) else { return Ok(false) };
        // SAFETY: hasDisplayList()는 인자가 없고 boolean을 돌려준다.
        unsafe { env.call_method_unchecked(&layer.node, method, BOOL, &[])?.z() }
    }

    /// 재고 그려 둔 것을 지워, 화면이 다음 프레임에 모두 다시 그리게 한다.
    pub fn forget(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        self.fonts.forget();
        let Some(root) = self.layers.get(&ROOT.0) else { return Ok(()) };
        env.call_method(&root.node, "discardDisplayList", "()V", &[])?.v()
    }

    /// 화면 전체를 View의 Canvas에 놓는다.
    pub fn show(&mut self, env: &mut JNIEnv, canvas: &JObject) -> JniResult<()> {
        let method = self.canvas.node;
        let node = jvalue { l: self.layer(env, ROOT)?.node.as_raw() };
        // SAFETY: drawRenderNode(RenderNode)다.
        unsafe { env.call_method_unchecked(canvas, method, VOID, &[node]) }.map(drop)
    }
}

/// 한 프레임을 그리는 동안의 [`Stage`]. 오류가 나면 그 뒤로는 아무것도 하지 않고 [`Self::finish`]가 돌려준다. 예외가 난 채로
/// JNI를 부르면 앱이 끝난다.
pub struct Hand<'a, 'e> {
    env: &'a mut JNIEnv<'e>,
    tools: &'a mut Tools,
    result: JniResult<()>,
}

impl<'a, 'e> Hand<'a, 'e> {
    pub fn new(env: &'a mut JNIEnv<'e>, tools: &'a mut Tools) -> Self {
        tools.fonts.turn();
        Self { env, tools, result: Ok(()) }
    }

    pub fn finish(self) -> JniResult<()> {
        self.result
    }

    fn run<T>(&mut self, otherwise: T, run: impl FnOnce(&mut JNIEnv, &mut Tools) -> JniResult<T>) -> T {
        if self.result.is_err() {
            return otherwise;
        }
        run(self.env, self.tools).unwrap_or_else(|e| {
            self.result = Err(e);
            otherwise
        })
    }
}

impl Ruler for Hand<'_, '_> {
    fn metrics(&mut self, face: Face) -> Metrics {
        let kind = face.style.value();
        let usual = Metrics { em: kind.size, line: kind.line, baseline: kind.size, fonts: 0 };
        self.run(usual, |env, tools| tools.fonts.metrics(env, face))
    }

    fn widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>) {
        self.run((), |env, tools| tools.fonts.widths(env, text, face, out));
        // 재지 못했어도 길이는 글과 같아야 한다.
        out.resize(text.units().len(), 0.0);
    }

    fn block(&mut self, text: &Letters, width: f32, face: Face) -> Bounds {
        let none = Bounds { height: 0.0, end: (0.0, 0.0) };
        self.run(none, |env, tools| tools.fonts.block(env, text, width, face))
    }

    fn block_letter(&mut self, text: &Letters, width: f32, face: Face, at: (f32, f32)) -> Letter {
        let none = Letter { start: 0, near: 0, hit: false };
        self.run(none, |env, tools| tools.fonts.block_letter(env, text, width, face, at))
    }

    fn block_spots(&mut self, text: &Letters, width: f32, face: Face, range: Range<usize>, out: &mut Vec<Spot>) {
        self.run((), |env, tools| tools.fonts.block_spots(env, text, width, face, range, out));
    }
}

impl Stage for Hand<'_, '_> {
    fn draw(&mut self, id: LayerId, size: (f32, f32), bleed: f32, draw: &mut dyn FnMut(&mut dyn Painter)) {
        self.run((), |env, tools| {
            let (begin, end, position, pivots) =
                (tools.node.begin, tools.node.end, tools.node.position, [tools.node.pivot_x, tools.node.pivot_y]);
            let layer = tools.layer(env, id)?;
            let (size, bleed) = ((size.0.ceil() as i32, size.1.ceil() as i32), bleed.ceil() as i32);
            if (layer.size, layer.bleed) != (size, bleed) {
                let edges = [-bleed, -bleed, size.0 + bleed, size.1 + bleed].map(|i| jvalue { i });
                // SAFETY: setPosition(int, int, int, int)이다.
                unsafe { env.call_method_unchecked(&layer.node, position, BOOL, &edges)? };
                // 축은 넓힌 범위의 왼쪽 위에서 잰다.
                let axis = layer.pose.pivot;
                for (method, at) in pivots.into_iter().zip([axis.0, axis.1]) {
                    layer.set(env, method, at + bleed as f32)?;
                }
                (layer.size, layer.bleed) = (size, bleed);
            }
            let node = layer.node.clone();
            env.with_local_frame(16, |env| {
                let whole = [size.0, size.1].map(|side| jvalue { i: (side + 2 * bleed).max(1) });
                // SAFETY: beginRecording(int, int)은 RecordingCanvas를 돌려준다.
                let canvas = unsafe { env.call_method_unchecked(&node, begin, ReturnType::Object, &whole)?.l()? };
                let mut pen = Pen { env: &mut *env, canvas: &canvas, tools, alpha: 1.0, result: Ok(()) };
                if bleed > 0 {
                    let translate = pen.tools.canvas.translate;
                    pen.call(translate, VOID, &[bleed as f32, bleed as f32].map(float));
                }
                draw(&mut pen);
                let drawn = pen.result.map_err(|e| {
                    // 예외를 지워야 기록을 끝낼 수 있고, 끝내지 않은 층에는 다시 그릴 수 없다.
                    error!("Verbatim", "layer {}: {}", id.0, super::describe(env, e));
                    Error::JavaException
                });
                // SAFETY: endRecording()은 인자와 반환값이 없다.
                let ended = unsafe { env.call_method_unchecked(&node, end, VOID, &[]) };
                drawn.and(ended.map(drop))
            })
        });
    }

    fn place(&mut self, id: LayerId, pose: Pose) {
        self.run((), |env, tools| {
            let NodeMethods { x, y, scale_x, scale_y, pivot_x, pivot_y, alpha, .. } = tools.node;
            let layer = tools.layer(env, id)?;
            let (old, bleed) = (layer.pose, layer.bleed as f32);
            for (method, was, is) in [
                (x, old.x, pose.x),
                (y, old.y, pose.y),
                (scale_x, old.scale, pose.scale),
                (scale_y, old.scale, pose.scale),
                (pivot_x, old.pivot.0 + bleed, pose.pivot.0 + bleed),
                (pivot_y, old.pivot.1 + bleed, pose.pivot.1 + bleed),
                (alpha, old.alpha, pose.alpha.clamp(0.0, 1.0)),
            ] {
                if was != is {
                    layer.set(env, method, is)?;
                }
            }
            layer.pose = Pose { alpha: pose.alpha.clamp(0.0, 1.0), ..pose };
            Ok(())
        });
    }

    fn flatten(&mut self, id: LayerId, on: bool) {
        self.run((), |env, tools| {
            let layer = tools.layer(env, id)?;
            if layer.flat != on {
                let none = JObject::null();
                let arguments = [JValue::Bool(on.into()), (&none).into()];
                let form = "(ZLandroid/graphics/Paint;)Z";
                env.call_method(&layer.node, "setUseCompositingLayer", form, &arguments)?;
                layer.flat = on;
            }
            Ok(())
        });
    }

    fn holds(&mut self, id: LayerId) -> bool {
        self.run(false, |env, tools| tools.holds(env, id))
    }

    fn remove(&mut self, id: LayerId) {
        self.tools.layers.remove(&id.0);
    }
}

const fn float(f: f32) -> jvalue {
    jvalue { f }
}

/// 층 하나를 그리는 동안의 [`Painter`].
struct Pen<'p, 'e> {
    env: &'p mut JNIEnv<'e>,
    canvas: &'p JObject<'p>,
    tools: &'p mut Tools,
    /// 지금 그리는 것의 색에 곱하는 불투명도. 텍스처를 만들지 않으려고 색마다 곱하므로, 겹친 것은 서로 비쳐 보인다.
    alpha: f32,
    result: JniResult<()>,
}

impl Pen<'_, '_> {
    /// Canvas의 메서드를 부른다. `arguments`는 그 메서드의 형식과 맞아야 한다.
    fn call(&mut self, method: JMethodID, returns: ReturnType, arguments: &[jvalue]) {
        if self.result.is_ok() {
            // SAFETY: `Tools::new`가 Canvas에서 찾은 메서드이고, 부르는 곳마다 그 형식대로 인자를 넘긴다.
            let called = unsafe { self.env.call_method_unchecked(self.canvas, method, returns, arguments) };
            self.result = called.map(drop);
        }
    }

    /// `color`로 그릴 것이 있으면 `run`을 실행한다.
    fn with(&mut self, color: Color, run: impl FnOnce(&mut Self, Color) -> JniResult<()>) {
        let color = color.fade(self.alpha);
        if self.result.is_ok()
            && color.0 >> 24 > 0
            && let Err(e) = run(self, color)
        {
            self.result = Err(e);
        }
    }

    fn round_rect(&mut self, Rect { x, y, w, h }: Rect, radius: f32, paint: jvalue) {
        let radius = radius.min(w / 2.0).min(h / 2.0).max(0.0);
        let [a, b, c, d, r] = [x, y, x + w, y + h, radius].map(float);
        self.call(self.tools.canvas.round_rect, VOID, &[a, b, c, d, r, r, paint]);
    }
}

impl Painter for Pen<'_, '_> {
    fn fill(&mut self, rect: Rect, radius: f32, color: Color) {
        self.with(color, |pen, color| {
            let paint = pen.tools.fill.dip(pen.env, pen.tools.set_color, color)?;
            pen.round_rect(rect, radius, paint);
            Ok(())
        });
    }

    fn raised(&mut self, rect: Rect, radius: f32, color: Color, shadow: Shadow) {
        let density = self.tools.density;
        // 선은 면의 바깥을 두른다.
        let edge = Rect::new(rect.x - density, rect.y - density, rect.w + 2.0 * density, rect.h + 2.0 * density);
        self.fill(edge, radius + density, shadow.edge);
        self.with(color, |pen, color| {
            let faded = Shadow { color: shadow.color.fade(pen.alpha), ..shadow };
            let (brush, set) = &mut pen.tools.raised;
            if *set != Some(faded) {
                // CSS의 흐린 폭은 표준 편차의 두 배이고, Skia의 표준 편차는 반지름의 0.57735배에 0.5를 더한 값이다.
                let radius = ((shadow.blur * density / 2.0 - 0.5) / 0.57735).max(0.01);
                let drop = JValue::Float(shadow.drop * density);
                let arguments = [JValue::Float(radius), JValue::Float(0.0), drop, JValue::Int(faded.color.0 as i32)];
                pen.env.call_method(&brush.paint, "setShadowLayer", "(FFFI)V", &arguments)?;
                *set = Some(faded);
            }
            let paint = brush.dip(pen.env, pen.tools.set_color, color)?;
            pen.round_rect(rect, radius, paint);
            Ok(())
        });
    }

    fn shade(&mut self, rect: Rect, across: bool, from: Color, to: Color) {
        // 한쪽이 투명할 수 있으므로 색을 하나로 견주지 않는다.
        self.with(Color(0xff00_0000), |pen, _| {
            let shade = (rect, across, from.fade(pen.alpha), to.fade(pen.alpha));
            let (brush, set) = &mut pen.tools.shade;
            if *set != Some(shade) {
                let (_, _, from, to) = shade;
                const GRADIENT: &str = "android/graphics/LinearGradient";
                const TILE: &str = "android/graphics/Shader$TileMode";
                let clamp = pen.env.get_static_field(TILE, "CLAMP", format!("L{TILE};"))?.l()?;
                let end = if across { (rect.x + rect.w, rect.y) } else { (rect.x, rect.y + rect.h) };
                let [a, b, c, d] = [rect.x, rect.y, end.0, end.1].map(JValue::Float);
                let colors = [from, to].map(|color| JValue::Int(color.0 as i32));
                let arguments = [a, b, c, d, colors[0], colors[1], (&clamp).into()];
                let form = "(FFFFIILandroid/graphics/Shader$TileMode;)V";
                let gradient = pen.env.new_object(GRADIENT, form, &arguments)?;
                let form = "(Landroid/graphics/Shader;)Landroid/graphics/Shader;";
                let shader = pen.env.call_method(&brush.paint, "setShader", form, &[(&gradient).into()])?.l()?;
                pen.env.delete_local_ref(shader)?;
                pen.env.delete_local_ref(gradient)?;
                pen.env.delete_local_ref(clamp)?;
                *set = Some(shade);
            }
            let paint = jvalue { l: brush.paint.as_raw() };
            pen.round_rect(rect, 0.0, paint);
            Ok(())
        });
    }

    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, turn: f32, color: Color) {
        self.with(color, |pen, color| {
            let scale = size / Icon::BOX;
            // 작게 그린 아이콘의 선이 가늘어 보이지 않게 한다. 24 dp에서 1.8, 18 dp에서 2이다.
            let width = 1.8 + (Icon::BOX - size / pen.tools.density).clamp(0.0, 12.0) / 30.0;
            let set_stroke = pen.tools.set_stroke;
            let brush = &mut pen.tools.stroke;
            if brush.stroke != width {
                // SAFETY: setStrokeWidth(float)다.
                unsafe { pen.env.call_method_unchecked(&brush.paint, set_stroke, VOID, &[float(width)])? };
                brush.stroke = width;
            }
            let paint = brush.dip(pen.env, pen.tools.set_color, color)?;
            let path = jvalue { l: pen.tools.icons[icon as usize].as_raw() };
            let CanvasMethods { save, restore, translate, rotate, scale: resize, path: draw, .. } = pen.tools.canvas;
            pen.call(save, INT, &[]);
            pen.call(translate, VOID, &[float(center.0), float(center.1)]);
            if turn != 0.0 {
                pen.call(rotate, VOID, &[float(turn)]);
            }
            pen.call(resize, VOID, &[float(scale), float(scale)]);
            pen.call(draw, VOID, &[path, paint]);
            pen.call(restore, VOID, &[]);
            Ok(())
        });
    }

    fn glyphs(&mut self, text: &Letters, range: Range<usize>, left: f32, baseline: f32, face: Face, color: Color) {
        if range.is_empty() {
            return;
        }
        self.with(color, |pen, color| {
            let mut left = left;
            for Run { range, backwards } in text.runs(range) {
                // 조각이 여럿일 수 있을 때만 폭을 재서 다음 조각의 자리를 정한다.
                let width = if text.by_system() {
                    pen.tools.fonts.run_width(pen.env, text, range.clone(), backwards, face)?
                } else {
                    0.0
                };
                let letters = pen.tools.fonts.letters(pen.env, text)?;
                let paint = pen.tools.fonts.paint(pen.env, face, color)?;
                let int = |value: usize| jvalue { i: value as i32 };
                let (start, count, whole) = (int(range.start), int(range.len()), int(text.units().len()));
                let backwards = jvalue { z: backwards.into() };
                let run = [letters, start, count, int(0), whole, float(left), float(baseline), backwards, paint];
                pen.call(pen.tools.canvas.run, VOID, &run);
                left += width;
            }
            Ok(())
        });
    }

    fn block(&mut self, text: &Letters, width: f32, at: (f32, f32), face: Face, tints: &[Tint]) {
        self.with(Color(0xff00_0000), |pen, _| {
            let tints: Vec<_> =
                tints.iter().map(|tint| Tint { color: tint.color.fade(pen.alpha), ..tint.clone() }).collect();
            let layout = pen.tools.fonts.layout(pen.env, text, width, face, Some(&tints))?;
            let CanvasMethods { save, restore, translate, .. } = pen.tools.canvas;
            pen.call(save, INT, &[]);
            pen.call(translate, VOID, &[float(at.0), float(at.1)]);
            if pen.result.is_ok() {
                pen.env.call_method(&layout, "draw", "(Landroid/graphics/Canvas;)V", &[pen.canvas.into()])?;
            }
            pen.call(restore, VOID, &[]);
            Ok(())
        });
    }

    fn posed(&mut self, pose: Pose, clip: Option<Rect>, draw: &mut dyn FnMut(&mut dyn Painter)) {
        let alpha = self.alpha;
        self.alpha *= pose.alpha.clamp(0.0, 1.0);
        if self.alpha > 0.0 {
            let CanvasMethods { save, restore, translate, scale: resize, clip: cut, .. } = self.tools.canvas;
            let (scale, (px, py)) = ((pose.scale * STEPS).round() / STEPS, pose.pivot);
            self.call(save, INT, &[]);
            self.call(translate, VOID, &[float(pose.x + px * (1.0 - scale)), float(pose.y + py * (1.0 - scale))]);
            if scale != 1.0 {
                self.call(resize, VOID, &[float(scale), float(scale)]);
            }
            if let Some(Rect { x, y, w, h }) = clip {
                self.call(cut, BOOL, &[x, y, x + w, y + h].map(float));
            }
            draw(self);
            self.call(restore, VOID, &[]);
        }
        self.alpha = alpha;
    }

    fn layer(&mut self, id: LayerId) {
        if self.result.is_ok() {
            match self.tools.layer(self.env, id) {
                Ok(layer) => {
                    let node = jvalue { l: layer.node.as_raw() };
                    self.call(self.tools.canvas.node, VOID, &[node]);
                }
                Err(e) => self.result = Err(e),
            }
        }
    }
}
