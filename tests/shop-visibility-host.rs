#[path = "../game/src/message_data.rs"]
mod message;
#[path = "../game/src/shopkeeper.rs"]
mod shopkeeper;
// Production fixed-point motion, with an independent host sine reference.
// Cardinal first-step values are exact; convergence checks allow its subunit
// difference from the runtime's interpolated SDK sine table.
mod skeleton {
    pub fn sin16(a: i16) -> i16 {
        ((a as f64 * std::f64::consts::TAU / 65536.0).sin() * 4096.0).round() as i16
    }
    pub fn cos16(a: i16) -> i16 { sin16(a.wrapping_add(0x4000)) }
}
mod titlecam {
    pub fn atan2_s16(y: i32, x: i32) -> u16 {
        ((y as f64).atan2(x as f64) * 65536.0 / std::f64::consts::TAU) as i32 as u16
    }
}
#[path = "../game/src/fixed.rs"]
mod fixed;
#[path = "../game/src/navi.rs"]
mod navi;

#[test]
fn native_pivot_fairy_moves_to_camera_not_player() {
    let mut fairy = navi::Navi::new([0, 0, 0]);
    fairy.update_shop_pivot([0, 60, 40]);
    // Initial position y12. Goal y44, z45; XZ velocity steps by5,
    // Y target half32=16, then Actor_UpdatePos integrates velocity*1.5.
    assert_eq!(fairy.pos_units(), [0, 36, 7]);
    for _ in 0..160 { fairy.update_shop_pivot([0, 60, 40]); }
    let position = fairy.pos_units();
    assert!((-6..=6).contains(&position[0]));
    assert!((42..=45).contains(&position[1]));
    assert!((34..=46).contains(&position[2]));
    assert!(fairy.visible());
    // EndInteraction restores ordinary following, rather than leaving her
    // attached permanently to the camera or hidden in the hat.
    for _ in 0..60 { fairy.update([100, 20, 100], [100, 20, 100], None); }
    assert!(fairy.pos_units()[0] > 75);
}

#[test]
fn native_player_visibility_lifetime() {
    use shopkeeper::State;
    let mut conversation = shopkeeper::Conversation::new();
    assert!(!conversation.hides_player(None));
    conversation.begin();
    assert!(conversation.hides_player(None));
    for state in [State::Greeting, State::Menu, State::Talk] {
        conversation.state = state;
        assert!(conversation.hides_player(None));
        for phase in [3, 4, 5, 6] {
            assert!(!conversation.hides_player(Some(phase)));
        }
    }
    conversation.continue_shopping_prompt();
    assert!(!conversation.hides_player(None));
    conversation.resume_menu();
    assert!(conversation.hides_player(None));
    conversation.end_shopping();
    assert!(!conversation.hides_player(None));
    assert!(conversation.active()); // Four closing updates retain actor ownership.
}
