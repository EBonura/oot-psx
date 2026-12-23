# oot-psx -- a bring-your-own-ROM Ocarina of Time renderer for the
# PlayStation 1, built on the PSoXide Rust SDK (pinned in components.lock.json
# and materialised into .psoxide/). A plain `cargo build --release` already produces a
# PSX-EXE (see .cargo/config.toml + build.rs); these targets add the
# decomp fetch, asset extraction, and disc packing.

ROOT     := $(CURDIR)
GAME     := $(ROOT)/game
PSOXIDE  := $(ROOT)/.psoxide
MKISOPSX := $(PSOXIDE)/tools/mkisopsx
SDK_REV  := $(shell sed -n 's/.*"revision": "\([0-9a-f]*\)".*/\1/p' $(ROOT)/components.lock.json | head -1)
TARGET   := mipsel-sony-psx
DIST     := $(ROOT)/dist
OUT      ?= $(DIST)/oot-psx.bin

# Where `make install` drops a playable disc so you can boot it from the PSoXide
# game library. Each game is a folder holding matching <name>.bin / <name>.cue.
# Override the folder via the environment or on the command line, e.g.
#   export GAMES_DIR="$$HOME/Downloads/games"   (or)   make install GAMES_DIR=...
GAMES_DIR ?= $(HOME)/Downloads/ps1 games
GAME_NAME ?= Ocarina of Time (oot-psx)
# The crate lives under game/ so its PSX-target .cargo/config can't leak onto
# the host tools (mkisopsx, hazard-patch) built from .psoxide/.
EXE      := $(GAME)/target/$(TARGET)/release/oot-psx.exe
FEATURES ?=
SLOTKIT_COMMA := ,
CASTGEAR := $(filter castgear,$(subst $(SLOTKIT_COMMA), ,$(FEATURES)))
PAUSEMEM := $(filter pausemem,$(subst $(SLOTKIT_COMMA), ,$(FEATURES)))
# A private staged bank, if supplied, must feed both copies of the weapon.
SWORD_BANK ?= $(ROOT)/data/sword.swb
GUARD_STAB := $(filter guard-stab moving-guard,$(subst $(SLOTKIT_COMMA), ,$(FEATURES)))
MOVING_GUARD := $(filter moving-guard,$(subst $(SLOTKIT_COMMA), ,$(FEATURES)))
# Keep opt-in and ordinary cooks separate. Never recook over an externally staged bank.
COOKED_GUARD_BANK := $(ROOT)/data/$(if $(GUARD_STAB),guard8,guard).skm
GUARD_BANK ?= $(COOKED_GUARD_BANK)
CASTGEAR_BANKS = $(if $(CASTGEAR),"$(SWORD_BANK)" "$(ROOT)/data/deku-shield.dsb" "$(ROOT)/data/sling.slb")
SLOTKIT := $(filter slotkit,$(subst $(SLOTKIT_COMMA), ,$(FEATURES)))
# Pair each ten-part kit with its room when four parts live in the room slot.
KIT_ARGS = $(if $(SLOTKIT),--slot-kit --texel-tail "$(DIST)/pak/room_$(1).psxc" "$(DIST)/pak/room_$(2).psxc" "$(ROOT)/data/rooms/ydan_room_$(3).prm",--bundle --texel-tail "$(DIST)/pak/room_$(1).psxc")
SLINGSHOT_ARGS = $(call KIT_ARGS,252,162,2)
COMPASS_ARGS = $(call KIT_ARGS,254,170,10)
# Supplied by the supported SAME-final-link publisher, never generated locally.
# Chunks are transport IDs; published SDK module IDs remain independent.
ACTOR_FOREST_PACKAGE ?=
ACTOR_SHOP_PACKAGE ?=
# Mode ID2 is distinct from its WORLD transport chunk126.
ACTOR_MODE_PACKAGE ?=
# Original Player gameplay owner ID5 uses WORLD chunk129.
ACTOR_BOX_PACKAGE ?=
ACTOR_PLAYER_PACKAGE ?=
# Original Bg_Treemouth003E: module8, WORLD133.
ACTOR_TREEMOUTH_PACKAGE ?=
# Original En_Karebaba00C7: module6, WORLD130, actual slot7.
ACTOR_KAREBABA_PACKAGE ?=
# Gameplay camera module11, WORLD139.
ACTOR_COLLISION_ENGINE_PACKAGE ?=
ACTOR_PLAYER_ACTION_PACKAGE ?=
ACTOR_HUD_PACKAGE ?=
# Deku Tree room actors: module1, WORLD125 (the floor web first).
ACTOR_DUNGEON_PACKAGE ?=
# Deku Tree Skulltula owner (En_St): module3, WORLD127.
ACTOR_SKULLTULA_PACKAGE ?=
# Deku Tree Skullwalltula owner (En_Sw): module4, WORLD128.
ACTOR_SKULLWALL_PACKAGE ?=
# Deku Tree Door_Shutter owner (tree_door): module15, WORLD145.
ACTOR_DOOR_PACKAGE ?=
# Gohma owner (Boss_Goma, En_Goma, heart and warp): module16, WORLD146.
ACTOR_GOHMA_PACKAGE ?=
# Nightmare owner (the new game's Hyrule Field beat): module17, WORLD225.
ACTOR_NIGHTMARE_PACKAGE ?=
# Puzzles owner (room puzzle actors): module19, WORLD233.
ACTOR_PUZZLES_PACKAGE ?=
# Arrow owner (Navi's hover arrow, Attention_Draw): module20, WORLD141 (just after the Camera's 139 and the Sword's 140: one read loads them, the Camera's first).
ACTOR_ARROW_PACKAGE ?=
# Pause owner (the pause menu, scene_actors/pause.rs): module22, WORLD147; installed after the HUD owner and kept all play.
ACTOR_PAUSE_PACKAGE ?=
# Lift owner (lifting and throwing in Kokiri Forest, lift.rs): module21, WORLD134.
ACTOR_LIFT_PACKAGE ?=
# Villager owner (the Kokiri villagers' fade, look, blink and pose, villager.rs): module23, WORLD135, read after the Lift's 134.
ACTOR_VILLAGER_PACKAGE ?=
# Sword owner (the sword's frame: the swing and its recovery, the combos, the charge and the spins, the jump slash and its motion (sword.rs), and the Camera image's overflow: the greeting, the ending and the reticle; read with the Camera owner and installed right after it): module25, WORLD140.
ACTOR_SWORD_PACKAGE ?=
# World owner (Kokiri Forest's hidden rupees, Navi's text spots, cuttable signs and rolling boulder (actors/world.rs, wonder.rs, kanban.rs, goroiwa.rs), read with the Camera and Arrow owners and installed after them in rooms 0 and 2): module24, WORLD142.
ACTOR_WORLD_PACKAGE ?=
# Room owner (a Deku Tree room's moving actors, room_actors.rs): module26, WORLD150; installed with the rooms that place them.
ACTOR_ROOM_PACKAGE ?=
# Dive owner (Link's dive, player_dive.rs): module27, WORLD151; installed in the rooms whose bundle has the dive clips.
ACTOR_DIVE_PACKAGE ?=
# Prologue owner (the new game's prologue beats: the sleep narration, the flight over Kokiri Forest, Navi waking Link; scene_actors/prologue.rs): module28, WORLD114; installed for one beat.
ACTOR_PROLOGUE_PACKAGE ?=
# Eggs owner (the Gohma eggs Deku Tree room 7 places, goma.rs as goma_eggs; scene_actors/eggs.rs): module29, WORLD119; installed in room 7.
ACTOR_EGGS_PACKAGE ?=
# Story owner (the creation story's own actors, story.rs): module30, WORLD116; installed in the cutscene map, Gerudo Valley and Death Mountain Trail.
ACTOR_STORY_PACKAGE ?=
# The creation story's own parts of the cutscene map's bundle (story.rs PART_*), in that order.
STORY_269 = "$(ROOT)/data/horse_ganon_gallop.prmk" "$(ROOT)/data/actors/ganondorf_ride.skm" "$(ROOT)/data/actors/story_fire.prm" "$(ROOT)/data/actors/ganon_mant.prm" \
	"$(ROOT)/data/actors/god_lgt_aura_din.prm" "$(ROOT)/data/actors/god_lgt_aura_nayru.prm" "$(ROOT)/data/actors/triforce.prm" \
	"$(ROOT)/data/actors/triforce_column.prm" "$(ROOT)/data/actors/blue_rain.prm" "$(ROOT)/data/actors/fire_ball.prm" "$(ROOT)/data/actors/light_ring.prm" "$(ROOT)/data/actors/crystal_light.prm"
STORY_270 = "$(ROOT)/data/actors/valley_bridge_sides.prm" "$(ROOT)/data/actors/din_rock.prm"
STORY_271 = "$(ROOT)/data/actors/god_lgt_aura_nayru.prm" "$(ROOT)/data/actors/trail_cloud_ring.prm" "$(ROOT)/data/actors/light_ring.prm"
# Ocarina owner (free play on the Fairy Ocarina, scene_actors/ocarina.rs): module31, WORLD160; installed into the free workspace while Link plays.
# Packed beside the other owners (stage scripts that predate it name only the Eggs owner).
ACTOR_OCARINA_PACKAGE ?= $(if $(ACTOR_EGGS_PACKAGE),$(dir $(ACTOR_EGGS_PACKAGE))ocarina.pak,)
ACTOR_CAMERA_PACKAGE ?=
# Original Demo_Tre_Lgt code146, cooked geometry137 and curve138 (its code moved from 136 to 146: 136 is the collision engine's now, 142 the World owner's).
ACTOR_TREASURE_LIGHT_PACKAGE ?=
ACTOR_TREASURE_LIGHT_GEOMETRY ?=
ACTOR_TREASURE_LIGHT_CURVE ?=
ACTOR_RUNTIME_EXE ?=
# Compute from actual published image sizes and final ELF arena bounds through
# scene_actors/layout.rs. Includes both images and native signed-window slack.
ACTOR_CODE_CAPACITY_BYTES ?=
# The same for the Deku Tree and Gohma's lair (Class::Tree): the workspace is sized per scene class (scene_actors::layout).
ACTOR_TREE_CODE_CAPACITY_BYTES ?=
# The two sizes as a chunk (layout::TABLE_CHUNK 232), written by runtime-capacity next to the owner packages.
ACTOR_CAPACITY_TABLE ?=
# The room packed as chunk 3 (Kokiri room 0). `make pack ROOM0=data/rooms/ydan_room_0.prm`
# swaps in another scene's mesh for the culling tours.
ROOM0    ?= $(ROOT)/data/rooms/spot04_room_0.prm
# The En_Ko lines after the first talk (INFTABLE_1E, 22, 24, 26, 28, B7) and with the Kokiri Emerald (EnKo_GetTextIdChild,
# game/src/ko_text.rs). The EVENTCHKINF_40 lines (Zelda's Letter) are not cooked: nothing in the port sets that flag.
# The Kokiri shelf's descriptions and buy prompts (z_en_girla.c sShopItemEntries, in sShopkeeperStores order after the shield) and 0x84.
SHOP_TEXT_IDS := 00b2 007f 00a2 0087 00a1 0088 00df 00de 00a0 008a 00c1 009b 00ac 0095 0084
SHOP_TEXT_FILES = keeper_hello.omsg keeper_menu.omsg keeper_talk.omsg shield_009f.omsg shield_0089.omsg shield_0085.omsg shield_0086.omsg \
	shield_004c.omsg shield_006b.omsg nut_0034.omsg stick_0037.omsg chest_00dc.omsg $(foreach id,$(SHOP_TEXT_IDS),shop_$(id).omsg) \
	$(SHOP_KO_TEXT_FILES) $(NAVI_HINT_TEXT_FILES)
KO_LATER_IDS := 0x1006 0x1009 0x100B 0x100D 0x1019 0x10D8 0x1042 0x1043 0x1044 0x10D9
KO_LATER_TEXT_FILES := $(foreach id,$(KO_LATER_IDS),msg_$(id).omsg)
# Navi's C-up hints in the overworld (gOverworldNaviQuestHints, game/src/navi.rs `quest_hint`): before the Deku Tree opens, before he is
# cleared, and after (the Weird Egg line is as far as the port's flags reach).
NAVI_HINT_IDS := 0x140 0x141 0x142
NAVI_HINT_TEXT_FILES := $(foreach id,$(NAVI_HINT_IDS),msg_$(id).omsg)
# The Kokiri Shop's pack (chunk 243) also holds what a talk there opens from the kit's texts: the girl's lines (En_Ko type 10,
# EnKo_GetTextIdChild: 0x103D, 0x104C with the Kokiri Emerald) and Navi's hints (the shop's hint file is the overworld's), so the shop
# reads its one pack and not the Forest kit's (chunk 29).
SHOP_KO_TEXT_FILES := msg_0x103D.omsg msg_0x104C.omsg
# Saria (En_Sa, EnSa_GetTextId in z_en_sa.c): the greeting (also gKokiriForestSariaGreetingCs's line), after it, once Mido has turned
# Link away, and with the Kokiri Emerald.
SARIA_IDS := 0x1001 0x1002 0x1003 0x1031 0x1032 0x1047 0x1048
SARIA_TEXT_FILES := $(foreach id,$(SARIA_IDS),msg_$(id).omsg)
# The Great Deku Tree's ending in Kokiri Forest (spot04 scene layers 5, 4 and 6: gKokiriForestKokiriEmeraldPart1Cs, Part7Cs, Part9Cs):
# every CS_CMD_TEXT line of the three scripts, the choice's other answer (0x1026) and the Emerald's item text (0x80).
ENDING_IDS := 0x1024 0x1091 0x1092 0x1026 0x1027 0x1088 0x1089 0x1029 0x1093 0x80 0x102A 0x102B 0x102C
# The creation story between the ending's Kokiri parts (the cutscene map's layers 5, 4 and 6, Gerudo Valley's 5 and 4, Death Mountain
# Trail's 4: gCutsceneMapKokiriEmeraldPart2Cs, Part3Cs, Part8Cs, gGerudoValleyKokiriEmeraldPart4Cs, Part5Cs, gDMTKokiriEmeraldPart6Cs):
# every CS_CMD_TEXT line. Those scenes run the Forest kit, so they ride its text pack.
ENDING_IDS += 0x107E 0x107F 0x1080 0x1081 0x1082 0x1083 0x1084 0x1085 0x1086 0x1087 0x108A 0x108B 0x108C 0x108D
ENDING_TEXT_FILES := $(foreach id,$(ENDING_IDS),msg_$(id).omsg)
# Saria's farewell on the bridge (gLostWoodsFairyOcarinaCs, spot10 layer 4): every CS_CMD_TEXT line, the Fairy Ocarina's item text (0x4A)
# among them. Lost Woods runs the Forest kit, so they ride its text pack.
FAREWELL_IDS := 0x1011 0x1094 0x1012 0x1013 0x4A 0x1014
FAREWELL_TEXT_FILES := $(foreach id,$(FAREWELL_IDS),msg_$(id).omsg)
# The Kokiri houses' En_Ko for the child Link (EnKo_GetTextIdChild, EnKo_CanSpawn): the twin (type 9, 0x103C) and the Know-It-All
# Brothers of types 7 and 11 (0x1035, 0x103E: two-choice texts EnKo_UpdateTalkState continues with 0x1036/0x1037 and 0x103F/0x1040).
# Type 8's 0x1038 is a three-choice text (control 0x1C) continuing with 0x1039, 0x103A, 0x103B by choiceIndex (EnKo_UpdateTalkState).
HOUSE_KO_IDS := 0x1035 0x1036 0x1037 0x1038 0x1039 0x103A 0x103B 0x103C 0x103E 0x103F 0x1040
# Link's House: the En_Wonder_Talk2 spot (params 0x8ABF) opens 0x22A, the records board with the save's current Gold Skulltula token count.
HOUSE_KO_IDS += 0x22A
# Post-Emerald twin (EnKo_GetTextIdChild) and Mido at home.
HOUSE_KO_IDS += 0x104B 0x1046 0x1028
# The Kokiri Shop's girl (En_Ko type 10, EnKo_GetTextIdChild): 0x103D, 0x104C with the Kokiri Emerald. Without them her talk found no text.
HOUSE_KO_IDS += 0x103D 0x104C
HOUSE_KO_TEXT_FILES := $(foreach id,$(HOUSE_KO_IDS),msg_$(id).omsg)
# The Forest kit's text pack (chunk 29, game/src/text_pack.rs): the OMSG files under data/text that a talk opens (Kokiri Forest's signs and directional signposts,
# En_Wonder_Talk2, the Gossip Stone's clock text 0x71B1 (a sword hit, `game/src/gossip.rs`), the En_Ko lines, Mido, the sword chest, Navi's hints). The text id comes from each file's header.
# En_A_Obj arrow signposts in spot00_play_room_0. The Field uses the Forest text pack.
FIELD_SIGN_IDS := 0x305 0x30C 0x315 0x317 0x319 0x339 0x33A
MIDO_TEXT_IDS := 102F 1030 1033 1034 1045
HOUSE_TEXT_FILES := $(HOUSE_KO_TEXT_FILES) $(NAVI_HINT_TEXT_FILES) msg_0x1047.omsg msg_0x1048.omsg
GAMEPLAY_TEXT_FILES := msg_0x609.omsg $(foreach id,$(MIDO_TEXT_IDS),msg_0x$(id).omsg) msg_0xA4.omsg msg_0x312.omsg msg_0x341.omsg \
  msg_0x31F.omsg msg_0x336.omsg msg_0x338.omsg msg_0x340.omsg msg_0x337.omsg msg_0x320.omsg msg_0x345.omsg msg_0x218.omsg msg_0x71B1.omsg \
  msg_0x1004.omsg msg_0x1005.omsg msg_0x1007.omsg msg_0x1008.omsg msg_0x100A.omsg msg_0x100C.omsg msg_0x100E.omsg msg_0x10D7.omsg \
  msg_0x33D.omsg msg_0x343.omsg msg_0x310.omsg msg_0x33C.omsg msg_0x314.omsg msg_0x33F.omsg msg_0x31E.omsg msg_0x33E.omsg \
  $(foreach id,$(FIELD_SIGN_IDS),msg_$(id).omsg) \
  $(KO_LATER_TEXT_FILES) $(NAVI_HINT_TEXT_FILES) $(SARIA_TEXT_FILES) $(ENDING_TEXT_FILES) $(FAREWELL_TEXT_FILES)
CARGO_FEATURE_ARGS := $(if $(strip $(FEATURES)),--features "$(FEATURES)",)

# OoT decompilation (only segments.csv, for DMA file names). Build-time only.
DECOMP   := $(ROOT)/third_party/oot
SEGMENTS := $(DECOMP)/baseroms/ntsc-1.2/segments.csv
# Your ROM. NOT in the repo. Override with `make extract ROM=/path/to/oot.z64`.
ROM      ?= $(ROOT)/rom/baserom.z64
# The all-Rust asset extractor (host tool) and the room it extracts.
EXTRACTOR   := $(ROOT)/tools/oot-extract
EXTRACT_BIN := $(EXTRACTOR)/target/release/oot-extract
SEED_DROP ?= $(ROOT)/data/actors/seed_drop.prm
# The extractor rebuilds itself when any of its sources changed (a stale binary once wrote the climb clips into the Forest ledge banks).
$(EXTRACT_BIN): $(wildcard $(EXTRACTOR)/src/*.rs $(EXTRACTOR)/src/*/*.rs) $(EXTRACTOR)/Cargo.toml $(EXTRACTOR)/Cargo.lock
	cd $(EXTRACTOR) && cargo build --release
