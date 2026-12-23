//! Copied original actor profile/slot/generation identity; no retained views.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct ActorOwner { pub profile: u16, pub slot: u8, pub generation: u32 }
