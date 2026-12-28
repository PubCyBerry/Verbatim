//! 글이 움직이는 동안 프레임마다 메모리를 할당하지 않는다.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    hint::black_box,
    time::Duration,
};

use verbatim_core::{
    flow::{Align, Block, Part, Story, Text, View},
    paint::{Bounds, Face, Han, Letter, Letters, Metrics, Ruler, Spot, Style},
    words::tokens,
};

struct Counting;

thread_local! {
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: 받은 인자를 그대로 System에 넘긴다.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNT.with(|count| count.set(count.get() + 1));
        // SAFETY: 부른 쪽이 GlobalAlloc::alloc의 조건을 지킨다.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: pointer는 위의 alloc이 System에서 받은 것이다.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

struct Even;

impl Ruler for Even {
    fn metrics(&mut self, _: Face) -> Metrics {
        Metrics { em: 20.0, line: 32.0, baseline: 22.0, fonts: 0 }
    }

    fn widths(&mut self, text: &Letters, _: Face, out: &mut Vec<f32>) {
        out.resize(text.units().len(), 12.0);
    }

    fn block(&mut self, _: &Letters, _: f32, _: Face) -> Bounds {
        Bounds { height: 32.0, end: (0.0, 0.0) }
    }

    fn block_letter(&mut self, _: &Letters, _: f32, _: Face, _: (f32, f32)) -> Letter {
        Letter { start: 0, near: 0, hit: false }
    }

    fn block_spots(&mut self, _: &Letters, _: f32, _: Face, _: std::ops::Range<usize>, _: &mut Vec<Spot>) {}
}

#[test]
fn frames_are_drawn_without_allocating() {
    let blocks = |refined: bool| {
        let block = |i: i32| {
            let text =
                if refined { "내일 회의는 4시에 해요" } else { "음, 내일 회의는 네 시에 해요" };
            let removed = refined.then(|| vec!["음".to_owned()]);
            let part = Part { key: (i, 0), tokens: tokens(text, &[]), removed, pending: false, fresh: true };
            Block { text: Text::new(vec![part]), gap: 20.0, han: Han::System, side: Align::Start(0.0) }
        };
        (0..20).map(block).collect::<Vec<_>>()
    };
    let face = Face::new(Style::Prose);
    let view = View { top: 0.0, height: 600.0, above: 0.0, below: 0.0, at_end: false };
    let mut story = Story::new();
    story.show(blocks(false), &mut Even, face, 320.0, view, Duration::ZERO);
    story.show(blocks(true), &mut Even, face, 320.0, view, Duration::from_secs(1));

    let before = COUNT.get();
    let mut pieces = 0;
    for ms in 1000..1600 {
        let now = Duration::from_millis(ms);
        story.draw(now, 0.0, 600.0, |_, piece| {
            black_box(&piece);
            pieces += 1;
        });
        black_box((story.moves(now), story.caret(now), story.paragraphs(now).count()));
    }
    assert_eq!(COUNT.get(), before);
    assert!(pieces > 10_000);
}