ROOM        ?= spot04_room_0
# Scene name derived from the room (ydan_room_0 -> ydan_scene), for COL/TRN.
SCENE       := $(shell echo $(ROOM) | sed 's/_room_[0-9]*$$/_scene/')

.PHONY: help components decomp build disc pack arena-check newgame-gate audio-gate install run modeltest extract shield-extract guard-extract hurt-extract focus-extract ledge-extract kokiri-shop-extract keeper-extract mouth-extract bank-extract pause-extract chest-light-extract ydan-extract nut-extract st-extract ydan-boss-extract pack-assets chunk-cp-test clean pgo-collect actor-code-inputs

help:
	@echo "oot-psx targets:"
	@echo "  make components - materialise the pinned SDK + engine into .psoxide/"
	@echo "  make decomp     - fetch the pinned zeldaret/oot decomp (build-time dep)"
	@echo "  make build      - build the PSX-EXE  -> $(EXE)"
	@echo "  make disc       - build + pack a burnable .bin/.cue into dist/"
	@echo "  make pack       - pack EXE (default: the built game) into OUT with the WORLD.PAK"
	@echo "  make pgo-collect - regenerate pgo/oot.prof from a headless run (FRONTEND=...)"
	@echo "  make install    - build + install the disc into the PSoXide game"
	@echo "                    library ($(GAMES_DIR))"
	@echo "  make run        - alias for install (build + drop in the library)"
	@echo "  make modeltest  - build + install the model-debug scene (orbit a"
	@echo "                    model with a reference grid + RGB axes)"
	@echo "  make extract    - extract a room (Rust) -> data/rooms/ (ROOM=$(ROOM))"
	@echo "  make clean      - remove build output"
	@echo ""
	@echo "  Drop your OoT NTSC 1.2 ROM at rom/baserom.z64 (never committed)."

# The SDK + engine crates and host tools, at the revisions in components.lock.json
# (materialised into the git-ignored .psoxide/ by psoxide-components, installed
# from the pinned SDK revision if it is not on PATH).
components:
	@command -v psoxide-components >/dev/null || cargo install --locked --git https://github.com/EBonura/PSoXide --rev $(SDK_REV) psoxide-link
	mkdir -p $(PSOXIDE)
	psoxide-components --root $(PSOXIDE) --lock $(ROOT)/components.lock.json

# The decomp is large and is only needed to extract assets, so it's fetched on
# demand, one commit deep, at the commit in tools/qualified/decomp-pin.sh.
decomp:
	@$(ROOT)/tools/qualified/decomp-pin.sh fetch

# The SDK's psoxide-pgo drives every build: it runs cargo, then the post-link
# hazard patch, scan and stack guard, and applies the committed sample profile
# (pgo/oot.prof) when there is one. The normal Kokiri profile uses portable
# function/code-hash binding; the main root is excluded. nopgso preserves the
# scratch guard while recovering room performance. Compare new profiles and
# variants under the same scratch guard and cold semantic journeys.
PGO         = cargo run -q --release --locked --manifest-path "$(PSOXIDE)/Cargo.toml" -p psoxide-pgo --
PGO_PROFILE := $(ROOT)/pgo/oot.prof
PGO_VARIANT ?= nopgso
GAME_CARGO   = build --release $(CARGO_FEATURE_ARGS)
PGO_APPLY    = $(if $(wildcard $(PGO_PROFILE)),--profile "$(PGO_PROFILE)" --variant "$(PGO_VARIANT)",--variant off)
# The training build: gameplay with the front end and prologue skipped.
PGO_TRAIN_CARGO = build --release --features "skipfront skipprologue"
# Built from emulator.lock.json by tools/qualified/pinned-emulator.sh.
FRONTEND    ?= $(ROOT)/.psoxide-emulator/current/frontend
# Port-1 poll windows (gameplay ticks, past the loads) of the training route.
TRAIN_POLLS  ?= 60..400

build:
	$(PGO) apply --crate $(GAME) $(PGO_APPLY) -- $(GAME_CARGO)
	@echo "EXE -> $(EXE)"

# Regenerate pgo/oot.prof: replay Link running through Kokiri Forest headless.
pgo-collect:
	@mkdir -p $(ROOT)/pgo
	$(PGO) collect --crate $(GAME) --frontend "$(FRONTEND)" \
		--polls $(TRAIN_POLLS) --launch-arg --hold-forward \
		--pack 'make -C "$(ROOT)" pack EXE="$$PSOXIDE_PGO_EXE" OUT="$$PSOXIDE_PGO_DISC"' \
		--out "$(PGO_PROFILE)" -- $(PGO_TRAIN_CARGO)

disc: build pack
	@echo "DISC -> $(DIST)/oot-psx.cue"

# The loader arena (game/src/loader.rs ARENA_WORDS) must hold the largest set of
# chunks that is live at once: the Kokiri bundle plus the nightmare beat's chunks
# (whole sectors, as `loader::load` checks them). A miss is not a link error: the
# guest dies in `stream` with a black screen mid New Game. Fails `make pack`.
# Peaks: nightmare = early bundle (3 4 5 6 7) + field/horses/riders
# (0 8 9 10 11 12); sleep beat = bundle + Link's House background with its VR box (17) and pot (28);
# title = field 0, title pack 16, Epona 1, adult Link 2, skybox 15.
actor-code-inputs:
	@test -n "$(ACTOR_TREASURE_LIGHT_PACKAGE)" -a -s "$(ACTOR_TREASURE_LIGHT_PACKAGE)" || { echo "pack: finalized Demo_Tre_Lgt code required"; exit 1; }
	@test -n "$(ACTOR_TREASURE_LIGHT_GEOMETRY)" -a -s "$(ACTOR_TREASURE_LIGHT_GEOMETRY)" || { echo "pack: original chest light geometry required"; exit 1; }
	@test -n "$(ACTOR_TREASURE_LIGHT_CURVE)" -a -s "$(ACTOR_TREASURE_LIGHT_CURVE)" || { echo "pack: original chest light curve required"; exit 1; }
	@test -n "$(ACTOR_COLLISION_ENGINE_PACKAGE)" -a -s "$(ACTOR_COLLISION_ENGINE_PACKAGE)" || { echo "pack: finalized shared collision engine required"; exit 1; }
	@test -n "$(ACTOR_PLAYER_ACTION_PACKAGE)" -a -s "$(ACTOR_PLAYER_ACTION_PACKAGE)" || { echo "pack: finalized Player action owner required"; exit 1; }
	@test -n "$(ACTOR_HUD_PACKAGE)" -a -s "$(ACTOR_HUD_PACKAGE)" || { echo "pack: finalized HUD owner required"; exit 1; }
	@test -n "$(ACTOR_DUNGEON_PACKAGE)" -a -s "$(ACTOR_DUNGEON_PACKAGE)" || { echo "pack: finalized Dungeon owner required"; exit 1; }
	@test -n "$(ACTOR_SKULLTULA_PACKAGE)" -a -s "$(ACTOR_SKULLTULA_PACKAGE)" || { echo "pack: finalized Skulltula owner required"; exit 1; }
	@test -n "$(ACTOR_SKULLWALL_PACKAGE)" -a -s "$(ACTOR_SKULLWALL_PACKAGE)" || { echo "pack: finalized Skullwalltula owner required"; exit 1; }
	@test -n "$(ACTOR_DOOR_PACKAGE)" -a -s "$(ACTOR_DOOR_PACKAGE)" || { echo "pack: finalized Door owner required"; exit 1; }
	@test -n "$(ACTOR_GOHMA_PACKAGE)" -a -s "$(ACTOR_GOHMA_PACKAGE)" || { echo "pack: finalized Gohma owner required"; exit 1; }
	@test -n "$(ACTOR_NIGHTMARE_PACKAGE)" -a -s "$(ACTOR_NIGHTMARE_PACKAGE)" || { echo "pack: finalized Nightmare owner required"; exit 1; }
	@test -n "$(ACTOR_PUZZLES_PACKAGE)" -a -s "$(ACTOR_PUZZLES_PACKAGE)" || { echo "pack: finalized Puzzles owner required"; exit 1; }
	@test -n "$(ACTOR_ARROW_PACKAGE)" -a -s "$(ACTOR_ARROW_PACKAGE)" || { echo "pack: finalized Arrow owner required"; exit 1; }
	@test -n "$(ACTOR_PAUSE_PACKAGE)" -a -s "$(ACTOR_PAUSE_PACKAGE)" || { echo "pack: finalized Pause owner required"; exit 1; }
	@test -n "$(ACTOR_LIFT_PACKAGE)" -a -s "$(ACTOR_LIFT_PACKAGE)" || { echo "pack: finalized Lift owner required"; exit 1; }
	@test -n "$(ACTOR_VILLAGER_PACKAGE)" -a -s "$(ACTOR_VILLAGER_PACKAGE)" || { echo "pack: finalized Villager owner required"; exit 1; }
	@test -n "$(ACTOR_SWORD_PACKAGE)" -a -s "$(ACTOR_SWORD_PACKAGE)" || { echo "pack: finalized Sword owner required"; exit 1; }
	@test -n "$(ACTOR_WORLD_PACKAGE)" -a -s "$(ACTOR_WORLD_PACKAGE)" || { echo "pack: finalized World owner required"; exit 1; }
	@test -n "$(ACTOR_ROOM_PACKAGE)" -a -s "$(ACTOR_ROOM_PACKAGE)" || { echo "pack: finalized Room owner required"; exit 1; }
	@test -n "$(ACTOR_DIVE_PACKAGE)" -a -s "$(ACTOR_DIVE_PACKAGE)" || { echo "pack: finalized Dive owner required"; exit 1; }
	@test -n "$(ACTOR_PROLOGUE_PACKAGE)" -a -s "$(ACTOR_PROLOGUE_PACKAGE)" || { echo "pack: finalized Prologue owner required"; exit 1; }
	@test -n "$(ACTOR_EGGS_PACKAGE)" -a -s "$(ACTOR_EGGS_PACKAGE)" || { echo "pack: finalized Eggs owner required"; exit 1; }
	@test -n "$(ACTOR_STORY_PACKAGE)" -a -s "$(ACTOR_STORY_PACKAGE)" || { echo "pack: finalized Story owner required"; exit 1; }
	@test -n "$(ACTOR_OCARINA_PACKAGE)" -a -s "$(ACTOR_OCARINA_PACKAGE)" || { echo "pack: finalized Ocarina owner required"; exit 1; }
	@test -n "$(ACTOR_CAMERA_PACKAGE)" -a -s "$(ACTOR_CAMERA_PACKAGE)" || { echo "pack: finalized Camera code package required"; exit 1; }
	@test -n "$(ACTOR_TREEMOUTH_PACKAGE)" -a -s "$(ACTOR_TREEMOUTH_PACKAGE)" || { echo "pack: finalized Mouth profile package required"; exit 1; }
	@test -n "$(ACTOR_FOREST_PACKAGE)" -a -s "$(ACTOR_FOREST_PACKAGE)" || { echo "pack: finalized forest code package required"; exit 1; }
	@test -n "$(ACTOR_SHOP_PACKAGE)" -a -s "$(ACTOR_SHOP_PACKAGE)" || { echo "pack: finalized shop code package required"; exit 1; }
	@test -n "$(ACTOR_MODE_PACKAGE)" -a -s "$(ACTOR_MODE_PACKAGE)" || { echo "pack: finalized mode code package required"; exit 1; }
	@test -n "$(ACTOR_BOX_PACKAGE)" -a -s "$(ACTOR_BOX_PACKAGE)" || { echo "pack: finalized original En_Box code package required"; exit 1; }
	@test -n "$(ACTOR_KAREBABA_PACKAGE)" -a -s "$(ACTOR_KAREBABA_PACKAGE)" || { echo "pack: finalized original En_Karebaba code package required"; exit 1; }
	@test -n "$(ACTOR_PLAYER_PACKAGE)" -a -s "$(ACTOR_PLAYER_PACKAGE)" || { echo "pack: finalized Player code package required"; exit 1; }
	@test -n "$(ACTOR_RUNTIME_EXE)" -a -s "$(ACTOR_RUNTIME_EXE)" || { echo "pack: matching finalized resident runtime required"; exit 1; }
	@test -n "$(ACTOR_CAPACITY_TABLE)" -a -s "$(ACTOR_CAPACITY_TABLE)" || { echo "pack: the code workspace capacity table (runtime-capacity output) required"; exit 1; }
	@case "$(ACTOR_CODE_CAPACITY_BYTES)" in ''|*[!0-9]*) echo "arena-check: computed actor code capacity required"; exit 1;; esac; \
	  [ "$(ACTOR_CODE_CAPACITY_BYTES)" -gt 0 ] && [ $$(( $(ACTOR_CODE_CAPACITY_BYTES) % 4 )) -eq 0 ] || { echo "arena-check: invalid actor code capacity"; exit 1; }
	@case "$(ACTOR_TREE_CODE_CAPACITY_BYTES)" in ''|*[!0-9]*) echo "arena-check: computed Deku Tree code capacity required"; exit 1;; esac; \
	  [ "$(ACTOR_TREE_CODE_CAPACITY_BYTES)" -gt 0 ] && [ $$(( $(ACTOR_TREE_CODE_CAPACITY_BYTES) % 4 )) -eq 0 ] || { echo "arena-check: invalid Deku Tree code capacity"; exit 1; }

# Host test of the chunk-id guard.
chunk-cp-test:
	@rustc --edition=2021 --test "$(ROOT)/tools/chunk-cp.rs" -o "$(CURDIR)/chunk-cp-test.bin" && "$(CURDIR)/chunk-cp-test.bin"; status=$$?; rm -f "$(CURDIR)/chunk-cp-test.bin"; exit $$status

arena-check: actor-code-inputs
	@rustc --edition=2021 $(if $(CASTGEAR),--cfg 'feature="castgear"') $(if $(PAUSEMEM),--cfg 'feature="pausemem"') "$(ROOT)/tools/arena-pack-check.rs" -o "$(DIST)/arena-pack-check"
	@"$(DIST)/arena-pack-check" "$(DIST)/pak" "$(ACTOR_CODE_CAPACITY_BYTES)" "$(GAME)/src/loader.rs" "$(ACTOR_TREE_CODE_CAPACITY_BYTES)"

# Pack one supported finalized runtime and all five finalized owner payloads.
# Raw training/build executables are not substitutes for published metadata.
pack-assets: actor-code-inputs
	@mkdir -p $(DIST) $(DIST)/pak
	# Every chunk copy goes through chunk-cp, which fails when two inputs claim one id; start from an empty pak directory.
	@rm -rf $(DIST)/pak/room_*.psxc $(DIST)/pak.claims
	@rustc --edition=2021 -O "$(ROOT)/tools/chunk-cp.rs" -o "$(DIST)/chunk-cp"
	# Asset-streaming WORLD.PAK: mkisopsx packs room_<id>.psxc files (raw bytes) as
	# chunks at the fixed LBA 1024; the runtime streams them per scene (loader.rs).
	# Chunk-id map MUST match game/src/main.rs CHUNK_* constants:
	#   0 field  1 epona  2 adult-Link  | 3..5 Kokiri rooms  6 col  7 child-Link
	#   8 Zelda horse  9 Ganondorf horse  10 Ganondorf  11 Zelda  12 Impa
	#   13 Kokiri boy + girl (En_Ko, object_km1/kw1: one skm_pair, shared os_anime clips once)  14 free  15 skybox  16 title pack
	#   17 Link's House background  18 collision  19 room mesh
	#   23 forest code  24 shop code  126 mode code  129 Player code (supported finalized payloads)
	#   38 sword bank  39 shop panorama  40 reserved grass bank  41 one-shot SFX
#   45 native ledge clips (weapon in hand)  55 native ledge clips (free hands)
#   48 Inside the Deku Tree room 0 mesh  49 Deku Tree scene collision
#   161..171 Deku Tree rooms 1..11 mesh (160 + room)  177..187 their actor lists (176 + room)  188 Deku Tree scene transition actors  189 Deku Tree door models  190 door-surprise clip
#   241 Kokiri Forest's minimap (game/src/minimap.rs)  299 Hyrule Field's bundle (its first-arrival pan and minimap, game/src/field.rs)  242 the Kokiri shelf's goods  243 the Kokiri Shop's text pack (game/src/shop_assets.rs)  31 Saria (En_Sa, beside the Kokiri kit chunks 32 and 33 so the kit reads it with almost no seek)
#   230 wooden torch  231 torch flame  233 Puzzles code  234 floor switch plate  235 wall web  236 push block  238/239/259 eye switch (oot-puzzles owns 230..239)
#   50 web floor mesh  51 web fragment mesh  52 web floor collision  53 Deku Nut get-item model  54 Deku Nut drop quad  62 Skulltula model
	#   116 Story code  125 Dungeon code  127 Skullwalltula code  128 Skulltula code (in construct_tree_room's read order)  145 Door code  140 Sword code (read after 139)  141 Arrow code (read after 139 and 140)  135 Villager code (read after 134)  142 World code (read after 139, 140 and 141 outside the meadow)  149 focus clips  136 collision engine code  134 Lift code  146 Demo_Tre_Lgt code  147 Pause code  148 pause art pack  152..159 pause side pages  121..123 world map pages  114 Prologue code  119 Eggs code  207 Gohma code  208 Gohma bank  209 larva skeleton  210 egg  218 shell fragment  219 heart container  220 its text  221 blue warp portal  222 doorway block 
