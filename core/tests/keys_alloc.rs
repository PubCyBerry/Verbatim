//! 글자를 적는 동안에는 메모리를 할당하지 않는다.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use verbatim_core::{
    habits::Permit,
    keys::{Code, Cursor, Editor, Keys, Shared},
    record::Source,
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

#[test]
fn keys_type_without_allocating() {
    let memory = Shared::default();
    let mut keys = Keys::new(memory.clone());
    let permit = Permit::said_in_app();
    (1..=2).for_each(|id| memory.hear(&permit, Source::App, id, "받아쓰기 회의 회의록 회사 안녕하세요 좋은 아침"));
    keys.open(Editor::from_editor(0x4001, 0), "", Cursor { start: 0, end: 0, composed: -1 });
    let mut now = 0;
    let mut round = |keys: &mut Keys| {
        // 배운 낱말만 적는다. 새 낱말을 배울 때는 할당한다.
        for c in "ㅎㅗㅣㅇㅡㅣ ㅈㅗㅎㅇㅡㄴ ㅇㅏㅊㅣㅁ<<<<<<".chars() {
            let code = match c {
                ' ' => Code::Space,
                '<' => Code::Delete,
                c => Code::Char(c),
            };
            let (x, y) = keys.board().find(code).unwrap().rect.center();
            keys.down(0, x, y, now);
            keys.drag(0, x + 0.001, y, now + 20);
            keys.tick(now + 30);
            keys.up(0, x, y, now + 40);
            now += 1000;
        }
    };
    // 이어 적은 낱말은 처음 한 번만 할당한다.
    round(&mut keys);
    round(&mut keys);
    let before = COUNT.get();
    for _ in 0..50 {
        round(&mut keys);
    }
    assert_eq!(COUNT.get() - before, 0);
}
