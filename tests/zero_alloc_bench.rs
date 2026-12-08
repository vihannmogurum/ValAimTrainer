use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use glam::Vec3;
use val_aim_trainer::analytics::RunTelemetryRecorder;
use val_aim_trainer::config::GameConfig;
use val_aim_trainer::input::ActionInputState;
use val_aim_trainer::sim::bot_ai::RankTierBand;
use val_aim_trainer::sim::scenarios::{AngleHoldPreset, DrillKind, DrillSession};
use val_aim_trainer::sim::weapons::{ArmorRule, WeaponId};

struct CountingAllocator;

static COUNT_ACTIVE: AtomicBool = AtomicBool::new(false);
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNT_ACTIVE.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNT_ACTIVE.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[test]
fn ten_thousand_sim_ticks_perform_zero_heap_allocations() {
    let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
    let mut session = DrillSession::new(
        DrillKind::AngleHold(AngleHoldPreset::MidAngle18m),
        RankTierBand::Radiant,
        WeaponId::Vandal,
        ArmorRule::Standard150,
        101,
        120.0,
        &cfg,
    );

    let mut rec = RunTelemetryRecorder::new(10_500, 1024);

    // Warm one tick before arming counter, then run 10,000 ticks with movement + firing + AI FSM + replay recording.
    let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);
    let ev0 = session.step_tick(ActionInputState::default(), 0.0, basis, &cfg);
    rec.record_tick(&session, 0.0, 0.0, basis.0, &ev0);

    ALLOC_COUNT.store(0, Ordering::SeqCst);
    COUNT_ACTIVE.store(true, Ordering::SeqCst);

    for tick in 0..10_000_u64 {
        let input = ActionInputState {
            move_left: (tick / 20) % 2 == 0,
            move_right: (tick / 20) % 2 == 1,
            fire_held: tick % 14 == 0,
            fire_just_pressed: tick % 14 == 0,
            ..Default::default()
        };
        let ev = session.step_tick(input, 0.0, basis, &cfg);
        rec.record_tick(&session, 0.0, 0.0, basis.0, &ev);
    }

    COUNT_ACTIVE.store(false, Ordering::SeqCst);
    let allocs = ALLOC_COUNT.load(Ordering::SeqCst);
    assert_eq!(
        allocs, 0,
        "expected ZERO heap allocations over 10,000 simulation ticks, observed {allocs}"
    );
}