#   211 Gohma's lair room 0 mesh  212 room 1 mesh  213 lair collision  214 lair transition actors  215 room 1 actor list  216 lair door models  217 room 0 actor list (empty)
#   192..194 music banks (forest, shop, deku)  195..198 songs (kokiri, link's house, shop, deku tree)  115 the forest's cutscene sounds (the ending to Farore)  290 the flight's sounds  291 the ending's Part9 sounds  292 Part9's death cry  293 Gohma's lair's sounds after its boss  294 Saria's farewell's (the forest bank's tail first; music.rs load_cut)  295 its play sounds again (music.rs load_cut)  331..334 the Deku Tree's sounds by room (music.rs tree_room)
#   199..201 music banks (title, file select, the nightmare's fanfare)  202..206 songs (title, file select, navi opening, deku tree cs, opening ganon)
#   245 Gohma's lair music bank (with the lair's sounds)  246 boss theme  247 boss-clear theme  248 the resident enemy sounds' ADPCM (read back after the lair or the forest)  249 the Spiritual Stone's tune (forest bank)  260 Saria's farewell (script, bridge skeleton, Fairy Ocarina)  261 the Fairy Ocarina's fanfare (forest bank)  265 Item_Shield's model (the flight's lying Deku Shield)  266 Mido's house's chests (chest set, rupee models, three messages)  264 the tail of 248 Kokiri Forest's bank overwrites (read back after the forest alone)  267 the hit marks' pictures (EffectSsHitMark, read once at boot)  268 Fado's head (En_Ko ENKO_TYPE_CHILD_FADO, Kokiri kit)
#   63 the recovery heart drop quad (next to the rupees)  296 the first person Slingshot (game/src/sling_models.rs)
#   250 the Deku scrub (En_Hintnuts) skeleton, flower and nut  251 its texts
#   The chest fanfares (opening, item get) ride in the forest and deku banks' chunks, on the sector after the ADPCM
	@"$(DIST)/chunk-cp" $(ROOT)/data/rooms/spot00_room_0.prm  $(DIST)/pak/room_0.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/epona.prmk               $(DIST)/pak/room_1.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/link_adult.skm           $(DIST)/pak/room_2.psxc
	@"$(DIST)/chunk-cp" $(ROOM0)                              $(DIST)/pak/room_3.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/rooms/spot04_room_1.prm  $(DIST)/pak/room_4.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/rooms/spot04_room_2.prm  $(DIST)/pak/room_5.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/scenes/spot04_scene.col  $(DIST)/pak/room_6.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/link.skm                 $(DIST)/pak/room_7.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/horse_zelda.prmk         $(DIST)/pak/room_8.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/horse_ganon.prmk         $(DIST)/pak/room_9.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/ganondorf_horse.skm $(DIST)/pak/room_10.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/zelda_horse.skm   $(DIST)/pak/room_11.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/impa_horse.skm    $(DIST)/pak/room_12.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/hanebasi.prm $(DIST)/pak/room_223.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/item_shield.prm $(DIST)/pak/room_265.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/textures/hud_buttons.ospr $(DIST)/pak/room_224.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/navi_fx.nfx $(DIST)/pak/room_226.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/textures/hit_mark.hmk $(DIST)/pak/room_267.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/kokiri_fado.skm  $(DIST)/pak/room_268.psxc
	@# The item icons: "ITM1", then four 560-byte icons and the ammo digits (game/src/hud.rs init_item_icons, ITEM_ICONS + 1).
	@"$(DIST)/chunk-cp" --size 2804 $(ROOT)/data/textures/item_icons.itm $(DIST)/pak/room_227.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/textures/minimap_kokiri.mmp $(DIST)/pak/room_241.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/textures/minimap_woods.mmp $(DIST)/pak/room_363.psxc
	@"$(DIST)/chunk-cp" --skm-pair $(DIST)/pak/room_13.psxc $(ROOT)/data/actors/kokiri_boy.skm $(ROOT)/data/actors/kokiri_girl.skm
	@# 287: the girl alone, for the Kokiri Shop's kit (its only Kokiri; gameplay_objects.rs CHUNK_KOKIRI_GIRL).
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/kokiri_girl.skm $(DIST)/pak/room_287.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/saria.skm         $(DIST)/pak/room_31.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/textures/skybox.oskb     $(DIST)/pak/room_15.psxc
	# 117: the file select's window (gFileSelWindow1Tex..20Tex), streamed by the file select and dropped once it is in VRAM.
	@"$(DIST)/chunk-cp" $(ROOT)/data/textures/filesel_window.ofsw $(DIST)/pak/room_117.psxc
	# 118: the name entry keyboard and the file confirmation art, streamed by the file select and dropped once in VRAM.
	@"$(DIST)/chunk-cp" $(ROOT)/data/textures/filesel_names.ofsn $(DIST)/pak/room_118.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/title.ttl                $(DIST)/pak/room_16.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/rooms/link_home_room_0.bg $(DIST)/pak/room_17.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/scenes/link_home_scene.col $(DIST)/pak/room_18.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/rooms/link_home_room_0.prm $(DIST)/pak/room_19.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/house_pot.prm $(DIST)/pak/room_28.psxc
	# 30: Link's House room 0 actor list (kit house: the Forest owner runs its En_Wonder_Talk2 and pots; the sleep beat reads the same list from the image).
	@"$(DIST)/chunk-cp" $(ROOT)/data/scenes/link_home_room_0.oact $(DIST)/pak/room_30.psxc
	# 29: the Forest kit's text pack (game/src/text_pack.rs, text_index.rs): every message a Kokiri Forest talk opens, loaded with the kit.
	# A message added here costs disc space and the Forest kit's arena (arena-check charges it, and the decode buffer the pack's header asks for), not resident RAM.
	# Each message is an LZSS stream; chunk-cp decodes each one and compares it byte for byte with its file before it writes the chunk.
	@"$(DIST)/chunk-cp" --text-pack-lzss $(DIST)/pak/room_29.psxc $(addprefix $(ROOT)/data/text/,$(GAMEPLAY_TEXT_FILES))
	# 381: the house kit only needs residents, Navi hints and the records board.
	@"$(DIST)/chunk-cp" --text-pack-lzss $(DIST)/pak/room_381.psxc $(addprefix $(ROOT)/data/text/,$(HOUSE_TEXT_FILES))
	@"$(DIST)/chunk-cp" $(ROOT)/data/rooms/kokiri_shop_room_0.bg $(DIST)/pak/room_20.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/scenes/kokiri_shop_scene.col $(DIST)/pak/room_21.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/rooms/kokiri_shop_room_0.prm $(DIST)/pak/room_22.psxc
	# 14: the Kokiri Shop's room 0 actor list (kit shop: the Forest owner runs it, the girl En_Ko type 10 on the Villager owner, the hidden blue
	# rupee En_Wonder_Item 0x1250 on the World owner; the keeper and the shelf stay the Shop owner's own). After the Kokiri bodies (13) it reads with.
	@"$(DIST)/chunk-cp" $(ROOT)/data/rooms/kokiri_shop_room_0.oact $(DIST)/pak/room_14.psxc
	@"$(DIST)/chunk-cp" "$(ACTOR_FOREST_PACKAGE)" "$(DIST)/pak/room_23.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_SHOP_PACKAGE)" "$(DIST)/pak/room_24.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_MODE_PACKAGE)" "$(DIST)/pak/room_126.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_PLAYER_PACKAGE)" "$(DIST)/pak/room_129.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_TREEMOUTH_PACKAGE)" "$(DIST)/pak/room_133.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_KAREBABA_PACKAGE)" "$(DIST)/pak/room_130.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_CAMERA_PACKAGE)" "$(DIST)/pak/room_139.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_COLLISION_ENGINE_PACKAGE)" "$(DIST)/pak/room_136.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_PLAYER_ACTION_PACKAGE)" "$(DIST)/pak/room_143.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_HUD_PACKAGE)" "$(DIST)/pak/room_144.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_DUNGEON_PACKAGE)" "$(DIST)/pak/room_125.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_SKULLTULA_PACKAGE)" "$(DIST)/pak/room_128.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_SKULLWALL_PACKAGE)" "$(DIST)/pak/room_127.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_DOOR_PACKAGE)" "$(DIST)/pak/room_145.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_GOHMA_PACKAGE)" "$(DIST)/pak/room_207.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/hintnuts.skm" "$(DIST)/pak/room_250.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/text/hintnuts.htx" "$(DIST)/pak/room_251.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_NIGHTMARE_PACKAGE)" "$(DIST)/pak/room_225.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_PUZZLES_PACKAGE)" "$(DIST)/pak/room_233.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_ARROW_PACKAGE)" "$(DIST)/pak/room_141.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_PAUSE_PACKAGE)" "$(DIST)/pak/room_147.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_LIFT_PACKAGE)" "$(DIST)/pak/room_134.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_VILLAGER_PACKAGE)" "$(DIST)/pak/room_135.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_SWORD_PACKAGE)" "$(DIST)/pak/room_140.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_WORLD_PACKAGE)" "$(DIST)/pak/room_142.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_ROOM_PACKAGE)" "$(DIST)/pak/room_150.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_DIVE_PACKAGE)" "$(DIST)/pak/room_151.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_PROLOGUE_PACKAGE)" "$(DIST)/pak/room_114.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_EGGS_PACKAGE)" "$(DIST)/pak/room_119.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_STORY_PACKAGE)" "$(DIST)/pak/room_116.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_OCARINA_PACKAGE)" "$(DIST)/pak/room_160.psxc"
	# The ocarina voice's SPU-ADPCM (oot-extract --ocarina-voice), streamed to SPU RAM by the Ocarina image (music.rs OCARINA_VOICE_CHUNK).
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/ocarina_voice.adpcm" "$(DIST)/pak/room_172.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/gohma.gmb" "$(DIST)/pak/room_208.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/goma_larva.skm" "$(DIST)/pak/room_209.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/goma_egg.prm" "$(DIST)/pak/room_210.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/brown_fragment.prm" "$(DIST)/pak/room_218.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/heart_container.prm" "$(DIST)/pak/room_219.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/text/lair.htx" "$(DIST)/pak/room_220.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/warp_portal.prm" "$(DIST)/pak/room_221.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/gohma_door.prm" "$(DIST)/pak/room_222.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/focus.skm" "$(DIST)/pak/room_149.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_TREASURE_LIGHT_PACKAGE)" "$(DIST)/pak/room_146.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_TREASURE_LIGHT_GEOMETRY)" "$(DIST)/pak/room_137.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_TREASURE_LIGHT_CURVE)" "$(DIST)/pak/room_138.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_tree_mouth.tmb" "$(DIST)/pak/room_46.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_tree_mouth.prm" "$(DIST)/pak/room_47.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_BOX_PACKAGE)" "$(DIST)/pak/room_131.psxc"
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/chest.col $(DIST)/pak/room_132.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/mido.skm           $(DIST)/pak/room_32.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/chest.skm          $(DIST)/pak/room_33.psxc
	# 380: the Kokiri Forest cast in one read (gameplay_objects::cast_views): the Kokiri pair, Saria, Fado, Mido and the chest without the pixels
	# no blink rewrites, then those pixels, which the actor atlas upload puts in VRAM and gives back to the arena (31, 32, 33 and 268 stay for
	# the chest room kits and so that no other chunk moves on the disc).
	# Fado's clips are the girl's played on one more limb that never turns: the bundle's Fado has none (actors::pose_villager plays the
	# girl's); every frame is decoded and compared first.
	@"$(DIST)/chunk-cp" --borrow-clips $(DIST)/kokiri_fado_head.skm $(ROOT)/data/actors/kokiri_fado.skm $(ROOT)/data/actors/kokiri_girl.skm
	@"$(DIST)/chunk-cp" --texel-bundle $(DIST)/pak/room_380.psxc $(ROOT)/data/actors/kokiri_boy.skm $(ROOT)/data/actors/kokiri_girl.skm \
		$(ROOT)/data/actors/saria.skm $(DIST)/kokiri_fado_head.skm $(ROOT)/data/actors/mido.skm $(ROOT)/data/actors/chest.skm $(CASTGEAR_BANKS)
	# The Great Deku Tree's ending (game/src/ending.rs): ONE chunk read with the Forest kit when the blue warp's arrival waits, in the
	# order ending::PARTS: Link's cue poses, the Kokiri Emerald, the scripts, lights and room 1 actors of layers 4, 5 and 6 (OTCM, script bytes, OENV,
	# OACT), Farore's aura, goddess and light shower, and Demo_Effect's light.
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_244.psxc" "$(ROOT)/data/actors/ending_link.skm" "$(ROOT)/data/actors/kokiri_emerald.prm" \
		$(foreach l,4 5 6,"$(ROOT)/data/scenes/spot04_cs$(l).otcm" "$(ROOT)/data/scenes/spot04_cs$(l).ocs" "$(ROOT)/data/scenes/spot04_cs$(l).oenv" "$(ROOT)/data/scenes/spot04_cs$(l)_room_1.oact") \
		"$(ROOT)/data/actors/god_lgt_aura.prm" "$(ROOT)/data/actors/god_lgt_body.prm" "$(ROOT)/data/actors/lgt_shower.prm" "$(ROOT)/data/actors/demo_effect_light.prm"
	# The creation story's own actors (story.rs, the Story owner) follow the skies: the cutscene map's vision (Part2: En_Viewer types 5
	# and 6, Ganondorf's galloping horse, Ganondorf riding, the flames, his cape), then Parts 3 and 8's (Din's and Nayru's auras, the
	# Triforce and its light column, Demo_Kankyo's blue rain), STORY_269; Gerudo Valley's (Parts 4 and 5: the bridge's sides, Din's
	# rock), STORY_270; Death Mountain Trail's (Part6: Nayru's aura, the cloud ring, her light rings), STORY_271.
	# The creation story's scenes (ending.rs CREATION_CHUNKS): one chunk each, read with the Forest kit when a part waits for its load, in
	# the order ending::PARTS (the Kokiri bundle's layout): Link's poses and the Emerald (unused there), the scripts, lights and room 0
	# actors of layers 4, 5 and 6 (a layer the scene does not play repeats one it does), then the goddess's aura (carrying the light's and the
	# shower's textures; 269's carries the blue orb's), body, light shower and light.
	# A scene with a skybox adds it last (ending::PART_SKY): the cutscene map's vr_holy0/1, Death Mountain Trail's day sky.
	@for sc in "269 hiral_demo holy 4 5 6" "270 spot09 - 4 5 5" "271 spot16 day 4 4 4"; do set -- $$sc; c=$$1; s=$$2; k=$$3; shift 3; \
		"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_$$c.psxc" "$(ROOT)/data/actors/ending_link.skm" "$(ROOT)/data/actors/kokiri_emerald.prm" \
		$$(for l in $$@; do printf '%s ' "$(ROOT)/data/scenes/$${s}_cs$$l.otcm" "$(ROOT)/data/scenes/$${s}_cs$$l.ocs" "$(ROOT)/data/scenes/$${s}_cs$$l.oenv" "$(ROOT)/data/scenes/$${s}_cs$${l}_room_0.oact"; done) \
		"$(ROOT)/data/actors/god_lgt_aura$$([ "$$c" = 269 ] && printf _orb).prm" "$(ROOT)/data/actors/god_lgt_body.prm" "$(ROOT)/data/actors/lgt_shower.prm" \
		"$(ROOT)/data/actors/$$([ "$$c" = 269 ] && printf blue_orb || printf demo_effect_light).prm" \
		$$([ "$$k" != - ] && printf '%s' "$(ROOT)/data/textures/skybox_$$k.oskb") $$([ "$$c" = 269 ] && printf '%s ' "$(ROOT)/data/textures/skybox_cloud.oskb" $(STORY_269)) $$([ "$$c" = 270 ] && printf '%s ' $(STORY_270)) $$([ "$$c" = 271 ] && printf '%s ' $(STORY_271)) || exit 1; done
	# Saria's farewell on the bridge (game/src/farewell.rs): ONE chunk read with the Forest kit when the farewell waits for its Lost Woods
	# load, in the order farewell::PARTS: the script (OTCM, script bytes), Saria's bridge skeleton, Link's hand holding the Fairy Ocarina,
	# his cue poses and room 5's layer 4 actors (Saria's spawn).
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_260.psxc" "$(ROOT)/data/scenes/spot10_cs4.otcm" "$(ROOT)/data/scenes/spot10_cs4.ocs" \
		"$(ROOT)/data/actors/saria_bridge.skm" "$(ROOT)/data/actors/link_ocarina_hand.prm" "$(ROOT)/data/actors/farewell_link.skm" \
		"$(ROOT)/data/scenes/spot10_cs4_room_5.oact"
	# Hyrule Field's own bundle (game/src/field.rs PARTS), read with the Forest kit for the Field: its first-arrival pan (gHyruleFieldIntroCs, OTCM
	# and script bytes; sEntranceCutsceneTable's ENTR_HYRULE_FIELD_3 row), its minimap (area 0) and the music's day parts (music.rs field_day).
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_299.psxc" "$(ROOT)/data/scenes/spot00_intro.otcm" "$(ROOT)/data/scenes/spot00_intro.ocs" \
		"$(ROOT)/data/textures/minimap_field.mmp" "$(ROOT)/data/audio/field_day.pak" \
		"$(ROOT)/data/actors/owl_perch.skm" "$(ROOT)/data/actors/owl_fly.skm" \
		"$(ROOT)/data/text/msg_0x2064.omsg" "$(ROOT)/data/text/msg_0x2065.omsg" "$(ROOT)/data/text/msg_0x2067.omsg"
	# Chest room kits (game/src/chest_site.rs kit_bundle, chunk_bundle.rs): ONE chunk per chest reward holding the chest set (33 skeleton, 132 collision, 138 light
	# curve, 137 light geometry, copied above), the reward model and its message, so entering a chest room reads the kit with one CD command. 258 is the chest set
	# alone, for the rewards the resident image holds. The parts of the 252..257 bundles are in the order chest_site::KIT_PARTS, model, message.
	# Then the models of the chest's room (chest_site::kit_room: 252 room 2's, 254 room 10's) and, in 252 and 254, text 0x55 of the room's small chest
	# (chest_site::kit_heart). A recovery heart's model is the Dungeon kit's placed heart (63, gameplay_objects::HEART_GET), so 257 (the heart's) has no model.
	# --texel-tail: the chest skeleton's pixels follow as the last part, which the game gives back once they are in VRAM (gameplay_objects.rs room_kit_load).
	# Room 3's golden torch stand (272) is a chunk of its own, read after 257 has settled (chest_site::kit_model_chunk).
	# The Gold Skulltulas' set (game/src/gold.rs Set: the gold limbs, the token's message, the token), read as two chunks after the kit has settled
	# (chunk_bundle::split_head, chest_site::GOLD_CHUNKS): 273 the set's head, the limbs without their pixels and the message, then the pixels; 274 the token,
	# whose flame and noise (textures 1 and 3, gold_draw::mix_flame) stay with it. Rooms 3, 8 and 10 read them (chest_site::gold_part).
	@"$(DIST)/chunk-cp" --split-set "$(DIST)/pak/room_280.psxc" "$(DIST)/pak/room_281.psxc" 1,3 "$(ROOT)/data/actors/gold_skulltula.skm" "$(ROOT)/data/text/gold_00b4.omsg" "$(ROOT)/data/actors/skull_token.prm"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/torch_golden.prm" "$(DIST)/pak/room_279.psxc"
	@"$(DIST)/chunk-cp" $(SLINGSHOT_ARGS) $(DIST)/pak/room_33.psxc $(DIST)/pak/room_132.psxc $(DIST)/pak/room_138.psxc $(DIST)/pak/room_137.psxc "$(ROOT)/data/actors/slingshot_get.prm" "$(ROOT)/data/text/chest_0030.omsg" "$(ROOT)/data/actors/maruta_ladder.prm" "$(ROOT)/data/actors/lift_platform.prm" "$(ROOT)/data/text/chest_0055.omsg"
	@"$(DIST)/chunk-cp" --bundle --texel-tail "$(DIST)/pak/room_253.psxc" $(DIST)/pak/room_33.psxc $(DIST)/pak/room_132.psxc $(DIST)/pak/room_138.psxc $(DIST)/pak/room_137.psxc "$(ROOT)/data/actors/dungeon_map_get.prm" "$(ROOT)/data/text/chest_0066.omsg"
	@"$(DIST)/chunk-cp" $(COMPASS_ARGS) $(DIST)/pak/room_33.psxc $(DIST)/pak/room_132.psxc $(DIST)/pak/room_138.psxc $(DIST)/pak/room_137.psxc "$(ROOT)/data/actors/compass_get.prm" "$(ROOT)/data/text/chest_0067.omsg" "$(ROOT)/data/actors/torch_timed.prm" "$(ROOT)/data/actors/hasi_rising.prm" "$(ROOT)/data/text/chest_0055.omsg"
	@"$(DIST)/chunk-cp" --bundle --texel-tail "$(DIST)/pak/room_255.psxc" $(DIST)/pak/room_33.psxc $(DIST)/pak/room_132.psxc $(DIST)/pak/room_138.psxc $(DIST)/pak/room_137.psxc "$(ROOT)/data/actors/small_key_get.prm" "$(ROOT)/data/text/chest_0060.omsg"
	@"$(DIST)/chunk-cp" --bundle --texel-tail "$(DIST)/pak/room_256.psxc" $(DIST)/pak/room_33.psxc $(DIST)/pak/room_132.psxc $(DIST)/pak/room_138.psxc $(DIST)/pak/room_137.psxc "$(ROOT)/data/actors/boss_key_get.prm" "$(ROOT)/data/text/chest_00c7.omsg"
	@"$(DIST)/chunk-cp" --bundle --texel-tail "$(DIST)/pak/room_257.psxc" $(DIST)/pak/room_33.psxc $(DIST)/pak/room_132.psxc $(DIST)/pak/room_138.psxc $(DIST)/pak/room_137.psxc "$(ROOT)/data/text/chest_0055.omsg"
	@"$(DIST)/chunk-cp" --bundle --texel-tail "$(DIST)/pak/room_258.psxc" $(DIST)/pak/room_33.psxc $(DIST)/pak/room_132.psxc $(DIST)/pak/room_138.psxc $(DIST)/pak/room_137.psxc
	# 266: Mido's house's four small chests (game/src/chest_site.rs house_bundle, HOUSE_PARTS), read with the house kit: the chest skeleton and
	# collision, the green and blue rupees' get-item models, the messages 0x6F (green rupee), 0xCC (blue rupee) and 0x55 (recovery heart).
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_266.psxc" $(DIST)/pak/room_33.psxc $(DIST)/pak/room_132.psxc "$(ROOT)/data/actors/rupee_green_get.prm" "$(ROOT)/data/actors/rupee_blue_get.prm" "$(ROOT)/data/text/chest_006f.omsg" "$(ROOT)/data/text/chest_00cc.omsg" "$(ROOT)/data/text/chest_0055.omsg"
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/kokiri_sword_get.prm $(DIST)/pak/room_34.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/kokiri_keeper.skm  $(DIST)/pak/room_35.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/deku_shield.prm $(DIST)/pak/room_36.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/kokiri_shop_shelves.prm $(DIST)/pak/room_37.psxc
	# The VR boxes' pixels (game/src/panorama.rs PIXELS), read from the disc straight into VRAM: the shop's shelf, then the houses' pivot views.
	@for box in "39 kokiri_shop" "191 link_home" "282 kokiri_home" "283 kokiri_home3" "284 kokiri_home4" "285 kokiri_home5"; do set -- $$box; \
		"$(DIST)/chunk-cp" $(ROOT)/data/rooms/$${2}_room_0.vrbox "$(DIST)/pak/room_$$1.psxc" || exit 1; done
	# 243: the Kokiri Shop's text pack (game/src/shop_assets.rs TEXT_PACK, text_index.rs): the keeper's and the shelf's messages, loaded
	# with the shop room into its arena, not resident RAM.
	@"$(DIST)/chunk-cp" --text-pack $(DIST)/pak/room_243.psxc $(addprefix $(ROOT)/data/text/,$(SHOP_TEXT_FILES))
	# 242: the Kokiri shelf's goods (game/src/shop_assets.rs, Model order): nut, stick, seed, 10 arrows, 30 arrows, recovery heart.
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_242.psxc" "$(ROOT)/data/actors/deku_nut_get.prm" "$(ROOT)/data/actors/deku_stick_get.prm" "$(ROOT)/data/actors/seed_get.prm" "$(ROOT)/data/actors/arrows_small_get.prm" "$(ROOT)/data/actors/arrows_medium_get.prm" "$(ROOT)/data/actors/recovery_heart_get.prm"
	@"$(DIST)/chunk-cp" "$(SWORD_BANK)"                       $(DIST)/pak/room_38.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/audio/sfx.osfb            $(DIST)/pak/room_41.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/grass.gkb                $(DIST)/pak/room_40.psxc
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_382.psxc" "$(SEED_DROP)" "$(ROOT)/data/actors/seed_get.prm" "$(ROOT)/data/text/chest_00dc.omsg"
	@"$(DIST)/chunk-cp" $(ROOT)/data/deku-shield.dsb          $(DIST)/pak/room_42.psxc
	@"$(DIST)/chunk-cp" $(ROOT)/data/sling.slb                $(DIST)/pak/room_296.psxc
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/dekubaba.dbb" "$(DIST)/pak/room_43.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_stick_get.prm" "$(DIST)/pak/room_44.psxc"
	@"$(DIST)/chunk-cp" $(ROOT)/data/actors/link_stick.prm $(DIST)/pak/room_228.psxc
	@"$(DIST)/chunk-cp" "$(ROOT)/data/rooms/ydan_room_0.prm" "$(DIST)/pak/room_48.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/scenes/ydan_scene.col" "$(DIST)/pak/room_49.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/scenes/ydan_scene.trn" "$(DIST)/pak/room_188.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_tree_door.ddb" "$(DIST)/pak/room_189.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/door_surprise.skm" "$(DIST)/pak/room_190.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/lair_link.skm" "$(DIST)/pak/room_124.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/link_opening.skm" "$(DIST)/pak/room_237.psxc"
	@for r in 1 2 3 4 5 6 7 8 9 10 11; do \
		if [ -z "$(SLOTKIT)" ] || { [ "$$r" != "10" ] && [ "$$r" != "2" ]; }; then "$(DIST)/chunk-cp" "$(ROOT)/data/rooms/ydan_room_$$r.prm" "$(DIST)/pak/room_$$((160+r)).psxc" || exit 1; fi; \
		case $$r in 5|6|7|8|9) ;; *) "$(DIST)/chunk-cp" "$(ROOT)/data/scenes/ydan_room_$$r.oact" "$(DIST)/pak/room_$$((176+r)).psxc" || exit 1;; esac; \
	done
	# Room bundles (game/src/chest_site.rs room_models): the room's actor list chunk carries the list (part 0) and the room's models, in that order,
	# so the room change's one read of the list brings them.
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_181.psxc" "$(ROOT)/data/scenes/ydan_room_5.oact" "$(ROOT)/data/actors/hasi_sliding.prm" "$(ROOT)/data/actors/maruta_spikes.prm" "$(ROOT)/data/actors/hasi_water.prm" "$(ROOT)/data/actors/link_dive.skm"
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_184.psxc" "$(ROOT)/data/scenes/ydan_room_8.oact"
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_185.psxc" "$(ROOT)/data/scenes/ydan_room_9.oact" "$(ROOT)/data/actors/link_dive.skm"
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_182.psxc" "$(ROOT)/data/scenes/ydan_room_6.oact" "$(ROOT)/data/actors/torch_timed.prm"
	# Room 7: its list, its model (the bombable wall), then the set of its placed Gohma eggs (chest_site.rs eggs_part): the larva skeleton, the egg, the shell fragment.
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_183.psxc" "$(ROOT)/data/scenes/ydan_room_7.oact" "$(ROOT)/data/actors/bwall.prm" "$(ROOT)/data/actors/goma_larva.skm" "$(ROOT)/data/actors/goma_egg.prm" "$(ROOT)/data/actors/brown_fragment.prm"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/rooms/ydan_boss_room_0.prm" "$(DIST)/pak/room_211.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/rooms/ydan_boss_room_1.prm" "$(DIST)/pak/room_212.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/scenes/ydan_boss_scene.col" "$(DIST)/pak/room_213.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/scenes/ydan_boss_scene.trn" "$(DIST)/pak/room_214.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/scenes/ydan_boss_room_1.oact" "$(DIST)/pak/room_215.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/lair_door.ddb" "$(DIST)/pak/room_216.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/scenes/ydan_boss_room_0.oact" "$(DIST)/pak/room_217.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_forest.psqb" "$(DIST)/pak/room_192.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_cut.osfx" "$(DIST)/pak/room_115.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_flight.osfx" "$(DIST)/pak/room_290.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_part9.osfx" "$(DIST)/pak/room_291.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_part9b.osfx" "$(DIST)/pak/room_292.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/lair_clear.osfx" "$(DIST)/pak/room_293.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_farewell.osfx" "$(DIST)/pak/room_294.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_play_live.osfx" "$(DIST)/pak/room_295.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_river.osfx" "$(DIST)/pak/room_383.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_dry.osfx" "$(DIST)/pak/room_384.psxc"
	# The creation story's sound set (game/src/music.rs CUT_CREATION).
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_creation.osfx" "$(DIST)/pak/room_272.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_gods.osfx" "$(DIST)/pak/room_273.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_triforce.osfx" "$(DIST)/pak/room_274.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_aurora.osfx" "$(DIST)/pak/room_275.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/forest_valley.osfx" "$(DIST)/pak/room_276.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_field.psqb" "$(DIST)/pak/room_329.psxc"
	# 331 to 338: the Deku Tree's sounds by room (game/src/music.rs tree_room), in the order of audio_cook.rs TREE_ROOM_SETS.
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_rooms.osfx" "$(DIST)/pak/room_331.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_air.adpcm" "$(DIST)/pak/room_385.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_water.osfx" "$(DIST)/pak/room_332.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_pool.osfx" "$(DIST)/pak/room_333.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_rise.osfx" "$(DIST)/pak/room_334.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_lift.osfx" "$(DIST)/pak/room_335.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_crypt.osfx" "$(DIST)/pak/room_336.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_scrub.osfx" "$(DIST)/pak/room_337.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/deku_nest.osfx" "$(DIST)/pak/room_338.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_field_init.psq" "$(DIST)/pak/room_330.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_shop.psqb" "$(DIST)/pak/room_193.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_deku.psqb" "$(DIST)/pak/room_194.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_kokiri_live.psq" "$(DIST)/pak/room_195.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_link_house_live.psq" "$(DIST)/pak/room_196.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_shop.psq" "$(DIST)/pak/room_197.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_deku_tree.psq" "$(DIST)/pak/room_198.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_title.psqb" "$(DIST)/pak/room_199.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_fileselect.psqb" "$(DIST)/pak/room_200.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_intro.psqb" "$(DIST)/pak/room_201.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_title.psq" "$(DIST)/pak/room_202.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_file_select.psq" "$(DIST)/pak/room_203.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_navi_opening.psq" "$(DIST)/pak/room_204.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_deku_tree_cs_live.psq" "$(DIST)/pak/room_205.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_opening_ganon.psq" "$(DIST)/pak/room_206.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_lair.psqb" "$(DIST)/pak/room_245.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/area_gameover.psqb" "$(DIST)/pak/room_278.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_game_over.psq" "$(DIST)/pak/room_339.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_boss.psq" "$(DIST)/pak/room_246.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_boss_clear.psq" "$(DIST)/pak/room_247.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_spiritual_stone.psq" "$(DIST)/pak/room_249.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/song_oca_fairy_get.psq" "$(DIST)/pak/room_261.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/sfx_enemies.adpcm" "$(DIST)/pak/room_248.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/audio/sfx_enemies_forest.adpcm" "$(DIST)/pak/room_264.psxc"
	# The recovery heart (game/src/gameplay_objects.rs heart_views): the drop quad (a dropped heart) and object_gi_heart's get-item heart
	# (gGiRecoveryHeartDL, which EnItem00_Draw draws for a placed heart), one read with every kit that has either.
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_63.psxc" "$(ROOT)/data/actors/heart_drop.prm" "$(ROOT)/data/actors/recovery_heart_get.prm"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_web_floor.prm" "$(DIST)/pak/room_50.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_web_fragment.prm" "$(DIST)/pak/room_51.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_web_floor.col" "$(DIST)/pak/room_52.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/torch_wooden.prm" "$(DIST)/pak/room_230.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/torch_flame.prm" "$(DIST)/pak/room_231.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/switch_floor.prm" "$(DIST)/pak/room_234.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/switch_eye_open.prm" "$(DIST)/pak/room_238.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/switch_eye_half.prm" "$(DIST)/pak/room_239.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/switch_eye_shut.prm" "$(DIST)/pak/room_259.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_web_wall.prm" "$(DIST)/pak/room_235.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/push_block.prm" "$(DIST)/pak/room_236.psxc"
	@"$(DIST)/chunk-cp" "$(ACTOR_CAPACITY_TABLE)" "$(DIST)/pak/room_232.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_nut_get.prm" "$(DIST)/pak/room_53.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/deku_nut_drop.prm" "$(DIST)/pak/room_54.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/skulltula.skm" "$(DIST)/pak/room_62.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/clips.skm" "$(DIST)/pak/room_240.psxc"
	@"$(DIST)/chunk-cp" --bundle "$(DIST)/pak/room_262.psxc" "$(ROOT)/data/actors/clips_no_blocks.skm" "$(ROOT)/data/actors/link_dive.skm"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/clips_lair.skm" "$(DIST)/pak/room_297.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/clips_tree.skm" "$(DIST)/pak/room_298.psxc"
	@"$(DIST)/chunk-cp" "$(GUARD_BANK)" "$(DIST)/pak/room_56.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/hurt.skm" "$(DIST)/pak/room_120.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/game-over.ogov" "$(DIST)/pak/room_112.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/textures/health.hrt" "$(DIST)/pak/room_113.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/gossip.prm" "$(DIST)/pak/room_57.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/sign.prm" "$(DIST)/pak/room_58.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/rupee_green.prm" "$(DIST)/pak/room_59.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/rupee_blue.prm" "$(DIST)/pak/room_60.psxc"
	@"$(DIST)/chunk-cp" "$(ROOT)/data/actors/rupee_red.prm" "$(DIST)/pak/room_61.psxc"
	@for i in $$(seq 64 110); do "$(DIST)/chunk-cp" "$(ROOT)/data/pause/chunk_$$i.opui" "$(DIST)/pak/room_$$i.psxc" || exit 1; done
	@"$(DIST)/chunk-cp" "$(ROOT)/data/pause/chunk_111.opjp" "$(DIST)/pak/room_111.psxc"
	# The pause art pack (pause_asset::ART_ID 148): the 47 tiles above in order, the "To Map" and "To Quest Status" labels, the three low pages, the frame furniture (53, 54), the item names (55..59), then the
	# bank, read once per session at an area load.
	@cat $$(for i in $$(seq 64 110); do printf '%s ' "$(ROOT)/data/pause/chunk_$$i.opui"; done) "$(ROOT)/data/pause/label_48.opui" "$(ROOT)/data/pause/label_49.opui" "$(ROOT)/data/pause/low_50.opui" "$(ROOT)/data/pause/low_51.opui" "$(ROOT)/data/pause/low_52.opui" "$(ROOT)/data/pause/furniture_53.opui" "$(ROOT)/data/pause/furniture_54.opui" "$(ROOT)/data/pause/names_55.opui" "$(ROOT)/data/pause/names_56.opui" "$(ROOT)/data/pause/names_57.opui" "$(ROOT)/data/pause/names_58.opui" "$(ROOT)/data/pause/names_59.opui" "$(ROOT)/data/pause/chunk_111.opjp" > "$(DIST)/pause_art.bin"
	@"$(DIST)/chunk-cp" "$(DIST)/pause_art.bin" "$(DIST)/pak/room_148.psxc"
	# The pause side pages (pause_asset::SIDE_*), read into the equipment page's VRAM when shown: 152 the equipment page itself,
	# 153 quest status, 154 the Deku Tree's map page, 155..159 its floor maps 3F, 2F, 1F, B1, B2.
	@for i in $$(seq 152 159); do "$(DIST)/chunk-cp" "$(ROOT)/data/pause/side_$$i.bin" "$(DIST)/pak/room_$$i.psxc" || exit 1; done
	# 121..123 the world map page of Kokiri Forest, Hyrule Field and the Lost Woods (pause_asset::WORLD_MAP_AREAS).
	@"$(DIST)/chunk-cp" "$(ROOT)/data/pause/side_277.bin" "$(DIST)/pak/room_277.psxc" # the save prompt
	@for i in $$(seq 121 123); do "$(DIST)/chunk-cp" "$(ROOT)/data/pause/side_$$i.bin" "$(DIST)/pak/room_$$i.psxc" || exit 1; done
	# Scenes cooked from their manifest row alone (scenes/pack.list is written by `make scenes`).
	@while IFS="$$(printf '\t')" read -r file id; do "$(DIST)/chunk-cp" "$(ROOT)/data/$$file" "$(DIST)/pak/room_$$id.psxc" || exit 1; done < "$(ROOT)/scenes/pack.list"
	# The scene changes' read plans (scenes/load-plans.txt, game/src/loader.rs plan_begin): each plan's chunks copied again, in the order the
	# change reads them, at the plan's own ids, so the change reads them front to back with no seek between them.
	@grep '^plan ' "$(ROOT)/scenes/load-plans.txt" | while read -r _ scene base _ ids; do k=$$base; for id in $$ids; do "$(DIST)/chunk-cp" "$(DIST)/pak/room_$$id.psxc" "$(DIST)/pak/room_$$k.psxc" || exit 1; k=$$((k + 1)); done; done
	@$(MAKE) --no-print-directory arena-check ROOT="$(ROOT)" DIST="$(DIST)"

