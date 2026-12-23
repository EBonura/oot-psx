//! Player-owned original attention category phases. Actor category BG reads
//! the prior focus; PLAYER consumes prior hover; Attention_Update publishes
//! the next hover only after all actor callbacks. No actor/code/COL view escapes.
use crate::{
    actors::ActorSystem,
    attention::{self, ActorCache, Candidate, Selection, Snapshot, State},
    collision::Col,
    dyna_owners::{ActorOwner, CollisionSet},
};
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Projection {
    pub rotation: [[i16; 3]; 3],
    pub translation: [i32; 3],
    pub plane: u16,
}
impl Projection {
    /// Actor_ProjectPos caps reciprocal W at1, including points behind the eye.
    /// These are the actual PS1 gameplay view/projection rows, not a radius test.
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    ///
    /// `focus` and the view-space result are Q8 world lengths. Rotation rows are Q12 and the
    /// translation is whole units. The screen coordinate `x * plane / z + 160` is evaluated as one
    /// truncating integer division, like the float expression it replaces.
    fn screen(self, focus: [i32; 3]) -> Option<[i16; 2]> {
        // z below 1.0 uses a reciprocal of 1.0. PS1 view already reverses Y; equivalent to native
        // -SCREEN_HEIGHT/2.
        Some(crate::nf::actor_screen_q8(focus, &self.rotation, &self.translation, self.plane))
    }
}
/// Only numeric profile publications plus shared pool lineage. The external
/// rows are the exact current admitted native controllers, not new actor slots.
pub struct Sources<'a> {
    pub pool: &'a ActorSystem,
    pub babas: Option<&'a crate::karebaba_actor::World>,
    pub deku: Option<&'a crate::dekubaba_world::World>,
    pub stalls: Option<&'a crate::skulltula_world::World>,
    pub walls: Option<&'a crate::skullwall_world::World>,
    pub mouth: Option<&'a crate::tree_sequence::Sequence<'a>>,
    pub mouth_cache: ([i32; 3], [i32; 3]),
    pub mido: Option<&'a crate::mido::Mido>,
    pub mido_cache: ([i32; 3], [i32; 3]),
    pub props_player_q8: [i32; 3],
    /// The room's placed Gohma eggs and their larvae (En_Goma), when the room has them.
    pub eggs: Option<&'a crate::goma_eggs::Eggs>,
    pub boss: Option<&'a crate::gohma_world::World>,
}
impl<'a> Sources<'a> {
    pub fn from_controllers(
        pool: &'a ActorSystem,
        babas: Option<&'a crate::karebaba_actor::World>,
        deku: Option<&'a crate::dekubaba_world::World>,
        stalls: Option<&'a crate::skulltula_world::World>,
        walls: Option<&'a crate::skullwall_world::World>,
        mouth: Option<&'a crate::tree_sequence::Sequence<'a>>,
        mouth_cache: ([i32; 3], [i32; 3]),
        mido: Option<&'a crate::mido::Mido>,
        mido_cache: ([i32; 3], [i32; 3]),
        props_player_q8: [i32; 3],
    ) -> Self {
        Self {
            pool,
            babas,
            deku,
            stalls,
            walls,
            mouth,
            mouth_cache,
            mido,
            mido_cache,
            props_player_q8,
            eggs: None,
            boss: None,
        }
    }
}
impl Sources<'_> {
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn snapshot(&self, key: ActorOwner) -> Option<Snapshot> {
        if !self.pool.attention_owner_valid(key) {
            return None;
        }
        if key.profile == 0x003e {
            let tree = self.mouth?;
            let owner = tree.owner?;
            if owner.slot != key.slot || owner.generation != key.generation {
                return None;
            }
            return Some(Snapshot {
                owner: key,
                world: tree.mouth.pos.map(|v| v << 8),
                focus: self.pool.actor_focus(key)?,
                cached_world: self.mouth_cache.0,
                cached_player_q8: self.mouth_cache.1,
                category: 1,
                enabled: tree.mouth.attention_enabled,
                hostile: false,
                lock_disabled: false,
                range: 5,
                priority: tree.mouth.attention_priority,
                active: true,
            });
        }
        if key.profile == crate::mido::ACTOR_ID {
            let actor = self.mido?;
            if self.pool.unique_focus_owner(crate::mido::ACTOR_ID, 0)? != key {
                return None;
            }
            return Some(Snapshot {
                owner: key,
                world: actor.pos,
                focus: self.pool.actor_focus(key)?,
                cached_world: self.mido_cache.0,
                cached_player_q8: self.mido_cache.1,
                category: 4,
                enabled: true,
                hostile: false,
                lock_disabled: false,
                range: 6,
                priority: 0,
                active: true,
            });
        }
        if key.profile == crate::hintnuts::ACTOR_ID {
            return crate::hintnuts_world::snapshot(key);
        }
        if key.profile == crate::gohma::ACTOR_ID {
            let world = self.boss.filter(|w| w.owner == key)?;
            let boss = &world.boss;
            // BossGoma_PostLimbDraw publishes the lens, independently of
            // the moving body centre used for range and yaw.
            return Some(Snapshot {
                owner: key,
                world: crate::nf::raw3(boss.pos),
                focus: crate::nf::raw3(boss.focus),
                cached_world: world.attention_cache[0],
                cached_player_q8: world.attention_cache[1],
                category: 9,
                enabled: boss.attention,
                hostile: boss.hostile,
                lock_disabled: false,
                range: 2,
                priority: 0,
                active: !boss.killed,
            });
        }
        if key.profile == crate::gohma_world::EGG_ACTOR_ID {
            // En_Goma (egg or larva): ATTENTION_RANGE_3, hostile, attention off from EnGoma_SetupDie; Actor_SetFocus(20) each update.
            if let Some(boss) = self.boss {
                let i = self.pool.checked_child_index(key);
                let focus = self.pool.checked_actor_focus(key);
                let (cached_world, cached_player_q8) = *boss.brood.cached.get(i)?;
                return Some(Snapshot {
                    owner: key, world: [focus[0], focus[1] - (20 << 8), focus[2]], focus,
                    cached_world, cached_player_q8, category: 5, enabled: true,
                    hostile: true, lock_disabled: false, range: 3, priority: 0, active: true,
                });
            }
            let brood = &self.eggs?.brood;
            let i = brood.owners.iter().position(|o| *o == key)?;
            let larva = brood.larvae[i].as_ref()?;
            let world = crate::nf::raw3(larva.pos);
            return Some(Snapshot {
                owner: key,
                world,
                focus: [world[0], world[1] + (20 << 8), world[2]],
                cached_world: brood.cached[i].0,
                cached_player_q8: brood.cached[i].1,
                category: self.pool.native_enemy_category(key)?,
                enabled: !matches!(larva.act, crate::goma_eggs::Act::Die | crate::goma_eggs::Act::Dead),
                hostile: true,
                lock_disabled: false,
                range: 3,
                priority: 0,
                active: true,
            });
        }
        if key.profile == crate::skullwall::ACTOR_ID {
            let a = self.walls?.actors.iter().flatten().find(|a| a.s.owner == key)?;
            return Some(Snapshot {
                owner: key,
                world: crate::nf::raw3(a.s.pos),
                focus: crate::nf::raw3(a.s.pos),
                cached_world: crate::nf::raw3(a.cached_world),
                cached_player_q8: a.cached_player,
                category: self.pool.native_enemy_category(key)?,
                enabled: a.s.attention,
                hostile: true,
                lock_disabled: false,
                // The default attention range (3).
                range: 3,
                priority: 0,
                active: true,
            });
        }
        if key.profile == crate::skulltula::ACTOR_ID {
            let a = self.stalls?.actors.iter().flatten().find(|a| a.s.owner == key)?;
            return Some(Snapshot {
                owner: key,
                world: crate::nf::raw3(a.s.pos),
                focus: crate::nf::raw3(a.s.focus),
                cached_world: crate::nf::raw3(a.cached_world),
                cached_player_q8: a.cached_player,
                category: self.pool.native_enemy_category(key)?,
                enabled: a.s.attention,
                hostile: true,
                lock_disabled: false,
                // The default attention range (3).
                range: 3,
                priority: 0,
                active: true,
            });
        }
        if key.profile == crate::dekubaba::ACTOR_ID {
            let a = self.deku?.actors.iter().flatten().find(|a| a.s.owner == key)?;
            return Some(Snapshot {
                owner: key,
                world: crate::nf::raw3(a.s.pos),
                focus: crate::nf::raw3(a.s.focus),
                cached_world: crate::nf::raw3(a.cached_world),
                cached_player_q8: a.cached_player,
                category: self.pool.native_enemy_category(key)?,
                enabled: a.s.attention,
                hostile: a.s.attention,
                lock_disabled: false,
                range: if a.s.big { 2 } else { 1 },
                priority: 0,
                active: true,
            });
        }
        if key.profile == crate::karebaba::ACTOR_ID {
            let a = self
                .babas?
                .actors
                .iter()
                .flatten()
                .find(|a| a.owner == key)?;
            return Some(Snapshot {
                owner: key,
                world: crate::nf::raw3(a.state.pos),
                focus: crate::nf::raw3(a.focus),
                cached_world: crate::nf::raw3(a.cached_world),
                cached_player_q8: a.cached_player_q8,
                category: self.pool.native_enemy_category(key)?,
                enabled: a.attention_enabled,
                hostile: a.attention_enabled,
                lock_disabled: false,
                range: 1,
                priority: a.attention_priority,
                active: true,
            });
        }
        self.pool
            .static_attention_snapshot(key, self.props_player_q8)
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    fn fairy_enemy(&self, key: ActorOwner, lock: Option<&Snapshot>) -> Option<crate::navi::Target> {
        if !matches!(self.pool.native_enemy_category(key)?, 5 | 9) { return None; }
        // The same focus and lift as attention_arrow. Use the Player
        // publication while its actor views are live, copying only a point.
        let focus = if let Some(t) = lock.filter(|t| t.owner == key) {
            t.focus
        } else {
            self.snapshot(key)?.focus
        };
        let lift = match key.profile {
            crate::karebaba::ACTOR_ID => self.babas?.actors.iter().flatten()
                .find(|a| a.owner == key)?.state.scale * 16 / 25,
            crate::dekubaba::ACTOR_ID => self.deku?.actors.iter().flatten()
                .find(|a| a.s.owner == key)?.s.scale * 48 / 125,
            crate::gohma_world::EGG_ACTOR_ID => 26,
            _ => 0,
        };
        Some(crate::navi::Target {
            pos: [focus[0] >> 8, (focus[1] + lift) >> 8, focus[2] >> 8],
            kind: crate::navi::TargetKind::Enemy,
        })
    }
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn candidate(&self, key: ActorOwner) -> Option<Candidate> {
        let mut row = self.snapshot(key)?;
        row.priority = self.pool.attention_priority(key)?;
        let cache = ActorCache::native(row.cached_world, row.cached_player_q8);
        Some(Candidate {
            owner: key,
            category: row.category,
            active: row.active,
            enabled: row.enabled,
            hostile: row.hostile,
            lock_disabled: row.lock_disabled,
            range: row.range,
            priority: i32::from(row.priority),
            world: row.world,
            focus: row.focus,
            xyz_distance_sq: cache.xyz_distance_sq,
            yaw_towards_player: cache.yaw_towards_player,
            // Projected on demand (`Search::offer`): the callers that only resolve a key never read it.
            screen: [0, 0],
        })
    }
}
#[derive(Clone, Copy, Default)]
pub struct Runtime {
    pub player: State,
    pub hover: Selection,
    pub fairy_enemy: Option<crate::navi::Target>,
    pub target: Option<attention::Snapshot>,
    /// Gate receipt of the last Attention_Update search (`scenecheck`; `OOT_ATTENTION_PROBE`): [0] candidates offered | past the
    /// weighted distance and range << 8 | on screen << 16 | in sight << 24 (each a saturating u8); [1] the last screen position tested
    /// (x | y << 16, i16 each); [2] the player focus in whole units (x | y << 16); [3] its z | searched << 16 | a focus << 17 |
    /// in a cutscene << 18 | the searches run (wrapping) << 24.
    #[cfg(feature = "scenecheck")]
    pub probe: [u32; 4],
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    MissingGeometry,
    InvalidPublication,
}
/// This service has three real original phase operations behind ONE typed root.
/// Their loans terminate inside dispatch; Runtime holds only copied state/keys.
pub enum Call<'a, 'slots, 'data> {
    BeforeBg {
        runtime: &'a mut Runtime,
        pool: &'a mut ActorSystem,
    },
    Player {
        runtime: &'a mut Runtime,
        sources: Sources<'a>,
        projection: Projection,
        setting: attention::Setting,
        input: attention::Conditions,
        position: [i32; 3],
        shape_yaw: i16,
    },
    AfterActors {
        runtime: &'a mut Runtime,
        sources: Sources<'a>,
        projection: Projection,
        position: [i32; 3],
        shape_yaw: i16,
        player_focus: [i32; 3],
        in_cutscene: bool,
        backward: bool,
        col: &'a Col<'data>,
        dynamic: &'a CollisionSet<'a, 'slots, 'data>,
    },
}
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
pub fn dispatch(call: Call<'_, '_, '_>) -> Result<Option<ActorOwner>, Error> {
    match call {
        Call::BeforeBg { runtime, pool } => {
            if runtime
                .player
                .focus
                .map_or(false, |key| !pool.attention_owner_valid(key))
            {
                runtime.player.release();
            }
            pool.clear_attention_category_priorities(1, runtime.player.focus);
            Ok(runtime.player.focus)
        }
        Call::Player {
            runtime,
            sources,
            projection,
            setting,
            input,
            position,
            shape_yaw,
        } => {
            runtime
                .player
                .update(setting, input, runtime.hover, position, shape_yaw, |key| {
                    sources.candidate(key)
                });
            runtime.target = runtime.player.focus.and_then(|key| sources.snapshot(key));
            runtime.fairy_enemy = runtime.hover.navi.and_then(|key| sources.fairy_enemy(key, runtime.target.as_ref()));
            Ok(runtime.player.focus)
        }
        Call::AfterActors {
            runtime,
            sources,
            projection,
            position,
            shape_yaw,
            player_focus,
            in_cutscene,
            backward,
            col,
            dynamic,
        } => {
            let mut search = attention::Search::new(
                position,
                shape_yaw,
                runtime.player.focus,
                in_cutscene,
                backward,
            );
            #[cfg(feature = "scenecheck")]
            let probe = [core::cell::Cell::new(0u32), core::cell::Cell::new(0u32)];
            let unfocused = runtime.player.focus.is_none().then_some(sources.props_player_q8);
            for index in 0..12 {
                let Some(category) = search.category(index) else {
                    break;
                };
                // Streaming every original category link, no eight-candidate bank cap.
                for slot in sources.pool.category_slots(category) {
                    let Some(key) = sources.pool.attention_owner(slot) else {
                        continue;
                    };
                    if !sources.pool.attention_row_possible(key, unfocused) {
                        continue;
                    }
                    let Some(candidate) = sources.candidate(key) else {
                        continue;
                    };
                    #[cfg(not(feature = "scenecheck"))]
                    search.offer(
                        category,
                        &candidate,
                        |k| sources.pool.attention_owner_valid(k),
                        // `Projection::screen` always yields a position.
                        |candidate| projection.screen(candidate.focus).unwrap_or([0, 0]),
                        |candidate| attention_visible(candidate, player_focus, col, dynamic),
                    );
                    // The probe's closures stay one call each into named Player-image functions: a closure with a body of
                    // its own is emitted out of line in resident text, and its call into this image is an undeclared
                    // typed cold call that the overlay composer refuses.
                    #[cfg(feature = "scenecheck")]
                    {
                        probe_count(&probe[0], 0);
                        search.offer(
                            category,
                            &candidate,
                            |k| sources.pool.attention_owner_valid(k),
                            |candidate| probed_screen(&projection, candidate, &probe),
                            |candidate| probed_visible(candidate, player_focus, col, dynamic, &probe[0]),
                        );
                    }
                }
            }
            runtime.hover = search.finish(|key| sources.pool.attention_owner_valid(key));
            #[cfg(feature = "scenecheck")]
            {
                let units = player_focus.map(|n| (n / 256) as u16);
                runtime.probe = [
                    probe[0].get(),
                    probe[1].get(),
                    u32::from(units[0]) | u32::from(units[1]) << 16,
                    u32::from(units[2])
                        | u32::from(runtime.hover.searched) << 16
                        | u32::from(runtime.player.focus.is_some()) << 17
                        | u32::from(in_cutscene) << 18
                        | ((runtime.probe[3] >> 24).wrapping_add(1) & 0xFF) << 24,
                ];
            }
            runtime.target = runtime.player.focus.and_then(|key| sources.snapshot(key));
            Ok(runtime.player.focus)
        }
    }
}

