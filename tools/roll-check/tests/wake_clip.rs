//! The wake-up beat's clip schedule, read from the retail trace: the clip and the clip frame at known cutscene frames.
use oot_roll_check::wake_clip::{pick, Clip};

#[test]
fn schedule_follows_the_retail_pointer_changes() {
    assert!(pick(7 << 12).clip == Clip::Wait1);
    assert!(pick(202 << 12).clip == Clip::Negaeri);
    assert!(pick(238 << 12).clip == Clip::Wait2);
    assert!(pick(322 << 12).clip == Clip::Okiagari);
    assert!(pick(559 << 12).clip == Clip::Wait3);
    assert!(pick(582 << 12).clip == Clip::Tatiagari);
}

#[test]
fn clips_run_one_and_a_half_frames_per_frame_as_in_the_trace() {
    // curFrame at cs7 is 1.5, at cs40 51, at cs360 (okiagari) 58.5, at cs600 (tatiagari) 28.5, at cs640 88.5.
    assert_eq!(pick(7 << 12).q12, 1 * 6144);
    assert_eq!(pick(40 << 12).q12, 34 * 6144);
    assert_eq!(pick(360 << 12).q12, 39 * 6144);
    assert_eq!(pick(600 << 12).q12, 19 * 6144);
    assert_eq!(pick(640 << 12).q12, 59 * 6144);
}

#[test]
fn select_names_the_bank_and_clamps_the_clips_that_do_not_loop() {
    use oot_roll_check::wake_clip::select;
    assert_eq!(select(100, 0, 3, 4).0, false);
    assert_eq!(select(100, 0, 3, 4).1, 3);
    assert_eq!(select(210, 0, 3, 4), (false, 4, 9 * 6144));
    assert_eq!(select(400, 0, 3, 4).1, 0);
    assert_eq!(select(400, 0, 3, 4).0, true);
    assert_eq!(select(550, 0, 3, 4).2, 229 * 6144);
    assert_eq!(select(640, 0, 3, 4), (true, 1, 362496));
    assert_eq!(select(700, 0, 3, 4), (true, 1, 109 << 12));
}