pack: pack-assets
	cd $(MKISOPSX) && cargo run --release -- \
		--gate-file "$(ROOT)/psx-gate.toml" \
		--exe "$(ACTOR_RUNTIME_EXE)" \
		--out "$(OUT)" \
		--volume OOTPSX \
		--world-pack-rooms-dir "$(DIST)/pak"

# Run the strict New Game journey on the packed disc through the compatibility
# wrapper. It covers the prologue and walking with CPU/HW checks at 1x and 3x.
newgame-gate:
	@$(ROOT)/tools/newgame-gate.sh "$(DIST)/oot-psx.cue"

# Host render gate for the music: every cooked song through the host model of the sequencer and the
# SPU for 60 s, two FNV-1a hashes each (the hardware calls and the PCM) against tests/audio/render-hashes.txt.
# `make audio-gate UPDATE=--update` rewrites the file. Needs `make extract` (data/audio) first.
audio-gate:
	$(EXTRACT_BIN) --audio-gate $(ROOT)/data/audio $(ROOT)/tests/audio/render-hashes.txt $(UPDATE)

# Install the playable disc into the PSoXide game library as its own folder with
# matching <name>.bin/.cue (the layout the library expects). The .cue is
# regenerated to reference the renamed .bin.
install: disc
	@mkdir -p "$(GAMES_DIR)/$(GAME_NAME)"
	@cp "$(DIST)/oot-psx.bin" "$(GAMES_DIR)/$(GAME_NAME)/$(GAME_NAME).bin"
	@printf 'FILE "%s.bin" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n' \
		"$(GAME_NAME)" > "$(GAMES_DIR)/$(GAME_NAME)/$(GAME_NAME).cue"
	@echo "INSTALLED -> $(GAMES_DIR)/$(GAME_NAME)/"

# Convenience: the test loop is build -> install into the PSoXide library.
run: install

# Model-debug scene (cargo feature `modeltest`): orbit a model against a
# reference grid + RGB axis gizmo. Builds its own disc and drops it in the
# PSoXide library next to the game.
modeltest:
	$(PGO) apply --crate $(GAME) --variant off -- build --release --features "modeltest $(FEATURES)"
	@mkdir -p $(DIST) "$(GAMES_DIR)/OoT Model Test"
	cd $(MKISOPSX) && cargo run --release -- --exe $(EXE) --out $(DIST)/oot-modeltest.bin --volume OOTMDL
	@cp "$(DIST)/oot-modeltest.bin" "$(GAMES_DIR)/OoT Model Test/OoT Model Test.bin"
	@printf 'FILE "%s.bin" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n' \
		"OoT Model Test" > "$(GAMES_DIR)/OoT Model Test/OoT Model Test.cue"
	@echo "MODELTEST -> $(DIST)/oot-modeltest.cue  +  $(GAMES_DIR)/OoT Model Test/"