/// One more in the saturating u8 at bit `shift` of a probe word (`Runtime::probe`).
#[cfg(feature = "scenecheck")]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
fn probe_count(word: &core::cell::Cell<u32>, shift: u32) {
    let value = word.get();
    if (value >> shift) & 0xFF != 0xFF {
        word.set(value + (1 << shift));
    }
}

/// `Projection::screen` with the probe's screen counts and last position (`Runtime::probe` words 0 and 1).
#[cfg(feature = "scenecheck")]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
fn probed_screen(
    projection: &Projection,
    candidate: &Candidate,
    probe: &[core::cell::Cell<u32>; 2],
) -> [i16; 2] {
    // `Projection::screen` always yields a position.
    let screen = projection.screen(candidate.focus).unwrap_or([0, 0]);
    probe_count(&probe[0], 8);
    probe[1].set(u32::from(screen[0] as u16) | u32::from(screen[1] as u16) << 16);
    if screen[0] > -20 && screen[0] < 340 && screen[1] > -160 && screen[1] < 400 {
        probe_count(&probe[0], 16);
    }
    screen
}

/// `attention_visible` with the probe's in-sight count (`Runtime::probe` word 0).
#[cfg(feature = "scenecheck")]
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
fn probed_visible(
    candidate: &Candidate,
    player_focus: [i32; 3],
    col: &Col<'_>,
    dynamic: &CollisionSet<'_, '_, '_>,
    probe: &core::cell::Cell<u32>,
) -> bool {
    let seen = attention_visible(candidate, player_focus, col, dynamic);
    if seen {
        probe_count(probe, 24);
    }
    seen
}

/// Synchronous original Attention_Update LOS. This named graph belongs to the
/// admitted Player engine; an anonymous closure must not escape to resident
/// text merely because its Rust-generated input section has a different name.
/// The same static and registered geometry loan is queried exactly once.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_player.text")]
fn attention_visible(
    candidate: &Candidate,
    player_focus: [i32; 3],
    col: &Col<'_>,
    dynamic: &CollisionSet<'_, '_, '_>,
) -> bool {
    // Whole units, truncated toward zero like the float cast.
    let a = player_focus.map(|n| n / 256);
    let b = candidate.focus.map(|n| n / 256);
    dynamic
        .attention_line(col, a, b)
        .map_or(true, |hit| hit.ignored_by_projectiles)
}
