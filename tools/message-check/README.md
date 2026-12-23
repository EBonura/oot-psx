# Native dialogue checks

This host crate compiles the actual ROM extractor and the zero-copy gameplay
message parser. It checks page boundaries, linked-message identity, control
argument bounds, unskippable display, press-edge isolation and update-tick
continuation timers. The ROM tests require the original NTSC 1.2 ROM and its
matching decomp segments.csv through OOT_MESSAGE_ROM and OOT_MESSAGE_SEGMENTS.
The glyph comparison reads the reference FNT6 atlas through
OOT_MESSAGE_BASE_FONT. Use a retained baseline from before the change under test.

```
OOT_MESSAGE_ROM=/path/to/baserom.z64 \
OOT_MESSAGE_SEGMENTS=/path/to/segments.csv \
OOT_MESSAGE_BASE_FONT=/path/to/reference/oot.fnt \
CARGO_TARGET_DIR=/private/target cargo test --manifest-path tools/message-check/Cargo.toml
```

The binary recooks one complete gameplay dialogue and refuses actor-owned
completion modes without an implemented completion path.

```
oot-message-check baserom.z64 segments.csv data/text 0x1008 msg_0x1008.omsg
```

The regular extractor uses `--msg output --all-boxes --textid 0x1008` for OMSG
v2. Legacy `--msg` remains OMSG v1 for the separately scripted prologue. The
Makefile requests v2 for current Kokiri gameplay roots and the Gossip Stone.
V2 preserves the ROM's native newlines, BOX_BREAK, BOX_BREAK_DELAYED, TEXTID,
END and EVENT boundaries, per-box UNSKIPPABLE, and QUICKTEXT/TEXT_SPEED reveal
ticks. Linked IDs are resolved while cooking. Every record retains the native
text ID and its type/position. Missing targets, malformed streams and cycles
are errors with the original chain in the diagnostic.

The standalone checker requires an ordinary end after any page breaks and
links. Actor-owned events, persistent text and choices need an owner.
The shopkeeper tests exercise menu events and choices separately, including
the decision sound on Quit and a silent cancel. The host records requests
without playing audio.

References: original `include/message_data_fmt.h`; `src/code/z_message.c`
Message_DecodeNES, Message_ShouldAdvance, Message_ContinueTextbox, and the
TEXT_DISPLAYING/TEXT_AWAIT_NEXT/TEXT_DELAYED_BREAK/TEXT_DONE update cases.
`Message_ContinueTextbox` sets a three-update timer. All state updates run in
the gameplay simulation loop; drawing only reads a copied page snapshot.