# Asset extraction -- all Rust (tools/oot-extract). Walks the ROM's F3DEX2
# display lists into the PS1-native PRM v3 the runtime reads (game/src/prm.rs).
# The decomp is needed only for segments.csv (DMA file names). Pick a room with
# ROOM=<dma_name>, e.g. `make extract ROOM=spot00_room_0`.
extract:
	@if [ ! -f "$(ROM)" ]; then \
	  echo "ROM not found at $(ROM)."; \
	  echo "Place your OoT NTSC 1.2 ROM there, or run: make extract ROM=/path/to/oot.z64"; \
	  exit 1; fi
	@$(ROOT)/tools/qualified/decomp-pin.sh check
	cd $(EXTRACTOR) && cargo build --release
	@mkdir -p $(ROOT)/data/rooms $(ROOT)/data/scenes $(ROOT)/data/textures $(ROOT)/data/audio $(ROOT)/data/fonts $(ROOT)/data/text $(ROOT)/data/actors $(ROOT)/data/preview $(ROOT)/data/pause
	# Gameplay: Kokiri Forest (spot04), the new-game room -- geometry, collision,
	# transitions, spawn, env light/fog. Override with ROOM=<dma_name>.
	# Room 0 also bakes scene layer 7's props (the new game's flight over the village: its own bushes and rock ring), off
	# outside the flight (--bake-layer, tools/oot-extract instances.rs).
	$(EXTRACT_BIN) "$(ROM)" $(ROOM) --prm $(ROOT)/data/rooms/$(ROOM).prm --bake-actors $(if $(filter spot04_room_0,$(ROOM)),--bake-layer 6) --uv-narrow \
		--col $(ROOT)/data/scenes/$(SCENE).col \
		--trn $(ROOT)/data/scenes/$(SCENE).trn \
		--spawn $(ROOT)/data/scenes/$(SCENE).spawn \
		--spawns $(ROOT)/data/scenes/$(SCENE).spawns \
		--env $(ROOT)/data/scenes/$(SCENE).oenv --segments "$(SEGMENTS)"
	# Kokiri Forest's other two rooms (the village is one scene split into 3
	# rooms; collision/transitions are scene-wide and already pulled above). These
	# are geometry + textures only -- the runtime swaps the rendered room as Link
	# crosses an En_Holl boundary (transitions.rs). Scene palettes come from the
	# scene bound to segment 2 inside the extractor, so no extra flags are needed.
	$(EXTRACT_BIN) "$(ROM)" spot04_room_1 --prm $(ROOT)/data/rooms/spot04_room_1.prm --segments "$(SEGMENTS)"
	# --bake-actors places the room's static display-list actors (rocks, bush,
	# direction signs, bean soil) into the room
	# chunks, so the actor models never ship in the exe (tools/oot-extract instances.rs).
	$(EXTRACT_BIN) "$(ROM)" spot04_room_2 --prm $(ROOT)/data/rooms/spot04_room_2.prm --bake-actors --segments "$(SEGMENTS)"
	# Kokiri Forest room 0's real actor list (OACT, the ROM ActorEntry[]) + the
	# static actor models we render from it (slice 1: the Gossip Stone, object_gs).
	@mkdir -p $(ROOT)/data/actors
	$(EXTRACT_BIN) "$(ROM)" spot04_room_0 --actors $(ROOT)/data/scenes/spot04_room_0.oact --segments "$(SEGMENTS)"
	# The new game's flight over the village stands scene layer 7 (index 6): its seven villagers and Mido. The rock lifter stands in
	# layer 7's own rock ring, which room 0 bakes for the flight (--bake-layer 6 above).
	$(EXTRACT_BIN) "$(ROM)" spot04_room_0 --actors $(ROOT)/data/scenes/spot04_flight_room_0.oact --actors-layer 6 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --scene-layer-spawns spot04_scene 7 $(ROOT)/data/scenes/spot04_flight.spawns --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" spot04_room_1 --actors $(ROOT)/data/scenes/spot04_room_1.oact --segments "$(SEGMENTS)"
	# The balcony camera outside Link's door (bgcam 4, CAM_SET_PIVOT_IN_FRONT): Camera_Fixed4 eases its eye to this position.
	$(EXTRACT_BIN) "$(ROM)" spot04_room_0 --bgcam $(ROOT)/data/scenes/spot04_balcony.bgcam --viewpoint-camera-index 4 --segments "$(SEGMENTS)"
	# The spiral floor around Saria's house (bgcam 6, CAM_SET_TOWER_CLIMB): Camera_Normal2 keeps the eye outside this axis.
	$(EXTRACT_BIN) "$(ROM)" spot04_room_0 --bgcam $(ROOT)/data/scenes/spot04_tower.bgcam --viewpoint-camera-index 6 --segments "$(SEGMENTS)"
	# Original En_Md child placement selects native scene path1 (params0x0100).
	$(EXTRACT_BIN) "$(ROM)" --path $(ROOT)/data/scenes/spot04_path_1.opth --scene spot04_scene --path-index 1 --segments "$(SEGMENTS)"
	# The exit blocker's path (En_Ko params 0x0003: path 0): with the Emerald he stands at its last point (EnKo_Init, Path_CopyLastPoint).
	$(EXTRACT_BIN) "$(ROM)" --path $(ROOT)/data/scenes/spot04_path_0.opth --scene spot04_scene --path-index 0 --segments "$(SEGMENTS)"
	# En_Goroiwa's path (params 0xC02: path 2), read by the live boulder (game/src/goroiwa.rs).
	$(EXTRACT_BIN) "$(ROM)" --path $(ROOT)/data/scenes/spot04_path_2.opth --scene spot04_scene --path-index 2 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/mido.skm --pack-clips --share-streams --obj object_md --skel-off 0x7FB8 --anim-off 0x2C8,0x2C8,0x917C,0x9E68,0x9B1C,0x8E84,0x97F0,0x92B0,0xA138,0x8FC0,0x2C8,0x8510,0x95BC,0x8738 --eye-off 0x4FF0 --eye-alts 0x5930,0x5D30 --draw-setup 00182C10,C8112078,FFFFFFFF,000000FF,FC127E03,FF0FF3FF --segments "$(SEGMENTS)"
	@for id in $(MIDO_TEXT_IDS); do $(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/msg_0x$$id.omsg --textid 0x$$id --all-boxes --segments "$(SEGMENTS)" || exit 1; done
	$(EXTRACT_BIN) "$(ROM)" --box-col $(ROOT)/data/actors/chest.col --segments "$(SEGMENTS)"
	# Camera_KeepOn3's setting row (sSetNormal0ModeTalkData, the talk camera: game/src/talk_camera.rs).
	@mkdir -p $(ROOT)/data/camera
	$(EXTRACT_BIN) "$(ROM)" --camera-talk $(ROOT)/data/camera/talk_keep3.bin --segments "$(SEGMENTS)"
	# The attention arrow over Navi's target (gLockOnArrowDL, game/src/attention_arrow.rs).
	$(EXTRACT_BIN) "$(ROM)" --lock-on-arrow $(ROOT)/data/camera/lock_on_arrow.bin --segments "$(SEGMENTS)"
	# Original training-room sword chest placement and En_Box presentation resources. EnBox_Draw points segment 8 at
	# EnBox_EmptyDList, which both chest DLs call: --empty-seg 8.
	$(EXTRACT_BIN) "$(ROM)" spot04_room_2 --actors $(ROOT)/data/scenes/spot04_room_2.oact --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/chest.skm --pack-clips --obj object_box --skel-off 0x47D8 --anim-off 0x128,0x43C --dl-override 1:0x6F0,3:0x10C0 --empty-seg 8 --draw-setup 00182C10,C8112078,FFFFFFFF,000000FF,FC127E03,FF0FF3FF --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/kokiri_sword_get.prm --obj object_gi_sword_1 --keep gameplay_keep --dl-off 0x960 --sword-linear-uv 1 --segments "$(SEGMENTS)"
	# The castle drawbridge of the nightmare (`BgSpot00Hanebasi`): chunk 0 is a chain (`gHyruleFieldCastleDrawbridgeChainsDL`, params 0
	# and 1, drawn twice), the part after it the bridge (`gHyruleFieldCastleDrawbridgeDL`, params -1), each in its own model space:
	# the runtime turns and places them as the actors do. `--uv-8bit`: the actor path does not cut triangles, so the chains' quads (their
	# link texture repeats about sixteen times along each) are cut in the cook until every piece fits 8-bit texture coordinates.
	# `--append-lightning`: the beat's lightning bolt (`Environment_DrawLightning`), its last texture, drawn by no triangle.
	# Item_Shield (params 0, the Deku Shield lying in the flight over Kokiri Forest): gLinkChildDekuShieldDL of object_link_child, drawn by the
	# prologue's flight (game/src/main.rs draw_flight_shield).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/item_shield.prm --obj object_link_child --dl-off 0x224F8 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/hanebasi.prm --obj object_spot00_objects --dl-off 0xC0 --part-dl-off 0x430 --cutout --uv-8bit --append-lightning --segments "$(SEGMENTS)"
	# Chunk 1 of gossip.prm is En_Goroiwa's boulder (object_goroiwa gRollingRockDL), a live actor now.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/gossip.prm --obj object_gs --dl-off 0x950,0x9D0 --append-obj-model object_goroiwa:0x6B0 --segments "$(SEGMENTS)"
	# En_Kusa cuttable grass: geometry in object_kusa, texture in gameplay_keep
	# (segment 4, bound via --keep).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/grass.prm --obj object_kusa --keep gameplay_keep --dl-off 0x140 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/grass_bush.prm --obj gameplay_field_keep --bind 5:gameplay_field_keep --keep gameplay_keep --dl-off 0xB9D0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/grass_stump.prm --obj object_kusa --keep gameplay_keep --dl-off 0x2E0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --grass-bank $(ROOT)/data/grass.gkb --grass-models $(ROOT)/data/actors/grass_bush.prm,$(ROOT)/data/actors/grass.prm,$(ROOT)/data/actors/grass_stump.prm --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --dekubaba-bank $(ROOT)/data/actors/dekubaba.dbb --dekubaba-body $(ROOT)/data/actors/dekubaba.skm --segments "$(SEGMENTS)"
	# The Deku Baba object file itself: the bank test checks every cooked vertex against it.
	$(EXTRACT_BIN) "$(ROM)" --dump-file object_dekubaba --out $(ROOT)/data/actors/dekubaba-object.bin --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/deku_stick_get.prm --obj object_gi_stick --keep gameplay_keep --dl-off 0x4D0 --segments "$(SEGMENTS)"
	# Get-item models of the chest rewards (the original draws them through Item_DrawGetItem).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/slingshot_get.prm --obj object_gi_pachinko --keep gameplay_keep --dl-off 0x940 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/dungeon_map_get.prm --obj object_gi_map --keep gameplay_keep --dl-off 0x3C0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/compass_get.prm --obj object_gi_compass --keep gameplay_keep --dl-off 0x960,0xC50 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/small_key_get.prm --obj object_gi_key --keep gameplay_keep --dl-off 0x800 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/boss_key_get.prm --obj object_gi_bosskey --keep gameplay_keep --dl-off 0xCA0,0xF08 --segments "$(SEGMENTS)"
	# The Kokiri shop's Deku Seeds on the shelf (SI_DEKU_SEEDS_30: GetItem_Draw GID_DEKU_SEEDS, gGiSeedDL of object_gi_seed), bundled in chunk 242.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/seed_get.prm --obj object_gi_seed --keep gameplay_keep --dl-off 0x810 --sword-linear-uv 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/recovery_heart_get.prm --obj object_gi_heart --keep gameplay_keep --dl-off 0xE0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_0030.omsg --textid 0x0030 --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_00dc.omsg --textid 0x00dc --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_0066.omsg --textid 0x0066 --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_0067.omsg --textid 0x0067 --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_0060.omsg --textid 0x0060 --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_00c7.omsg --textid 0x00c7 --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_0055.omsg --textid 0x0055 --all-boxes --segments "$(SEGMENTS)"
	# Mido's house's chest rewards: the small rupees' get-item models (GetItem_DrawSmallRupee: the colour DL, then the shared inner and outer
	# geometry of object_gi_rupy) and their messages.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/rupee_green_get.prm --obj object_gi_rupy --keep gameplay_keep --dl-off 0x4A0,0x5E0,0x540,0x6F0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/rupee_blue_get.prm --obj object_gi_rupy --keep gameplay_keep --dl-off 0x4C0,0x5E0,0x560,0x6F0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_006f.omsg --textid 0x006F --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/chest_00cc.omsg --textid 0x00CC --all-boxes --segments "$(SEGMENTS)"
	# Link's held Deku Stick (gLinkChildLinkDekuStickDL in object_link_child), drawn without a texture slot: flat bark colour, lit by its own normals.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/link_stick.prm --obj object_link_child --keep gameplay_keep --dl-off 0x6CC0 --flat-textures --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/stick_0037.omsg --textid 0x0037 --all-boxes --segments "$(SEGMENTS)"
	# En_Kanban signpost: chunk 0 is the whole sign (the post is object_kanban DL 0xC30, the board is
	# gameplay_keep's gSignRectangularDL, 0x3D560, located in the ROM by its 81-command DL preceded by the
	# 39-entry gSignRectangularVtx); chunks 1 to 11 are the sign's parts (sDisplayLists, game/src/kanban.rs) the cut sign and its pieces draw.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/sign.prm --obj object_kanban --dl-off 0xC30 --keep gameplay_keep --keep-dl-off 0x3D560 --part-dl-off 0xCB0,0xDB8,0xE78,0xF38,0xFF8,0x10B8,0x11C0,0x12C8,0x13D0,0x1488,0x1540 --segments "$(SEGMENTS)"
	# En_Item00 rupees: gameplay_keep gRupeeDL (0x45150) with segment 8 pointed at
	# the per-colour 4x4 texture (sRupeeTex: green 0x44E50, blue 0x44E70, red 0x44E90).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/rupee_green.prm --obj gameplay_keep --dl-off 0x45150 --keep gameplay_keep --seg8-off 0x44E50 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/rupee_blue.prm --obj gameplay_keep --dl-off 0x45150 --keep gameplay_keep --seg8-off 0x44E70 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/rupee_red.prm --obj gameplay_keep --dl-off 0x45150 --keep gameplay_keep --seg8-off 0x44E90 --segments "$(SEGMENTS)"
	# The recovery heart drop: the item-drop quad (gItemDropDL) with gDropRecoveryHeartTex, 0x20D0 before the nut's; an alpha-edge cut-out.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/heart_drop.prm --obj gameplay_keep --keep gameplay_keep --dl-off 0x41D80 --seg8-off 0x40D80 --cutout --segments "$(SEGMENTS)"
	# Kokiri NPCs (En_Ko): gKm1Skel / gKw1Skel (object_km1 / object_kw1 @0xF0) with
	# the object_os_anime poses sOsAnimeLookup picks for a fresh save, in the
	# order game/src/actors.rs indexes: idle, lifting rock, stand-up, punching,
	# blocking, cutting grass, standing, sitting arms up, sitting. The boy adds
	# gKokiriWipingForeheadAnim (0x6A60), the clip type 0 plays while talking
	# (func_80A97D68); no girl type plays it.
	# With the Kokiri Emerald (sOsAnimeLookup's ENKO_FQS_CHILD_STONE column) the boy adds
	# gKokiriRecliningStandingAnim (0x8178), gKokiriStandingApprehensiveAnim (0x7064) and
	# gKokiriSittingCrossedArmsLegsAnim (0x6F9C), the girl gKokiriStandingHandOnChestAnim
	# (0x7FFC) and gKokiriStandingRightArmUpAnim (0x90EC).
	# EnKo_Draw points segments 8 / 9 at SETENVCOLOR stubs carrying the tunic and
	# boots colours (sModelInfo: boys (0,130,70)/(110,170,20), girls
	# (70,190,60)/(100,30,0)); the limb DLs branch into them.
	# Every skeleton also writes a reference contact sheet (host software render
	# of the extracted data: front/left/back/top, N64-truth vs cooked textures)
	# into data/preview/ -- the ground truth `tools/modelcheck.sh` lays the PS1
	# captures next to.
	@mkdir -p $(ROOT)/data/preview
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/kokiri_boy.skm --pack-clips --obj object_km1 --skel-off 0xF0 --anim-obj object_os_anime --anim-off 0x62DC,0x7830,0x9B64,0x879C,0x8F6C,0x7D94,0x9274,0x9028,0x91AC,0x6A60,0x8178,0x7064,0x6F9C --env-seg "8=0,130,70;9=110,170,20" --draw-setup 00182C10,C8112078,00000000,000000FF,FC127E03,FF0FF3FF --skm-preview $(ROOT)/data/preview/kokiri_boy.png --segments "$(SEGMENTS)"
	# Saria (En_Sa): gSariaSkel (object_sa @0xB1A0) with her Kokiri Forest idle, gSariaWaitArmsToSideAnim, then her greeting's gSariaRunAnim,
	# gSariaLookUpArmExtendedAnim and gSariaWaveAnim (EnSa_ChangeAnim with the cue ids 3, 1 and 2),
	# then her talk gestures, sAnimationInfo2 0..8 (EnSa_Animate: 0x1291C, 0x11580, 0x13008, 0x1186C, 0x14470, 0x14850, 0x11C38, 0x12100,
	# 0x15220; index 9 is the idle, clip 0), drawn as func_80034BA0 sets up; EnSa_Draw points segments 8/9 at the open eyes and 0x0A at
	# the closed mouth (SARIA_MOUTH_CLOSED2). Her head loads more vertices than one SKM mesh holds: --split-limbs.
	# En_Owl in Hyrule Field, using both rigs from object_owl.
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/owl_perch.skm --pack-clips --cutout --obj object_owl --skel-off 0x100B0 --anim-off 0xC8A0 --split-limbs --draw-setup 00182C10,C8112078,00000000,000000FF,FC127E03,FF0FF3FF --seg-off 8:0x89A8 --face-swaps 8:0x8DA8,0x91A8 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/owl_fly.skm --pack-clips --cutout --obj object_owl --skel-off 0xC0E8 --anim-off 0xC684,0x1168,0x15CC,0xC1C4 --split-limbs --draw-setup 00182C10,C8112078,00000000,000000FF,FC127E03,FF0FF3FF --seg-off 8:0x89A8 --face-swaps 8:0x8DA8,0x91A8 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/msg_0x2064.omsg --all-boxes --textid 0x2064 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/msg_0x2065.omsg --all-boxes --textid 0x2065 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/msg_0x2067.omsg --all-boxes --textid 0x2067 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/saria.skm --pack-clips --obj object_sa --skel-off 0xB1A0 --anim-off 0x21D8,0xEBB0,0xE908,0xF1D4,0x1291C,0x11580,0x13008,0x1186C,0x14470,0x14850,0x11C38,0x12100,0x15220 --split-limbs --draw-setup 00182C10,C8112078,00000000,000000FF,FC127E03,FF0FF3FF --seg-off 8:0x2F48,9:0x2F48,10:0x3588 --face-swaps 10:0x4448,0x4648,0x4C48/8:0x3C48,0x3848/9:0x3C48,0x3848 --skm-preview $(ROOT)/data/preview/saria.png --segments "$(SEGMENTS)"
	# The girl's head DL samples her eye texture through segment 0x0A
	# (EnKo_OverrideLimbDraw limb 15: gSPSegment(0x0A, sKw1Eyes[eyeTextureIndex]),
	# open eyes = gKw1EyeOpenTex @0xF4C); unbound, her face came out blank. Her blink (EnKo_Blink) swaps in
	# gKw1EyeHalfTex @0x1A0C and gKw1EyeClosedTex @0x1E0C.
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/kokiri_girl.skm --pack-clips --obj object_kw1 --skel-off 0xF0 --anim-obj object_os_anime --anim-off 0x62DC,0x7830,0x9B64,0x879C,0x8F6C,0x7D94,0x9274,0x9028,0x91AC,0x7FFC,0x90EC --env-seg "8=70,190,60;9=100,30,0" --draw-setup 00182C10,C8112078,000000F0,000000FF,FC127E03,FF0FF3FF --seg-off 10:0xF4C --resource-eyes object_kw1:10:0x1A0C,0x1E0C --skm-preview $(ROOT)/data/preview/kokiri_girl.png --segments "$(SEGMENTS)"
	# Fado (En_Ko ENKO_TYPE_CHILD_FADO): the girl's body with object_fa's head (sHead KO_FADO: gFaDL, eyes sFaEyes on segment 0x0A).
	# Only the head limb (15) is cooked, with the girl's clips: her draw poses this skeleton (the girl's limbs, then the head's
	# split continuation), draws the girl without her head on that pose and this head over it. Her head needs --split-limbs.
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/kokiri_fado.skm --pack-clips --obj object_kw1 --skel-off 0xF0 --anim-obj object_os_anime --anim-off 0x62DC,0x7830,0x9B64,0x879C,0x8F6C,0x7D94,0x9274,0x9028,0x91AC,0x7FFC,0x90EC --env-seg "8=70,190,60;9=100,30,0" --draw-setup 00182C10,C8112078,000000F0,000000FF,FC127E03,FF0FF3FF --hide-limbs 1,2,3,4,5,6,7,8,9,10,11,12,13,14,16,17,18,19,20 --resource-seg 7:object_fa:0,10:object_fa:0x240 --dl-override 15:0x2940 --limb-resource 15:7 --resource-eyes object_fa:10:0xD40,0x1140 --split-limbs --skm-preview $(ROOT)/data/preview/kokiri_fado.png --segments "$(SEGMENTS)"
	# Link's House: an OoT Type-1 (pre-rendered image) room -- geometry + the JPEG
	# background baked to a PS1 RGB16 image (--bg) + collision + spawn + env.
	$(EXTRACT_BIN) "$(ROM)" link_home_room_0 --prm $(ROOT)/data/rooms/link_home_room_0.prm \
		--bg $(ROOT)/data/rooms/link_home_room_0.bg \
		--col $(ROOT)/data/scenes/link_home_scene.col \
		--spawn $(ROOT)/data/scenes/link_home_scene.spawn \
		--spawns $(ROOT)/data/scenes/link_home_scene.spawns \
		--bgcam $(ROOT)/data/scenes/link_home_scene.bgcam \
		--env $(ROOT)/data/scenes/link_home_scene.oenv --segments "$(SEGMENTS)"
	# Link's House intro scripts. The first newly-created-save beat is
	# gLinkHouseIntroSleepCs (CS_INDEX_1/layer 5); Kokiri's Navi flythrough later
	# destinations to gLinkHouseIntroWakeUpCs (CS_INDEX_0/layer 4).
	$(EXTRACT_BIN) "$(ROM)" --linkhome-sleep-cs $(ROOT)/data/scenes/link_home_sleep.otcm --segments "$(SEGMENTS)"
	# Each prologue script's own commands (text, fades, music, rumble, light, MISC, destination) for the game's script reader.
	$(EXTRACT_BIN) "$(ROM)" --cs-script-of house-sleep --cs-script $(ROOT)/data/scenes/link_home_sleep.ocs --segments "$(SEGMENTS)"
	# The house's actor list (its pot, Obj_Tsubo params 0x4103: object_tsubo's gPot, scale 0.15) and the pot model,
	# drawn with Link asleep in the overhead still of the sleep beat (chunk 28, loaded for the beat).
	$(EXTRACT_BIN) "$(ROM)" link_home_room_0 --actors $(ROOT)/data/scenes/link_home_room_0.oact --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/house_pot.prm --obj object_tsubo --dl-off 0x17C0 --append-obj-model object_tsubo:0x1960 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --linkhome-wakeup-cs $(ROOT)/data/scenes/link_home_wakeup.otcm --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --cs-script-of house-wakeup --cs-script $(ROOT)/data/scenes/link_home_wakeup.ocs --segments "$(SEGMENTS)"
	# Hyrule Field new-game nightmare (`gHyruleFieldIntroNightmareCs`): Link's
	# dream beat before the Deku Tree sends Navi.
	$(EXTRACT_BIN) "$(ROM)" --hyrulefield-nightmare-cs $(ROOT)/data/scenes/spot00_intro_nightmare.otcm --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --cs-script-of nightmare --cs-script $(ROOT)/data/scenes/spot00_intro_nightmare.ocs --segments "$(SEGMENTS)"
	# Kokiri Forest new-game Navi flythrough (`gKokiriForestIntroNaviFlyingCs`):
	# the outdoor opening camera where Navi leaves the Deku Tree and heads toward
	# Link's House.
	$(EXTRACT_BIN) "$(ROM)" --kokiri-navi-cs $(ROOT)/data/scenes/spot04_navi_opening.otcm --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --cs-script-of navi-flight --cs-script $(ROOT)/data/scenes/spot04_navi_opening.ocs --segments "$(SEGMENTS)"
	# Saria's greeting outside Link's House (gKokiriForestSariaGreetingCs): camera and cues, and the script's text and MISC commands.
	$(EXTRACT_BIN) "$(ROM)" --kokiri-saria-greeting-cs $(ROOT)/data/scenes/spot04_saria_greeting.otcm --cs-script $(ROOT)/data/scenes/spot04_saria_greeting.ocs --segments "$(SEGMENTS)"
	# The Great Deku Tree's ending: the scripts of spot04's cutscene layers 5 (the blue warp's arrival, CS_INDEX_1: Part1), 4 (Part7) and
	# 6 (Part9), each as camera and cues (player-relative cameras kept) and the script's text, MISC, destination and transition commands;
	# and layer 5's own spawn list (the warp's arrival point, Door_Warp1 entering ENTR_KOKIRI_FOREST_0 with CS_INDEX_1).
	@for layer in 4 5 6; do $(EXTRACT_BIN) "$(ROM)" --scene-layer-cs spot04_scene $$layer $(ROOT)/data/scenes/spot04_cs$$layer.otcm $(ROOT)/data/scenes/spot04_cs$$layer.ocs --segments "$(SEGMENTS)" || exit 1; done
	@for layer in 4 5 6; do $(EXTRACT_BIN) "$(ROM)" --scene-layer-env spot04_scene $$layer $(ROOT)/data/scenes/spot04_cs$$layer.oenv --segments "$(SEGMENTS)" || exit 1; done
	$(EXTRACT_BIN) "$(ROM)" --scene-layer-spawns spot04_scene 5 $(ROOT)/data/scenes/spot04_cs5.spawns --segments "$(SEGMENTS)"
	# Each part's room 1 actor list (spot04 room 1's alternate headers 3, 4, 5 = scene layers 4, 5, 6): Door_Warp1 WARP_DESTINATION on
	# layer 5 (DoorWarp1_SetupWarp) and Demo_Effect's light on layer 6 (DEMO_EFFECT_LIGHT, params 0x2112) are read from there (ending.rs).
	$(EXTRACT_BIN) "$(ROM)" spot04_room_1 --actors $(ROOT)/data/scenes/spot04_cs4_room_1.oact --actors-layer 3 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" spot04_room_1 --actors $(ROOT)/data/scenes/spot04_cs5_room_1.oact --actors-layer 4 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" spot04_room_1 --actors $(ROOT)/data/scenes/spot04_cs6_room_1.oact --actors-layer 5 --segments "$(SEGMENTS)"
	# The creation story the ending's destinations enter between its Kokiri parts (CutsceneCmd_Destination, z_demo.c): the cutscene map's
	# layers 5 (Part2, Ganondorf's vision), 4 (Part3, the goddesses' descent) and 6 (Part8, the Triforce), Gerudo Valley's 5 (Part4) and
	# 4 (Part5, Din), Death Mountain Trail's 4 (Part6, Nayru): each script (camera and cues, and its own commands), the layer's light
	# settings, its spawn list and room 0's actors on the layer (alternate header layer - 1). Kokiri Forest's layers 4 and 6 spawn lists:
	# Farore (Part7) and the Emerald (Part9) enter the scene again. ending_spawns.bin is spawn 0 of each part's layer in ending::PART_SPAWN order.
	@for sl in hiral_demo:4 hiral_demo:5 hiral_demo:6 spot09:4 spot09:5 spot16:4; do s=$${sl%%:*}; l=$${sl##*:}; \
		$(EXTRACT_BIN) "$(ROM)" --scene-layer-cs $${s}_scene $$l $(ROOT)/data/scenes/$${s}_cs$$l.otcm $(ROOT)/data/scenes/$${s}_cs$$l.ocs --segments "$(SEGMENTS)" || exit 1; \
		$(EXTRACT_BIN) "$(ROM)" --scene-layer-env $${s}_scene $$l $(ROOT)/data/scenes/$${s}_cs$$l.oenv --segments "$(SEGMENTS)" || exit 1; \
		$(EXTRACT_BIN) "$(ROM)" --scene-layer-spawns $${s}_scene $$l $(ROOT)/data/scenes/$${s}_cs$$l.spawns --segments "$(SEGMENTS)" || exit 1; \
		$(EXTRACT_BIN) "$(ROM)" $${s}_room_0 --actors $(ROOT)/data/scenes/$${s}_cs$${l}_room_0.oact --actors-layer $$(($$l - 1)) --segments "$(SEGMENTS)" || exit 1; \
	done
	@for l in 4 6; do $(EXTRACT_BIN) "$(ROM)" --scene-layer-spawns spot04_scene $$l $(ROOT)/data/scenes/spot04_cs$$l.spawns --segments "$(SEGMENTS)" || exit 1; done
	@for f in hiral_demo_cs5 hiral_demo_cs4 spot09_cs5 spot09_cs4 spot16_cs4 spot04_cs4 hiral_demo_cs6 spot04_cs6; do head -c 14 $(ROOT)/data/scenes/$$f.spawns; done > $(ROOT)/data/scenes/ending_spawns.bin
	# Hyrule Field's first-arrival pan (gHyruleFieldIntroCs, z_demo.c sEntranceCutsceneTable: ENTR_HYRULE_FIELD_3 with EVENTCHKINF_A0 clear).
	$(EXTRACT_BIN) "$(ROM)" --scene-offset-cs spot00_scene 0x13AA0 $(ROOT)/data/scenes/spot00_intro.otcm $(ROOT)/data/scenes/spot00_intro.ocs --segments "$(SEGMENTS)"
	# Saria's farewell on the bridge (gLostWoodsFairyOcarinaCs, spot10 layer 4: ENTR_LOST_WOODS_0 with CS_INDEX_0; game/src/farewell.rs).
	$(EXTRACT_BIN) "$(ROM)" --scene-layer-cs spot10_scene 4 $(ROOT)/data/scenes/spot10_cs4.otcm $(ROOT)/data/scenes/spot10_cs4.ocs --segments "$(SEGMENTS)"
	# Its layer's own spawn list (spawn 0: the bridge, room 5), Saria's bridge skeleton (Demo_Sa, DemoSa_InitBridge: object_sa with
	# gSariaWaitOnBridgeAnim, gSariaHoldOcarinaAnim, gSariaGiveLinkOcarinaAnim, gSariaHoldOutOcarinaAnim; SARIA_EYE_SAD gSariaEyeSadTex on
	# segments 8 and 9, SARIA_MOUTH_CLOSED gSariaMouthClosedTex on 10), Link's right hand holding the Fairy Ocarina (object_link_child
	# gLinkChildRightHandHoldingFairyOcarinaNearDL, sPlayerRightHandOcarinaDLs: his hand from cue 17 on), his cue poses
	# (farewell::link_pose) and room 5's layer 4 actors (sceneLayer 4 is the actor list's layer 3: Demo_Sa's spawn).
	$(EXTRACT_BIN) "$(ROM)" --scene-layer-spawns spot10_scene 4 $(ROOT)/data/scenes/spot10_cs4.spawns --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/saria_bridge.skm --pack-clips --obj object_sa --skel-off 0xB1A0 --anim-off 0x1113C,0x140BC,0x135EC,0x13CD8 --limb-alt 15:0x7B80 --face-swaps 8:0x3848/9:0x3848 --split-limbs --draw-setup 00182C10,C8112078,00000000,000000FF,FC127E03,FF0FF3FF --seg-off 8:0x4E48,9:0x4E48,10:0x3348 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/link_ocarina_hand.prm --obj object_link_child --keep gameplay_keep --dl-off 0x15BA8 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --farewell-link-bank $(ROOT)/data/actors/farewell_link.skm --pack-clips --segments "$(SEGMENTS)"
	# Free play on the Fairy Ocarina (scene_actors/ocarina.rs): okarina_start, okarina_swing and okarina_end, in the Ocarina owner's image.
	$(EXTRACT_BIN) "$(ROM)" --ocarina-bank $(ROOT)/data/actors/ocarina_link.skm --pack-clips --segments "$(SEGMENTS)"
	# Its voice (NA_SE_OC_OCARINA, the Fairy Ocarina at OCARINA_PITCH_C4): the table in the image, the ADPCM in chunk 172.
	$(EXTRACT_BIN) "$(ROM)" --ocarina-voice $(ROOT)/data/audio/ocarina_voice.bin --segments "$(SEGMENTS)"
	# B's "Stop" label while it plays (DO_ACTION_STOP) and the "Throw" label it borrows the cell of, put back after.
	$(EXTRACT_BIN) "$(ROM)" --ocarina-labels $(ROOT)/data/actors/ocarina_labels.bin --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" spot10_room_5 --actors $(ROOT)/data/scenes/spot10_cs4_room_5.oact --actors-layer 3 --segments "$(SEGMENTS)"
	# The ending's Link poses (player cues 11, 10, 8 and 9: clink_demo_standup_wait, standup, get2, get3; the blue warp's arrival: okarina_warp_goal) and the Kokiri Emerald
	# (Demo_Effect DEMO_EFFECT_JEWEL_KOKIRI: object_gi_jewel's setting and gem with the actor's own colours, generated coordinates).
	$(EXTRACT_BIN) "$(ROM)" --ending-link-bank $(ROOT)/data/actors/ending_link.skm --pack-clips --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/kokiri_emerald.prm --obj object_gi_jewel --keep gameplay_keep --dl-off 0x10E0,0x1240 --sword-linear-uv --segments "$(SEGMENTS)"
	# Farore (Demo_Effect DEMO_EFFECT_GOD_LGT_FARORE, DemoEffect_DrawGodLgt): the aura and the light shower (DemoEffect_DrawLgtShower) with their colours baked as light, and the goddess.
	# Demo_Effect's green light (DEMO_EFFECT_LIGHT, DemoEffect_DrawLightEffect): gEffFlash1DL of gameplay_keep with its colours baked as light; Din's creation
	# fireball's blue orb (Demo_Effect BLUE_ORB, the same light in its colours) takes its place in the cutscene map's bundle (no creation scene places the light).
	# One actor slot set holds the aura, the light and the shower (vram::ENDING_SET): the aura carries the light's texture as its 2 and the shower's as its 3
	# (`--append-textures`), and the light and shower keep none of their own (`--tex-base`); god_lgt_aura_orb.prm carries the blue orb instead, for bundle 269.
	# The textured cooks in data/actors/carried/ are only the carried textures' source; `--check-carried` proves each carried texture and its user.
	@mkdir -p $(ROOT)/data/actors/carried
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/carried/demo_effect_light.prm --obj gameplay_keep --keep gameplay_keep --dl-off 0x105D0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/carried/blue_orb.prm --obj gameplay_keep --keep gameplay_keep --dl-off 0x105D0 --blue-orb --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/carried/lgt_shower.prm --obj object_efc_lgt_shower --dl-off 0x11D0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/god_lgt_aura.prm --obj object_god_lgt --dl-off 0x330 --append-textures $(ROOT)/data/actors/carried/demo_effect_light.prm,$(ROOT)/data/actors/carried/lgt_shower.prm --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/god_lgt_aura_orb.prm --obj object_god_lgt --dl-off 0x330 --append-textures $(ROOT)/data/actors/carried/blue_orb.prm,$(ROOT)/data/actors/carried/lgt_shower.prm --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/god_lgt_body.prm --obj object_god_lgt --keep gameplay_keep --dl-off 0x3C50 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/lgt_shower.prm --obj object_efc_lgt_shower --dl-off 0x11D0 --tex-base 3 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/demo_effect_light.prm --obj gameplay_keep --keep gameplay_keep --dl-off 0x105D0 --tex-base 2 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/blue_orb.prm --obj gameplay_keep --keep gameplay_keep --dl-off 0x105D0 --blue-orb --tex-base 2 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) --check-carried $(ROOT)/data/actors/god_lgt_aura.prm 2 $(ROOT)/data/actors/carried/demo_effect_light.prm $(ROOT)/data/actors/demo_effect_light.prm
	$(EXTRACT_BIN) --check-carried $(ROOT)/data/actors/god_lgt_aura.prm 3 $(ROOT)/data/actors/carried/lgt_shower.prm $(ROOT)/data/actors/lgt_shower.prm
	$(EXTRACT_BIN) --check-carried $(ROOT)/data/actors/god_lgt_aura_orb.prm 2 $(ROOT)/data/actors/carried/blue_orb.prm $(ROOT)/data/actors/blue_orb.prm
	$(EXTRACT_BIN) --check-carried $(ROOT)/data/actors/god_lgt_aura_orb.prm 3 $(ROOT)/data/actors/carried/lgt_shower.prm $(ROOT)/data/actors/lgt_shower.prm
	# Deku Tree intro cutscene camera (used only with the `dekucs` feature). The
	# room positional makes the tool also write a PRM; aim it at data/ (gitignored)
	# so it never lands in the repo root.
	$(EXTRACT_BIN) "$(ROM)" ydan_room_0 --prm $(ROOT)/data/rooms/ydan_room_0.prm \
		--cs $(ROOT)/data/scenes/ydan_scene.otcm --segments "$(SEGMENTS)"
	@$(MAKE) --no-print-directory ydan-extract ROOT="$(ROOT)" ROM="$(ROM)"
	@$(MAKE) --no-print-directory ydan-boss-extract ROOT="$(ROOT)" ROM="$(ROM)"
	@$(MAKE) --no-print-directory nut-extract ROOT="$(ROOT)" ROM="$(ROM)"
	@$(MAKE) --no-print-directory st-extract ROOT="$(ROOT)" ROM="$(ROM)"
	@$(MAKE) --no-print-directory hintnuts-extract ROOT="$(ROOT)" ROM="$(ROM)"
	# Gameplay child Link on a fresh save: no sword on B and no shield, so the
	# sheath limb draws nothing and both hands are open (--equip newgame; the
	# limb-DL choice Player_OverrideLimbDrawGameplayDefault makes, z_player_lib.c).
	# --equip kokiri / kokiri-deku give the later equipment states.
	$(EXTRACT_BIN) "$(ROM)" --skm $(ROOT)/data/link.skm --equip newgame --skm-preview $(ROOT)/data/preview/child_link.png --pack-clips --sparse-streams --half-rate-from 29 --half-rate-keep 2 --segments "$(SEGMENTS)"
	# Adult Link (object_link_boy): the title's Epona rider, Master Sword sheathed
	# + Hylian Shield on his back, hands closed on the reins (--equip title-adult).
	$(EXTRACT_BIN) "$(ROM)" --skm $(ROOT)/data/link_adult.skm --skeleton object_link_boy --equip title-adult --skm-preview $(ROOT)/data/preview/adult_link.png --pack-clips --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --audio $(ROOT)/data/audio --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --fnt $(ROOT)/data/fonts/oot.fnt --segments "$(SEGMENTS)"
	# One real NES (English) message for the textbox renderer: textId 0x0140,
	# Navi's "The Great Deku Tree has summoned you!" (decoded from the ROM's
	# message table). Override the message with --textid 0xNNNN.
	@mkdir -p $(ROOT)/data/text
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/navi_summons.omsg --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/msg_0xA4.omsg --all-boxes --textid 0xA4 --segments "$(SEGMENTS)"
	# Opening Deku Tree/Navi dialogue (real message-table text).
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/deku_navi_call.omsg --all-boxes --textid 0x1099 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/deku_navi_words.omsg --all-boxes --textid 0x109A --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/intro_deep_forest.omsg --all-boxes --textid 0x109D --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/intro_kokiri_children.omsg --all-boxes --textid 0x109E --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/intro_no_fairy.omsg --all-boxes --textid 0x109F --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/navi_hello_wakeup.omsg --all-boxes --textid 0x1095 --segments "$(SEGMENTS)"
	# Kokiri Forest gameplay dialogue: the 8 room-0 En_Kanban signs (textId =
	# params | 0x300), the En_Wonder_Talk2 trigger (0x218), and the fresh-save
	# En_Ko lines (EnKo_GetTextIdChild) for the room-0 types: fresh save, then KO_LATER_IDS.
	# The eight directional signposts (En_A_Obj type A_OBJ_SIGNPOST_ARROW, textId = params >> 8 | 0x300): 0x33D 0x343 0x310 0x33C 0x314 0x33F 0x31E 0x33E.
	for id in 0x609 0x312 0x341 0x31F 0x336 0x338 0x340 0x337 0x320 0x345 0x218 0x71B1 0x1004 0x1005 0x1007 0x1008 0x100A 0x100C 0x100E 0x10D7 0x33D 0x343 0x310 0x33C 0x314 0x33F 0x31E 0x33E $(FIELD_SIGN_IDS) $(KO_LATER_IDS) $(NAVI_HINT_IDS) $(SARIA_IDS) $(ENDING_IDS) $(HOUSE_KO_IDS) $(FAREWELL_IDS); do \
	  $(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/msg_$$id.omsg --all-boxes --textid $$id --segments "$(SEGMENTS)"; done
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/navi_hey_cmon.omsg --all-boxes --textid 0x1096 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/navi_self_intro.omsg --all-boxes --textid 0x1000 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/navi_deku_summoned.omsg --all-boxes --textid 0x1098 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/gossip_stone.omsg --all-boxes --textid 0x2053 --segments "$(SEGMENTS)"
	# Gameplay HUD: Link's heart sprite (gHeartFullTex, 16x16 IA8 -> red-tinted).
	$(EXTRACT_BIN) "$(ROM)" --hud-heart $(ROOT)/data/textures/heart.ospr --segments "$(SEGMENTS)"
	# Rupee counter: the icon (gRupeeCounterIconTex) + the counter digit glyphs.
	$(EXTRACT_BIN) "$(ROM)" --hud-rupee $(ROOT)/data/textures/rupee_icon.ospr --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --hud-digits $(ROOT)/data/textures/counter_digits.ospr --segments "$(SEGMENTS)"
	# A/B/C button circles + empty C arrows, the C-up Navi label and the Check/Speak
	# action labels (one grey-ramp atlas), and the message textbox backgrounds.
	$(EXTRACT_BIN) "$(ROM)" --hud-buttons $(ROOT)/data/textures/hud_buttons.ospr --segments "$(SEGMENTS)"
	# Navi's wing quads (EnElf's skeleton and animation) and her wing and glow textures.
	$(EXTRACT_BIN) "$(ROM)" --navi-fx $(ROOT)/data/actors/navi_fx.nfx --segments "$(SEGMENTS)"
	# EffectSsHitMark's pictures (gEffHitMark1..16Tex: the white mark's eight, the dust mark's eight).
	$(EXTRACT_BIN) "$(ROM)" --hit-mark $(ROOT)/data/textures/hit_mark.hmk --segments "$(SEGMENTS)"
	# C-button item icons (icon_item_static: Deku Stick, Deku Nut, Slingshot; RGBA32 -> 15 colours).
	$(EXTRACT_BIN) "$(ROM)" --item-icons $(ROOT)/data/textures/item_icons.itm --segments "$(SEGMENTS)"
	# Kokiri Forest's area map (map_grand_static, gMapData's area 4: SCENE_KOKIRI_FOREST - SCENE_HYRULE_FIELD) and the compass arrow.
	$(EXTRACT_BIN) "$(ROM)" --minimap $(ROOT)/data/textures/minimap_kokiri.mmp --minimap-index 4 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --minimap $(ROOT)/data/textures/minimap_woods.mmp --minimap-index 10 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --minimap $(ROOT)/data/textures/minimap_field.mmp --minimap-index 0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --hud-textbox $(ROOT)/data/textures/hud_textbox.ospr --segments "$(SEGMENTS)"
	# Actor shadow textures: gCircleShadowTex and gFootShadowTex (gameplay_keep).
	$(EXTRACT_BIN) "$(ROM)" --shadow-textures $(ROOT)/data/textures/shadows.ospr --segments "$(SEGMENTS)"
	# Title moon (gMoonTex, 64x64 IA8 in gameplay_keep -> pale-yellow textured billboard).
	$(EXTRACT_BIN) "$(ROM)" --moon $(ROOT)/data/textures/moon.ospr --segments "$(SEGMENTS)"
	# File-select "Please Select a File" header (gFileSelPleaseSelectAFileENGTex, 128x16 IA8).
	$(EXTRACT_BIN) "$(ROM)" --filesel-header $(ROOT)/data/textures/filesel_header.ospr --segments "$(SEGMENTS)"
	# File-select buttons / controls strip / selection highlight / window (ovl_file_choose CM_MAIN).
	$(EXTRACT_BIN) "$(ROM)" --filesel-sprites $(ROOT)/data/textures --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --ttl $(ROOT)/data/title.ttl --segments "$(SEGMENTS)"
	# Title/intro assets: Hyrule Field (spot00) backdrop + its env, the skydome
	# colours, the cutscene camera spline (gHyruleFieldTitleScreenCs), and Epona.
	# --bake-layer 6: the title's own trees, bushes and rocks (layer 7: En_Wood02, Obj_Mure2), off outside the title.
	$(EXTRACT_BIN) "$(ROM)" spot00_room_0 --prm $(ROOT)/data/rooms/spot00_room_0.prm --uv-narrow --bake-layer 6 \
		--env $(ROOT)/data/scenes/spot00_scene.oenv --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --titlecam $(ROOT)/data/title.otcm --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --cs-script-of title --cs-script $(ROOT)/data/title.ocs --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --sky $(ROOT)/data/textures/sky.osky --segments "$(SEGMENTS)"
	# The real textured skydome (vr_fine0..3 faces, 2x downsampled, 8-bit) for the title.
	$(EXTRACT_BIN) "$(ROM)" --skybox $(ROOT)/data/textures/skybox.oskb --segments "$(SEGMENTS)"
	# The creation story's skies (ending::PART_SKY): Death Mountain Trail's day sky, the cutscene map's vr_holy0 and vr_holy1 with their bottom faces.
	$(EXTRACT_BIN) "$(ROM)" --story-sky day $(ROOT)/data/textures/skybox_day.oskb --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --story-sky holy $(ROOT)/data/textures/skybox_holy.oskb --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --story-sky cloud $(ROOT)/data/textures/skybox_cloud.oskb --segments "$(SEGMENTS)"
	# The title layer's own 4 light settings (spot00 altHeaders[6]; cs switches 0->1->3).
	$(EXTRACT_BIN) "$(ROM)" --title-env $(ROOT)/data/scenes/spot00_title.oenv --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --nightmare-env $(ROOT)/data/scenes/spot00_nightmare.oenv --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --epona $(ROOT)/data/epona.prm --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --epona-skin $(ROOT)/data/epona.prmk --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --zelda-horse-skin $(ROOT)/data/horse_zelda.prmk --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --ganon-horse-skin $(ROOT)/data/horse_ganon.prmk --segments "$(SEGMENTS)"
	# The creation story's vision (story.rs): En_Viewer type 6's galloping horse, type 5's riding Ganondorf (gYoungGanondorfHorsebackRideAnim
	# alone), the flames they ride through (gEffFire1DL, EnViewer_DrawFireEffects) and his cape (ovl_En_Ganon_Mant, mant.rs).
	$(EXTRACT_BIN) "$(ROM)" --ganon-gallop-skin $(ROOT)/data/horse_ganon_gallop.prmk --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/ganondorf_ride.skm --pack-clips \
		--draw-setup 00182C10,C8112078,FFFFFFFF,1E691B00,FC127E03,FF0FF3FF \
		--obj object_gndd --skel-off 0x119E8 --anim-off 0x5B4 --eye-off 0xF178 --limb-alt 5:0xE1A8 --prefilter-tiling 3 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/story_fire.prm --obj gameplay_keep --keep gameplay_keep --dl-off 0x52A10 --segments "$(SEGMENTS)"
	# The cape carries the vision's lightning bolt after its own texture, the valley's bridge sides the valley's (`story.rs` storm).
	$(EXTRACT_BIN) "$(ROM)" --ganon-mant $(ROOT)/data/actors/ganon_mant.prm --segments "$(SEGMENTS)"
	# The creation story's goddesses, Triforce and rain (story.rs): Din's and Nayru's auras with their colours, the Triforce and its light
	# column (object_triforce_spot), Demo_Kankyo's blue rain (object_efc_star_field's DL_000080).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/god_lgt_aura_din.prm --obj object_god_lgt --dl-off 0x330 --goddess din --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/god_lgt_aura_nayru.prm --obj object_god_lgt --dl-off 0x330 --goddess nayru --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/triforce.prm --obj object_triforce_spot --dl-off 0x600 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/triforce_column.prm --obj object_triforce_spot --dl-off 0x840 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/blue_rain.prm --obj object_efc_star_field --dl-off 0x80 --segments "$(SEGMENTS)"
	# Gerudo Valley's bridge sides (Bg_Spot09_Obj params 0), Din's rocks (Demo_Kankyo ROCK_1 to _5), Death Mountain's cloud ring
	# (Bg_Spot16_Doughnut, gDeathMountainCloudCircleNormalDL).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/valley_bridge_sides.prm --obj object_spot09_obj --dl-off 0x100 --append-lightning --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/din_rock.prm --obj object_efc_star_field --dl-off 0xDE0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/trail_cloud_ring.prm --obj object_efc_doughnut --dl-off 0xFC0 --segments "$(SEGMENTS)"
	# Nayru's light rings (Demo_Effect LIGHTRING_EXPANDING, gGoldenGoddessLightRingDL).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/light_ring.prm --obj object_light_ring --dl-off 0x190 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/crystal_light.prm --obj object_efc_crystal_light --dl-off 0x980 --segments "$(SEGMENTS)"
	# Din's creation fireball (Demo_Effect FIRE_BALL, gCreationFireBallDL), baked in its round mask's space.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/fire_ball.prm --obj object_efc_fire_ball --dl-off 0x40 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/zelda_horse.skm --pack-clips \
		--draw-setup 00182C10,C8112078,000000F6,1E691B00,FC127E03,FF0FF3FF \
		--obj object_zl4 --skel-off 0xE038 \
		--anim-obj object_opening_demo1 --anim-off 0x450,0x1410 \
		--seg-off 8:0x42F0,9:0x3EF0,10:0x4EF0 \
		--dl-override 2:0xC410 --hide-limbs 3,5,7,8,9 --face-swaps 8:0x2EF0,0x32F0,0x36F0/9:0x2EF0,0x32F0,0x36F0/10:0x52F0 \
		--skm-preview $(ROOT)/data/preview/zelda_rider.png \
		--segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/impa_horse.skm --pack-clips \
		--draw-setup 00182C10,C8112078,FFFFFFFF,000000FF,FC127E03,FF0FF3FF \
		--obj object_im --skel-off 0xF788 \
		--anim-obj object_opening_demo1 --anim-off 0x29CC,0x2574 \
		--seg-off 8:0x7210,9:0x7210 --dl-override 16:0xD0D8 \
		--skm-preview $(ROOT)/data/preview/impa_rider.png \
		--segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/ganondorf_horse.skm --pack-clips \
		--draw-setup 00182C10,C8112078,FFFFFFFF,1E691B00,FC127E03,FF0FF3FF \
		--obj object_gndd --skel-off 0x119E8 --anim-off 0x2928,0x1D28,0xF54,0x14F4,0x8A0,0xBC8,0x5B4 --eye-off 0xF178 --limb-alt 5:0xE1A8 --prefilter-tiling 3 \
		--skm-preview $(ROOT)/data/preview/ganondorf_rider.png \
		--segments "$(SEGMENTS)"
	@$(MAKE) --no-print-directory kokiri-shop-extract keeper-extract mouth-extract bank-extract pause-extract shield-extract guard-extract hurt-extract focus-extract ledge-extract chest-light-extract ROOT="$(ROOT)" ROM="$(ROM)"
	# After the sub-extracts: --scene-scn reads files they write (kokiri_shop_scene.spawns from kokiri-shop-extract), so a clean tree failed here when this ran earlier.
	@$(MAKE) --no-print-directory scenes-cook ROOT="$(ROOT)" ROM="$(ROM)"

guard-extract: $(EXTRACT_BIN)
ifneq ($(MOVING_GUARD),)
	$(EXTRACT_BIN) "$(ROM)" --target-guard-bank "$(ROOT)/data/target-guard.skm" --pack-clips --segments "$(SEGMENTS)"
endif
	$(EXTRACT_BIN) "$(ROM)" $(if $(GUARD_STAB),--crouch-guard-bank,--guard-bank) "$(COOKED_GUARD_BANK)" --pack-clips --share-streams --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --game-over-ui "$(ROOT)/data/game-over.ogov" --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --hud-health "$(ROOT)/data/textures/health.hrt" --segments "$(SEGMENTS)"

shield-extract:
	@test -x "$(EXTRACT_BIN)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/deku_shield.prm --obj object_gi_shield_1 --dl-off 0xA50 --keep gameplay_keep --shield-linear-uv 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/kokiri_shop_shelves.prm --obj object_shop_dungen --dl-off 0xB80 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" kokiri_shop_room_0 --bgcam $(ROOT)/data/scenes/kokiri_shop_browsing.bgcam --viewpoint-camera-index 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --skm $(ROOT)/data/link.skm --equip newgame --pack-clips --sparse-streams --half-rate-from 29 --half-rate-keep 2 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/shield_009f.omsg --textid 0x009f --all-boxes 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/shield_0089.omsg --textid 0x0089 --all-boxes 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/shield_0085.omsg --textid 0x0085 --all-boxes 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/shield_0086.omsg --textid 0x0086 --all-boxes 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/shield_004c.omsg --textid 0x004c --all-boxes 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/shield_006b.omsg --textid 0x006b --all-boxes 1 --segments "$(SEGMENTS)"
	# The shelf's other seven items (game/src/shop_goods.rs, shop_assets.rs): the get-item models EnGirlA draws that no other
	# get-item cooks (GetItem_Draw GID_ARROWS_5 gGiArrowSmallDL, GID_ARROWS_10 gGiArrowMediumDL, GID_RECOVERY_HEART
	# gGiRecoveryHeartDL), then each item's description and buy prompt and the quick-buy thanks (0x84).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/arrows_small_get.prm --obj object_gi_arrow --keep gameplay_keep --dl-off 0x340 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/arrows_medium_get.prm --obj object_gi_arrow --keep gameplay_keep --dl-off 0xB90 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/recovery_heart_get.prm --obj object_gi_heart --keep gameplay_keep --dl-off 0xE0 --segments "$(SEGMENTS)"
	for id in $(SHOP_TEXT_IDS); do \
	  $(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/shop_$$id.omsg --textid 0x$$id --all-boxes 1 --segments "$(SEGMENTS)" || exit 1; \
	done

clean:
	cd $(GAME) && cargo clean
	rm -rf $(DIST)

hurt-extract:
	$(EXTRACT_BIN) "$(ROM)" --hurt-bank "$(ROOT)/data/hurt.skm" --pack-clips --sparse-streams --segments "$(SEGMENTS)"

# Targeting clips are scene resources; they never enlarge the resident image.
focus-extract: $(EXTRACT_BIN)
	$(EXTRACT_BIN) "$(ROM)" --focus-bank "$(ROOT)/data/focus.skm" --pack-clips --sparse-streams --segments "$(SEGMENTS)"

# The universal clip bank (CHUNK_CLIPS, 240): ledge, vine, free-climb and block clips, both weapon variants, packed. Every combat scene loads it once above the
# hurt clips; arena-check proves it fits in every scene.
ledge-extract: $(EXTRACT_BIN)
	$(EXTRACT_BIN) "$(ROM)" --clip-bank "$(ROOT)/data/actors/clips.skm" --pack-clips --share-streams --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --clip-bank-no-blocks "$(ROOT)/data/actors/clips_no_blocks.skm" --pack-clips --sparse-streams --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --clip-bank-lair "$(ROOT)/data/actors/clips_lair.skm" --pack-clips --delta-streams --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --clip-bank-tree "$(ROOT)/data/actors/clips_tree.skm" --pack-clips --sparse-streams --segments "$(SEGMENTS)"

# Inside the Deku Tree (ydan): room 0 mesh, scene collision, spawns, light settings and the
# room 0 actor list. The mesh and collision stream as chunks 48 and 49; the spawn list and
# the light rig are embedded in the resident image (game/src/main.rs).
ydan-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/rooms $(ROOT)/data/scenes
	$(EXTRACT_BIN) "$(ROM)" --deku-minimaps $(ROOT)/data/textures --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" ydan_room_0 --prm $(ROOT)/data/rooms/ydan_room_0.prm --bake-actors --room-minimaps $(ROOT)/data/textures \
		--col $(ROOT)/data/scenes/ydan_scene.col --trn $(ROOT)/data/scenes/ydan_scene.trn \
		--spawn $(ROOT)/data/scenes/ydan_scene.spawn --spawns $(ROOT)/data/scenes/ydan_scene.spawns \
		--env $(ROOT)/data/scenes/ydan_scene.oenv --env-first 1 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" ydan_room_0 --actors $(ROOT)/data/scenes/ydan_room_0.oact --segments "$(SEGMENTS)"
	@for r in 1 2 3 4 5 6 7 8 9 10 11; do \
		$(EXTRACT_BIN) "$(ROM)" ydan_room_$$r --prm $(ROOT)/data/rooms/ydan_room_$$r.prm --bake-actors --room-minimaps $(ROOT)/data/textures --segments "$(SEGMENTS)" || exit 1; \
		$(EXTRACT_BIN) "$(ROM)" ydan_room_$$r --actors $(ROOT)/data/scenes/ydan_room_$$r.oact --segments "$(SEGMENTS)" || printf 'OACT\001\000\000\000' > $(ROOT)/data/scenes/ydan_room_$$r.oact; \
	done
	@mkdir -p $(ROOT)/data/actors
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/deku_web_floor.prm --obj object_ydan_objects --keep gameplay_keep --dl-off 0x61B0 --texel-alpha ydan_scene --segments "$(SEGMENTS)"
	# The wall web (gDTWebWallDL, Bg_Ydan_Sp kind 1), drawn by the Puzzles owner.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/deku_web_wall.prm --obj object_ydan_objects --keep gameplay_keep --dl-off 0x5F40 --texel-alpha ydan_scene --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/deku_web_fragment.prm --obj object_ydan_objects --keep gameplay_keep --dl-off 0x3850 --texel-alpha ydan_scene --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --web-floor-col $(ROOT)/data/actors/deku_web_floor.col --segments "$(SEGMENTS)"
	# Obj_Syokudai (oot-puzzles): the wooden torch (gWoodenTorchDL) and the flame billboard (gEffFire1DL, scaled 0.0027 by the actor; the actor draws it with prim 255 255 0 and env 255 0 0, here a cutout intensity texture tinted orange).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/torch_wooden.prm --obj object_syokudai --dl-off 0x870 --segments "$(SEGMENTS)"
	# The room bundles' models: the golden and timed torch stands (Obj_Syokudai types 0 and 1), Bg_Ydan_Hasi's sliding platform, water plane and
	# three rising platforms, Bg_Ydan_Maruta's spiked log.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/torch_golden.prm --obj object_syokudai --dl-off 0x3A0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/torch_timed.prm --obj object_syokudai --dl-off 0xB90 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/hasi_sliding.prm --obj object_ydan_objects --dl-off 0x7508 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/hasi_water.prm --obj object_ydan_objects --dl-off 0x5DE0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/hasi_rising.prm --obj object_ydan_objects --dl-off 0x5018 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/maruta_spikes.prm --obj object_ydan_objects --dl-off 0x8D88 --segments "$(SEGMENTS)"
	# Room 7's bombable wall (Bg_Breakwall wall types 0 and 1: object_bwall_DL_000040, drawn by the Puzzles owner; its collision is the pool box room_puzzles.rs builds from object_bwall_Col_000118).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/bwall.prm --obj object_bwall --dl-off 0x40 --segments "$(SEGMENTS)"
	# Room 2's falling ladder (gDTFallingLadderDL, Bg_Ydan_Maruta type 1) and collapsing platform (gCollapsingPlatformDL, Obj_Lift): the last parts of the Slingshot's kit bundle.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/maruta_ladder.prm --obj object_ydan_objects --dl-off 0x6570 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/lift_platform.prm --obj object_d_lift --dl-off 0x140 --segments "$(SEGMENTS)"
	# The dive clips (player_dive.rs), room 5's bundle after its models: Link dives for the room's sunken switch.
	$(EXTRACT_BIN) "$(ROM)" --dive-bank $(ROOT)/data/actors/link_dive.skm --pack-clips --sparse-streams --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/torch_flame.prm --obj gameplay_keep --keep gameplay_keep --dl-off 0x52A10 --torch-flame --segments "$(SEGMENTS)"
	# Obj_Switch (oot-puzzles): the floor plate of the once subtype (gFloorSwitch1DL; the object binds its own textures to segment 5).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/switch_floor.prm --obj gameplay_dangeon_keep --bind 5:gameplay_dangeon_keep --dl-off 0x5800 --segments "$(SEGMENTS)"
	# Obj_Switch's toggle eye (gEyeSwitch2DL) with each of its segment 8 textures (ObjSwitch_DrawEye: gEyeSwitchSilverOpen/Half/ClosedTex); the half and shut cooks give only their texture.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/switch_eye_open.prm --obj gameplay_dangeon_keep --bind 5:gameplay_dangeon_keep --keep gameplay_dangeon_keep --dl-off 0x6810 --seg8-off 0xB0A0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/switch_eye_half.prm --obj gameplay_dangeon_keep --bind 5:gameplay_dangeon_keep --keep gameplay_dangeon_keep --dl-off 0x6810 --seg8-off 0xB8A0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/switch_eye_shut.prm --obj gameplay_dangeon_keep --bind 5:gameplay_dangeon_keep --keep gameplay_dangeon_keep --dl-off 0x6810 --seg8-off 0xC0A0 --segments "$(SEGMENTS)"
	# Obj_Oshihiki (oot-puzzles): the push block (gPushBlockDL; the actor points segment 8 at the silver texture and draws it with the Deku Tree's env colour 110 86 40, here an intensity texture tinted that colour).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/push_block.prm --obj gameplay_dangeon_keep --bind 5:gameplay_dangeon_keep --keep gameplay_dangeon_keep --seg8-off 0x3350 --dl-off 0x4CD0 --tint 6E5628 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --tree-door-bank $(ROOT)/data/actors/deku_tree_door.ddb --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --door-surprise-bank $(ROOT)/data/actors/door_surprise.skm --pack-clips --delta-streams --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --lair-link-bank $(ROOT)/data/actors/lair_link.skm --pack-clips --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --opening-bank $(ROOT)/data/actors/link_opening.skm --pack-clips --segments "$(SEGMENTS)"

# Gohma's lair (ydan_boss): the two room meshes (chunks 211 and 212), the scene collision (213), the transition actors (214: the
# door between the rooms), room 1's actor list (215: Gohma, the eight bushes) and, resident, the spawns and the six light settings
# (game/src/main.rs; Gohma switches between them). Room 0 has no actor list.
ydan-boss-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/actors
	$(EXTRACT_BIN) "$(ROM)" --lair-door-bank $(ROOT)/data/actors/lair_door.ddb --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --gohma-bank $(ROOT)/data/actors/gohma.gmb --segments "$(SEGMENTS)"
	# Gohma's children (En_Goma, object_gol): the larva's 24 limb skeleton with the clips Land, DeadTwitching, JumpHeadbutt, Damaged, Death,
	# PrepareJump, Stand and Running (game/src/goma.rs CLIP_*), the egg (gObjectGolEggDL) and the shell fragment (gBrownFragmentDL).
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/goma_larva.skm --pack-clips --obj object_gol --skel-off 0x3B40 \
		--anim-off 0x17C,0x334,0x544,0x838,0xB78,0xE4C,0x1548,0x3D78 --draw-setup 00182C10,C8112078,FFFFFFFF,000000FF,FC127E03,FF0FF3FF --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/goma_egg.prm --obj object_gol --dl-off 0x2A70 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/brown_fragment.prm --obj gameplay_dangeon_keep --dl-off 0x530 --segments "$(SEGMENTS)"
	# The boss's reward: the heart container (gGiHeartBorderDL and gGiHeartContainerDL of object_gi_hearts) and its get-item text (0x00C6).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/heart_container.prm --obj object_gi_hearts --keep gameplay_keep --dl-off 0x1290,0x1470 --sword-linear-uv --segments "$(SEGMENTS)"
	# The blue warp: gWarpPortalDL of object_warp1 (the cone drawn twice, as the portal and as its light ray).
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/warp_portal.prm --obj object_warp1 --dl-off 0x1A0 --segments "$(SEGMENTS)"
	# The block that falls into the doorway when the meeting has played: gGohmaDoorDL of object_goma.
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/gohma_door.prm --obj object_goma --dl-off 0x1D820 --segments "$(SEGMENTS)"
	@mkdir -p $(ROOT)/data/text
	$(EXTRACT_BIN) "$(ROM)" --msg-bank $(ROOT)/data/text/lair.htx --textids 0x00C6,0x601,0x602,0x603 --segments "$(SEGMENTS)"
	@mkdir -p $(ROOT)/data/rooms $(ROOT)/data/scenes
	$(EXTRACT_BIN) "$(ROM)" ydan_boss_room_0 --prm $(ROOT)/data/rooms/ydan_boss_room_0.prm --bake-actors \
		--col $(ROOT)/data/scenes/ydan_boss_scene.col --trn $(ROOT)/data/scenes/ydan_boss_scene.trn \
		--spawn $(ROOT)/data/scenes/ydan_boss_scene.spawn --spawns $(ROOT)/data/scenes/ydan_boss_scene.spawns \
		--env $(ROOT)/data/scenes/ydan_boss_scene.oenv --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" ydan_boss_room_1 --prm $(ROOT)/data/rooms/ydan_boss_room_1.prm --bake-actors --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" ydan_boss_room_1 --actors $(ROOT)/data/scenes/ydan_boss_room_1.oact --segments "$(SEGMENTS)"
	@printf 'OACT\001\000\000\000' > $(ROOT)/data/scenes/ydan_boss_room_0.oact

# Deku Nut drops (En_Dekubaba death, Item_DropCollectible ITEM00_NUTS): the drop quad (gameplay_keep gItemDropDL 0x41D80 with
# the 32x32 gDropDekuNutTex at segment 8, cut out by its alpha as SETUPDL_66 draws it), the get-item model (object_gi_nuts gGiNutDL 0xE90) and the message for GI 2 (text 0x34).
nut-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/actors $(ROOT)/data/text
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/deku_nut_get.prm --obj object_gi_nuts --keep gameplay_keep --dl-off 0xE90 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/deku_nut_drop.prm --obj gameplay_keep --keep gameplay_keep --dl-off 0x41D80 --seg8-off 0x42E50 --cutout --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model "$(SEED_DROP)" --obj gameplay_keep --keep gameplay_keep --dl-off 0x41D80 --seg8-off 0x43650 --cutout --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/nut_0034.omsg --textid 0x0034 --all-boxes --segments "$(SEGMENTS)"

# The Skulltula (En_St, object_st): the 30 limb skeleton with the clips of sAnimationInfo (0x304 swing, 0x5B98, 0x55A8 landing).
# Leave the environment colour white so limb 4's I4 texture retains its intensity.
# EnSt_OverrideLimbDraw supplies the current red pulse when the skeleton is drawn.
st-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/actors
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/skulltula.skm --pack-clips --obj object_st --skel-off 0x5298 --anim-off 0x304,0x5B98,0x55A8 --draw-setup 00182C10,C8112078,FFFFFFFF,FFFFFFFF,FC127E03,FF0FF3FF --segments "$(SEGMENTS)"
	# The Gold Skulltula's own set (game/src/gold.rs): the ten gold limbs EnSw_OverrideLimbDraw puts on the same skeleton (no clips, the shell's
	# environment-mapped vertices apart), the token of En_Si with its flame's two tiles, and text 0xB4.
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/gold_skulltula.skm --obj object_st --skel-off 0x5298 --anim-off none \
		--draw-setup 00182C10,C8112078,FFFFFFFF,000000FF,FC127E03,FF0FF3FF \
		--dl-override 23:0x4788,8:0x46F0,14:0x4658,11:0x45C0,26:0x4820,20:0x48B8,17:0x4950,29:0x49E8,5:0x3FB0,4:0x43D8 \
		--hide-limbs 1,2,3,6,7,9,10,12,13,15,16,18,19,21,22,24,25,27,28 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/skull_token.prm --obj object_st --keep gameplay_keep --dl-off 0x4DB0,0x4EB8 --sword-linear-uv --segments "$(SEGMENTS)"
	@mkdir -p $(ROOT)/data/text
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/gold_00b4.omsg --textid 0x00B4 --all-boxes --segments "$(SEGMENTS)"

# The Deku scrubs of the Deku Tree (En_Hintnuts, object_hintnuts): the 9 limb skeleton with the clips Spit, Burrow, Unburrow, Up, LookAround,
# Freeze, Talk, Stand and Run (game/src/hintnuts.rs CLIP_*), the flower they leave behind and the nut they throw as two extra limbs (9 and 10), and
# the hint texts (room 1, room 4, room 9: 0x101A, 0x109B, 0x109C and the puzzle scrubs' 0x1000). The same chunk carries Navi's texts of the
# tree's Elf_Msg and Elf_Msg2 spots (0x101 to 0x10C), her text by a barred door (0x202, Door_Shutter) and the spots themselves (game/src/navi.rs
# elf_msg), cooked from the rooms' actor lists (ydan-extract).
hintnuts-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/actors $(ROOT)/data/text
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/hintnuts.skm --pack-clips --obj object_hintnuts --skel-off 0x23B8 \
		--anim-off 0x168,0x24CC,0x26C4,0x2B90,0x2894,0x29BC,0x2E84,0x2F7C,0x3128 --extra-limb-dl 0x14E0,0x12F0 \
		--draw-setup 00182C10,C8112078,FFFFFFFF,000000FF,FC127E03,FF0FF3FF --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg-bank $(ROOT)/data/text/hintnuts.htx --textids 0x101A,0x109B,0x109C,0x1000,0x101,0x102,0x103,0x104,0x106,0x108,0x10C,0x202,0x602,0x603,0x604,0x605,0x607,0x608,0x609,0x60A,0x61F,0x620 \
		--elf-spots $(ROOT)/data/scenes/ydan_room_ --segments "$(SEGMENTS)"

# The Kokiri Shop interior (an OoT Type-1 pre-rendered room: mesh, background image, collision, spawns,
# fixed camera, light settings, actor list) and the shopkeeper's lines.
kokiri-shop-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/rooms $(ROOT)/data/scenes $(ROOT)/data/text
	$(EXTRACT_BIN) "$(ROM)" kokiri_shop_room_0 --prm $(ROOT)/data/rooms/kokiri_shop_room_0.prm \
		--bg $(ROOT)/data/rooms/kokiri_shop_room_0.bg \
		--col $(ROOT)/data/scenes/kokiri_shop_scene.col \
		--spawns $(ROOT)/data/scenes/kokiri_shop_scene.spawns \
		--bgcam $(ROOT)/data/scenes/kokiri_shop_scene.bgcam \
		--env $(ROOT)/data/scenes/kokiri_shop_scene.oenv --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" kokiri_shop_room_0 --actors $(ROOT)/data/rooms/kokiri_shop_room_0.oact --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/keeper_hello.omsg --textid 0x009e --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/keeper_menu.omsg --textid 0x0083 --all-boxes --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --msg $(ROOT)/data/text/keeper_talk.omsg --textid 0x10ba --all-boxes --segments "$(SEGMENTS)"

# The Kokiri shopkeeper (En_Ossan): object_km1's skeleton with the head from object_masterkokirihead
# (segment 7, limb 15's display list gKokiriShopkeeperHeadDL at 0x2820, EnOssan_OverrideLimbDrawKokiriShopkeeper),
# the idle clip from object_masterkokiri (0x4A8) and the three eye textures (default 0x1570 bound as segment 10,
# half 0x1F0 and open 0xB30 as the swaps).
keeper-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/actors
	$(EXTRACT_BIN) "$(ROM)" --actor-skm $(ROOT)/data/actors/kokiri_keeper.skm --pack-clips --obj object_km1 --skel-off 0xF0 \
		--anim-obj object_masterkokiri --anim-off 0x4A8 --env-seg "8=0,130,70;9=110,170,20" \
		--draw-setup 00182C10,C8112078,00000000,000000FF,FC127E03,FF0FF3FF \
		--resource-seg 7:object_masterkokirihead:0,10:object_masterkokirihead:0x1570 \
		--dl-override 15:0x2820 --limb-resource 15:7 --resource-eyes object_masterkokirihead:10:0x1F0,0xB30 \
		--segments "$(SEGMENTS)"

# The Great Deku Tree's mouth (Bg_Treemouth, object_spot04_objects): the model, and the bank of its collision,
# cutscene cameras, messages and scripts.
mouth-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/actors
	$(EXTRACT_BIN) "$(ROM)" --obj-model $(ROOT)/data/actors/deku_tree_mouth.prm --obj object_spot04_objects --dl-off 0x9D0 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --tree-mouth-bank $(ROOT)/data/actors/deku_tree_mouth.tmb --segments "$(SEGMENTS)"

# Child Link's sword clips and the Deku Shield clips (native banks streamed beside the Kokiri forest).
bank-extract: $(EXTRACT_BIN)
	$(EXTRACT_BIN) "$(ROM)" --sword-bank "$(ROOT)/data/sword.swb" --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --shield-bank "$(ROOT)/data/deku-shield.dsb" --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --sling-bank "$(ROOT)/data/sling.slb" --segments "$(SEGMENTS)"

# The pause menu: 47 UI chunks (64..110), the joint table (111), the two page labels of the art pack and the side pages (152..159, the save prompt 277).
pause-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/pause
	$(EXTRACT_BIN) "$(ROM)" --pause-ui "$(ROOT)/data/pause" --segments "$(SEGMENTS)"

# The chest's light (Demo_Tre_Lgt, OBJECT_BOX): the curve skeleton's animation (chunk 138; the clip the port plays
# for both ages, sAnimations[1], 356 frames = DemoTreLgtInfo end frame 136 + 220) and its geometry with the two
# scrolling material layers (chunk 137), cut with the actor's Gfx_SetupDL_25Xlu words.
chest-light-extract: $(EXTRACT_BIN)
	@mkdir -p $(ROOT)/data/actors
	$(EXTRACT_BIN) "$(ROM)" --curve $(ROOT)/data/actors/chest_light.ocvl --obj object_box --skel-off 0x5EB8 --anim-off 0x4F70 --frames 356 --segments "$(SEGMENTS)"
	$(EXTRACT_BIN) "$(ROM)" --chest-light-model $(ROOT)/data/actors/chest_light.prm --chest-light-curve $(ROOT)/data/actors/chest_light.ocvl \
		--draw-setup 00182C10,C8112078,FFFFFFFF,000000FF,FC127E03,FF0FF3FF --segments "$(SEGMENTS)"

# The scene manifest (scenes/scenes.toml) and the runtime table generated from it (docs/adding-a-scene.md).
.PHONY: scenes scenes-check scenes-cook
SCENE_TABLE := $(GAME)/src/scene_table.rs
scenes: $(EXTRACT_BIN)
	$(EXTRACT_BIN) --scene-table $(ROOT)/scenes/scenes.toml $(DECOMP)/include/tables $(SCENE_TABLE)
	$(EXTRACT_BIN) --scene-pack-list $(ROOT)/scenes/scenes.toml > $(ROOT)/scenes/pack.list
scenes-check: $(EXTRACT_BIN)
	$(EXTRACT_BIN) --scene-table $(ROOT)/scenes/scenes.toml $(DECOMP)/include/tables $(SCENE_TABLE) --check
	$(EXTRACT_BIN) --scene-pack-list $(ROOT)/scenes/scenes.toml | cmp - $(ROOT)/scenes/pack.list || { echo "scenes/pack.list is stale: run make scenes"; exit 1; }
	$(EXTRACT_BIN) --scene-resident $(ROOT)/scenes/scenes.toml $(DECOMP)/include/tables $(ROOT)/data
# Cook every scene whose row has a chunk_base from its row alone (add names to cook just those), cook the scenes' place-name cards from the ROM, then pack every scene's blobs into its scene chunk.
scenes-cook: $(EXTRACT_BIN)
	$(EXTRACT_BIN) --scene-cook $(ROOT)/scenes/scenes.toml "$(ROM)" $(ROOT)/data "$(SEGMENTS)"
	$(EXTRACT_BIN) --scene-cards $(ROOT)/scenes/scenes.toml $(DECOMP)/include/tables "$(ROM)" $(ROOT)/data "$(SEGMENTS)"
	$(EXTRACT_BIN) --scene-scn $(ROOT)/scenes/scenes.toml $(ROOT)/data "$(ROM)" "$(SEGMENTS)"
