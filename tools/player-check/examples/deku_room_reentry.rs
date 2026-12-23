//! Run with cargo run --release --example deku_room_reentry and a cooked room 2 OACT.
//! Separate process because the Room initializer clears the shared Dyna requests.
use oot_player_check::{
    actors::Oact,
    room_actors::{self, Op, Set},
    save::{codec, ActiveSceneFlags, SaveContext},
};

fn main() {
    #[repr(align(4))]
    struct Room([u8; 168]);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/scenes/ydan_room_2.oact");
    let room = Room(std::fs::read(path).unwrap().try_into().unwrap());
    let placements = Oact::new(&room.0).unwrap();
    let mut set = Set::EMPTY;
    let mut check = |flags: &ActiveSceneFlags, broken: bool, down: bool| {
        room_actors::run(Op::Init { set: &mut set, placements: &placements, flags, col: None });
        assert_eq!(set.lift.live, !broken);
        if !broken {
            assert_eq!(set.lift.flag, 0x14);
            assert_eq!(set.lift.home, [-1188, 390, 1190]);
        }
        assert!(set.ladder.live);
        assert_eq!(set.ladder.flag, 0x23);
        assert_eq!(set.ladder.phase, if down { 3 } else { 0 });
        assert_eq!(set.ladder.pos[1], if down { 280 } else { 560 });
        assert_eq!(set.ladder.request, u8::from(!broken));
    };
    for broken in [false, true] {
        for down in [false, true] {
            let mut save = SaveContext::new_game();
            save.entrance_index = 0;
            let mut flags = save.enter_scene(0).unwrap();
            check(&flags, false, false);
            flags.set_switch(0x14, broken).unwrap();
            flags.set_switch(0x23, down).unwrap();
            flags.finish_room_change();
            check(&flags, broken, down);

            // Room changes retain both switches. A fresh scene retains only the lift.
            save.manual_save_scene(0, &flags).unwrap();
            let mut bytes = [0; codec::SIZE];
            codec::encode(&save, &mut bytes).unwrap();
            let mut cold = SaveContext::new_game();
            codec::decode(&bytes, &mut cold).unwrap();
            assert_eq!(cold.open_saved_child(), Some(0));
            check(&cold.enter_scene(0).unwrap(), broken, false);

            let mut retry = SaveContext::new_game();
            retry.entrance_index = 0;
            retry.health = 0;
            assert_eq!(retry.continue_game(0, &flags), Ok(0));
            check(&retry.enter_scene(0).unwrap(), broken, false);
        }
    }
}
