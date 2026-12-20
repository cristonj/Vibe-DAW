//! Only present in the test binary. Count both allocation and destruction
//! on this test's thread without perturbing other concurrently running tests.
use super::*;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct HeapProbe;
thread_local! {
    static OPS: Cell<Option<usize>>=const {Cell::new(None)};
}
fn count() {
    let _ = OPS.try_with(|n| {
        if let Some(value) = n.get() {
            n.set(Some(value + 1))
        }
    });
}
// SAFETY: All allocations and frees are forwarded to System with unchanged
// arguments. The thread-local counter does not allocate or call the allocator.
unsafe impl GlobalAlloc for HeapProbe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }
}
#[global_allocator]
static PROBE: HeapProbe = HeapProbe;
fn check(f: impl FnOnce()) {
    OPS.set(Some(0));
    f();
    let operations = OPS.replace(None);
    assert_eq!(operations, Some(0), "heap activity on the audio path");
}

#[test]
fn changing_automation_looping_and_seeking_do_not_allocate_or_free() {
    let mut song = Project::demo();
    song.repeat = true;
    song.loop_end = 0.25;
    let mut r = Renderer::new(&song, 48_000, true);
    for edit in 0..3 {
        let mut next = song.clone();
        for target in AutomationTarget::ALL {
            let automation = &mut next.tracks[0].automation;
            if edit == 2 {
                automation.clear(target);
            } else {
                automation.lane_mut(target).points = vec![
                    AutomationPoint {
                        beat: 0.,
                        value: target.value(0.1),
                    },
                    AutomationPoint {
                        beat: 0.02,
                        value: target.value(0.9 - edit as f32 * 0.5),
                    },
                ]
                .into();
            }
        }
        let mut patch = live::Compiler::default().prepare(&song, &next, 48_000);
        check(|| {
            patch.apply(&mut r);
            r.seek(0.249);
            for _ in 0..1024 {
                std::hint::black_box(r.next().unwrap());
            }
        });
        song = next;
    }
}

#[test]
fn applying_edits_rendering_and_filling_the_device_never_touch_the_heap() {
    let mut p = Project::demo();
    p.repeat = true;
    p.loop_end = 0.25;
    let mut r = Renderer::new(&p, 48_000, true);
    for n in 0..9 {
        let mut q = p.clone();
        match n {
            0 => {
                q.tracks[0].space = 0.;
                q.tracks[0].delay = 0.;
            }
            1 => {
                q.tracks[0].delay = 0.7;
                q.tracks[1].solo = true;
            }
            2 => {
                q.tracks[0].clips[0].notes[0].pitch += 1;
                q.tracks[1].solo = false;
            }
            3 => {
                q.bpm = 30.;
                q.swing = 0.25;
            }
            4 => q.tracks.push(Track::new("Lead", Sound::Lead)),
            5 => q.tracks[0].sound = Sound::Pad,
            6 => {
                q.tracks.remove(0);
            }
            7 => q.tracks.truncate(1),
            _ => q.tracks.clear(),
        }
        let mut change = live::Compiler::default().prepare(&p, &q, 48000);
        let mut blend = live::SeekBlend::new();
        check(|| {
            blend.capture(&mut r);
            change.apply(&mut r);
            r.seek(0.249);
            let mut block = std::array::from_fn(|_| r.next().unwrap());
            blend.apply(&mut block);
            std::hint::black_box(block);
            for _ in 0..512 {
                std::hint::black_box(r.next().unwrap());
            }
        });
        assert_eq!(r.tracks.len(), q.tracks.len());
        p = q;
    }
    let (mut tx, rx) = rtrb::RingBuffer::new(4);
    let mut fill = device_writer(2, rx, Arc::new(Meter::default()));
    let mut buf = [0f32; 960];
    check(|| {
        for _ in 0..2 {
            assert!(
                tx.push(Block {
                    frames: [[0.25; 2]; BLOCK],
                    generation: 0,
                    epoch: 0,
                    beat: 1.,
                    peak: 0.25,
                    levels: [0.; MAX_TRACKS],
                    finished: false
                })
                .is_ok()
            );
        }
        fill(&mut buf);
        assert_eq!(buf[959], 0.25);
        fill(&mut buf);
        assert_eq!(buf[959], 0.);
    })
}
