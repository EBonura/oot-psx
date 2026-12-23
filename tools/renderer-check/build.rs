use std::{env, fs, path::PathBuf};
fn main() {
    if env::var_os("CARGO_FEATURE_RECOVERY").is_none() {
        return;
    }
    let source =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../game/src/vram.rs");
    println!("cargo:rerun-if-changed={}", source.display());
    let text = fs::read_to_string(source).unwrap();
    let start = text
        .find("#[derive(Clone, Copy)]\npub struct TexSlot {")
        .expect("TexSlot declaration");
    let end = start
        + text[start..]
            .find("\nconst EMPTY_SLOT:")
            .expect("TexSlot end");
    let methods = text.find("impl TexSlot {").expect("TexSlot methods");
    let methods_end = methods
        + text[methods..]
            .find("\n/// The resolved per-texture")
            .expect("TexSlot methods end");
    let mut extracted = String::from("use psx_gpu::material::{BlendMode,TextureMaterial,TextureWindow,TexturedGouraudPacketMaterial};\n");
    extracted.push_str(&text[start..end]);
    extracted.push_str(&text[methods..methods_end]);
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("tex_slot.rs"),
        extracted,
    )
    .unwrap();
    let source =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../game/src/room.rs");
    println!("cargo:rerun-if-changed={}", source.display());
    let text = fs::read_to_string(source).unwrap();
    let cache = text.find("#[derive(Clone, Copy)]\nstruct MatCache {").unwrap();
    let cache_end = text[cache..].find("/// A decal for sorting").unwrap() + cache;
    let blend = text.find("fn blend_of(").unwrap();
    let blend_end = text[blend..].find("\n}").unwrap() + blend + 2;
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("mat_check.rs"),
        format!("{}\n{}", &text[cache..cache_end], &text[blend..blend_end]),
    )
    .unwrap();
    // Exercise the linked renderer's source, including the outcode test that
    // would otherwise only exist in a no_std PSX binary.
    let mut vertex = String::new();
    let mut grab = |from: &str, through: &str| {
        let start = text.find(from).expect(from);
        let part = &text[start..];
        let tail = part.find(through).expect(through) + through.len();
        let tail = if through.ends_with('{') { tail + part[tail..].find("\n}").unwrap() + 2 } else { tail };
        let end = tail + part[tail..].find('\n').unwrap_or(part.len() - tail);
        vertex.push_str(&part[..end]);
        vertex.push('\n');
    };
    grab("const GX0:", "const GY1:");
    grab("const SCR_W:", "const SCR_H:");
    grab("#[derive(Clone, Copy)]\n#[repr(C)]\nstruct MVert {", "fn projected_outcode_matches_every_unsaturated_gte_pair() {");
    grab("#[derive(Clone, Copy, PartialEq, Eq)]\nstruct Key {", "const KEY_ACTOR_UNLIT:");
    grab("fn color_key(", "\n}");
    grab("fn mv_prepare(", "\n}");
    grab("const HV_L:", "const HV_BEHIND:");
    grab("fn hot_word(", "\n}");
    grab("fn cue(", "\n}");
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("vertex.rs"), vertex).unwrap();
    let limit = text.find("const MAX_CHUNK_VERTS:").expect("MAX_CHUNK_VERTS");
    let begin = text.find("const SK_RUN_SLOTS:").expect("skeleton run cache");
    let end = text.find("fn sk_runs(").expect("sk_runs");
    let end = end + text[end..].find("\n}").unwrap() + 2;
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sk_runs.rs"),
        format!("{}\n{}", &text[limit..=limit + text[limit..].find(';').unwrap()], &text[begin..end]),
    )
    .unwrap();
    let vertex = text
        .find("#[derive(Clone, Copy)]\n#[repr(C)]\nstruct SkVert {")
        .expect("SkVert");
    let end = vertex + text[vertex..].find("\nconst EMPTY_SK:").unwrap();
    let mut extracted = String::from("struct Projected { sx:i16,sy:i16,sz:u16 }\n");
    extracted.push_str(&text[vertex..end]);
    // Keep the real packed-coordinate helpers. Depth lives in a separate
    // array now, so importing every intervening function pulls in the OT.
    for name in ["pack_vertex", "sk_checked_xy", "sk_tinted", "sk_vert", "sk_xy", "sk_sz_sum"] {
        let start = text.find(&format!("fn {name}(")).expect(name);
        let start = if text[..start].ends_with("unsafe ") { start - "unsafe ".len() } else { start };
        let end = start + text[start..].find("\n}").unwrap() + 2;
        extracted.push('\n');
        extracted.push_str(&text[start..end]);
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sk_color.rs"),
        extracted,
    )
    .unwrap();
    // Include the guest's packed normal expansion and both GTE commands.
    let mut lighting = String::new();
    for name in ["light_one", "nrm_q12", "packed_normals", "light_three", "start_light", "finish_light"] {
        let start = text.find(&format!("fn {name}(")).expect(name);
        let start = if text[..start].ends_with("unsafe ") { start - "unsafe ".len() } else { start };
        let end = start + text[start..].find("\n}").unwrap() + 2;
        lighting.push_str(&text[start..end]);
        lighting.push('\n');
    }
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sk_light.rs"), lighting).unwrap();
    // Test the actual helper's dispatch using recording stubs for GTE calls;
    // no host model of the GTE's lighting arithmetic is substituted.
    let start = text
        .find("unsafe fn sk_flat_shade(")
        .expect("sk_flat_shade");
    let end = start
        + text[start..]
            .find("\n/// World-space bounding radius")
            .unwrap();
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sk_flat_shade.rs"),
        &text[start..end],
    )
    .unwrap();
    let start = text.find("fn sk_pose_range_ok(").expect("sk_pose_range_ok");
    let end = start + text[start..].find("\n/// Draw a posed skeleton").unwrap();
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sk_pose_range.rs"),
        &text[start..end],
    )
    .unwrap();
    let start = text.find("unsafe fn sk_shaded_flat(").expect("sk_shaded_flat");
    let end = start + text[start..].find("\n/// Full SHADE").unwrap();
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sk_shaded_flat.rs"),
        &text[start..end],
    )
    .unwrap();
}
