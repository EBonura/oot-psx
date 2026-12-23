//! What the game really loads for each kit, read from the game's own source so the arena check can never be optimistic about it.
//!
//! `Models::load` (game/src/gameplay_objects.rs) reads one chunk after another, each under a condition on the kit
//! (`if forest{..}`, `if dungeon||boss{..}`, `else if kit==Kit::Boss{..}`). This module reads that function, evaluates the conditions
//! for one kit and returns the chunk ids in the order the loader reads them. A construct it cannot evaluate FAILS the check; it
//! never skips a load. `audit` additionally fails when a `CHUNK_*` constant is loaded anywhere in the game but no arena phase
//! accounts for it. Used by tools/arena-pack-check.rs (`#[path]` include).
use std::{collections::{BTreeMap, BTreeSet}, fs, path::Path};

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Bool(bool),
    Kit(String),
}

fn tokenize(src: &str) -> Vec<String> {
    let text: String = src.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_alphanumeric() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            tokens.push(chars[start..i].iter().collect());
        } else {
            let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
            if matches!(two.as_str(), "||" | "&&" | "==" | "!=" | "::" | "=>") {
                tokens.push(two);
                i += 2;
            } else {
                tokens.push(c.to_string());
                i += 1;
            }
        }
    }
    tokens
}

/// Index of the token closing the bracket opened at `open`.
fn matching(tokens: &[String], open: usize) -> usize {
    let (o, c) = match tokens[open].as_str() {
        "{" => ("{", "}"),
        "(" => ("(", ")"),
        "[" => ("[", "]"),
        other => panic!("arena-kits: {other} is not an opening bracket"),
    };
    let mut depth = 0;
    for (i, t) in tokens.iter().enumerate().skip(open) {
        if t == o {
            depth += 1;
        } else if t == c {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
    }
    panic!("arena-kits: unbalanced {o}");
}

struct Eval<'a> {
    tokens: &'a [String],
    at: usize,
    env: &'a BTreeMap<String, Value>,
    combat: &'a BTreeSet<String>,
}

impl Eval<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.at).map(String::as_str)
    }
    fn or(&mut self) -> Option<Value> {
        let mut left = self.and()?;
        while self.peek() == Some("||") {
            self.at += 1;
            let right = self.and()?;
            left = Value::Bool(as_bool(&left)? | as_bool(&right)?);
        }
        Some(left)
    }
    fn and(&mut self) -> Option<Value> {
        let mut left = self.cmp()?;
        while self.peek() == Some("&&") {
            self.at += 1;
            let right = self.cmp()?;
            left = Value::Bool(as_bool(&left)? & as_bool(&right)?);
        }
        Some(left)
    }
    fn cmp(&mut self) -> Option<Value> {
        let left = self.atom()?;
        match self.peek() {
            Some(op @ ("==" | "!=")) => {
                let equal = op == "==";
                self.at += 1;
                let right = self.atom()?;
                Some(Value::Bool((left == right) == equal))
            }
            _ => Some(left),
        }
    }
    fn atom(&mut self) -> Option<Value> {
        let token = self.peek()?.to_owned();
        self.at += 1;
        match token.as_str() {
            "!" => Some(Value::Bool(!as_bool(&self.atom()?)?)),
            "(" => {
                let inner = self.or()?;
                (self.peek() == Some(")")).then_some(())?;
                self.at += 1;
                Some(inner)
            }
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            "Kit" => {
                (self.peek() == Some("::")).then_some(())?;
                self.at += 1;
                let name = self.peek()?.to_owned();
                self.at += 1;
                Some(Value::Kit(name))
            }
            "kit" => {
                // `kit.combat()`
                if self.peek() == Some(".") && self.tokens.get(self.at + 1).map(String::as_str) == Some("combat") {
                    self.at += 4;
                    let Value::Kit(k) = self.env.get("kit")? else { return None };
                    return Some(Value::Bool(self.combat.contains(k)));
                }
                self.env.get("kit").cloned()
            }
            name => {
                // A plain variable, not followed by a method call or field (`baba_model.is_none()` is not a kit condition).
                if self.peek() == Some(".") {
                    return None;
                }
                self.env.get(name).cloned()
            }
        }
    }
}

fn as_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Kit(_) => None,
    }
}

fn eval_condition(tokens: &[String], env: &BTreeMap<String, Value>, combat: &BTreeSet<String>) -> Option<bool> {
    let mut e = Eval { tokens, at: 0, env, combat };
    let value = e.or()?;
    (e.at == tokens.len()).then_some(())?;
    as_bool(&value)
}

struct Walk<'a> {
    consts: &'a BTreeMap<String, u32>,
    combat: &'a BTreeSet<String>,
    env: BTreeMap<String, Value>,
    /// Names whose `let` the walk leaves alone: their value comes from outside Models::load (a static the scene change sets).
    preset: BTreeSet<String>,
    out: Vec<u32>,
}

impl Walk<'_> {
    fn has_chunk(tokens: &[String]) -> bool {
        tokens.iter().any(|t| t.starts_with("CHUNK_") || t == "ResourceIds")
    }
    fn seq(&mut self, tokens: &[String]) {
        let mut i = 0;
        while i < tokens.len() {
            let t = tokens[i].as_str();
            if t == "let" && i + 2 < tokens.len() && tokens[i + 2] == "=" {
                let mut end = i + 3;
                while end < tokens.len() && tokens[end] != ";" {
                    if matches!(tokens[end].as_str(), "{" | "(" | "[") {
                        end = matching(tokens, end);
                    }
                    end += 1;
                }
                let name = tokens[i + 1].clone();
                if self.preset.contains(&name) {
                    i = end + 1;
                    continue;
                }
                let rhs = &tokens[i + 3..end.min(tokens.len())];
                let plain = !rhs.iter().any(|t| t == "if") && !Self::has_chunk(rhs);
                match plain.then(|| eval_condition(rhs, &self.env, self.combat)).flatten() {
                    Some(b) => {
                        self.env.insert(name, Value::Bool(b));
                    }
                    None => self.seq(rhs),
                }
                i = end + 1;
            } else if t == "if" {
                i = self.chain(tokens, i);
            } else if t == "match" && Self::has_chunk(&tokens[i..]) {
                panic!("arena-kits: a `match` around a chunk load is not supported; use if/else in Models::load");
            } else if t == "ResourceIds" {
                // ResourceIds{geometry:G,curve:C}: chest_light_bank::Resources::load reads the curve first, then the geometry.
                let g = tokens[i..].windows(3).find(|w| w[0] == "geometry" && w[1] == ":").map(|w| w[2].parse::<u32>().expect("geometry id"));
                let c = tokens[i..].windows(3).find(|w| w[0] == "curve" && w[1] == ":").map(|w| w[2].parse::<u32>().expect("curve id"));
                self.out.push(c.expect("ResourceIds curve"));
                self.out.push(g.expect("ResourceIds geometry"));
                i = matching(tokens, i + 1) + 1;
            } else if t.starts_with("CHUNK_") {
                self.out.push(*self.consts.get(t).unwrap_or_else(|| panic!("arena-kits: unknown constant {t}")));
                i += 1;
            } else {
                i += 1;
            }
        }
    }
    /// An if / else-if / else chain starting at `tokens[start]`; evaluates the taken branch. Returns the index after the chain.
    fn chain(&mut self, tokens: &[String], start: usize) -> usize {
        let mut i = start;
        let mut taken = false;
        loop {
            // tokens[i] == "if"
            let mut brace = i + 1;
            let mut depth = 0;
            while brace < tokens.len() {
                match tokens[brace].as_str() {
                    "(" | "[" => depth += 1,
                    ")" | "]" => depth -= 1,
                    "{" if depth == 0 => break,
                    _ => {}
                }
                brace += 1;
            }
            let close = matching(tokens, brace);
            let cond = &tokens[i + 1..brace];
            let body = &tokens[brace + 1..close];
            if !taken {
                match eval_condition(cond, &self.env, self.combat) {
                    Some(true) => {
                        taken = true;
                        self.seq(body);
                    }
                    Some(false) => {}
                    None if Self::has_chunk(body) => panic!("arena-kits: cannot evaluate the condition `{}` of a chunk load", cond.join(" ")),
                    None => {}
                }
            }
            i = close + 1;
            if tokens.get(i).map(String::as_str) != Some("else") {
                return i;
            }
            i += 1;
            if tokens.get(i).map(String::as_str) == Some("if") {
                continue;
            }
            let close = matching(tokens, i);
            if !taken {
                self.seq(&tokens[i + 1..close]);
            }
            return close + 1;
        }
    }
}

/// `const CHUNK_NAME: u32 = N;` anywhere in `source` (several may share a line).
pub fn chunk_constants(source: &str) -> BTreeMap<String, u32> {
    let tokens = tokenize(source);
    let mut map = BTreeMap::new();
    for w in tokens.windows(7) {
        if w[0] == "const" && w[1].starts_with("CHUNK_") && w[2] == ":" && w[3] == "u32" && w[4] == "=" {
            if let Ok(n) = w[5].parse::<u32>() {
                map.insert(w[1].clone(), n);
            }
        }
    }
    map
}

/// The chunk ids `Models::load` reads for `kit` ("Forest", "Dungeon", "Boss", "Interior"), in load order, for Kokiri Forest
/// itself: `cast` (`KIT_CAST`, set by the scene change) is true for the Forest kit.
pub fn kit_chunks(models_source: &str, consts: &BTreeMap<String, u32>, kit: &str) -> Vec<u32> {
    kit_chunks_with(models_source, consts, kit, &[("cast", kit == "Forest")])
}

/// [`kit_chunks`] with the named `let` bools of Models::load fixed from outside (`("cast", false)`: the Forest kit as the Lost
/// Woods and Hyrule Field load it, without the Kokiri Forest cast).
pub fn kit_chunks_with(models_source: &str, consts: &BTreeMap<String, u32>, kit: &str, presets: &[(&str, bool)]) -> Vec<u32> {
    let tokens = tokenize(models_source);
    let at = tokens
        .windows(5)
        .position(|w| w[0] == "fn" && w[1] == "load" && w[2] == "(" && w[3] == "kit")
        .expect("arena-kits: Models::load not found in gameplay_objects.rs");
    let open = (at..tokens.len()).find(|&i| tokens[i] == "{").expect("Models::load body");
    let body = &tokens[open + 1..matching(&tokens, open)];
    // Kit::combat(): `matches!(self, Self::A | Self::B ...)`.
    let c = tokens.windows(3).position(|w| w[0] == "fn" && w[1] == "combat").expect("Kit::combat not found");
    let end = (c..tokens.len()).find(|&i| tokens[i] == "}").expect("Kit::combat body");
    let combat: BTreeSet<String> = tokens[c..end].windows(3).filter(|w| w[0] == "Self" && w[1] == "::").map(|w| w[2].clone()).collect();
    assert!(!combat.is_empty(), "arena-kits: Kit::combat has no kits");
    let mut env = BTreeMap::new();
    env.insert("kit".to_owned(), Value::Kit(kit.to_owned()));
    for &(name, value) in presets {
        env.insert(name.to_owned(), Value::Bool(value));
    }
    let bundled = cfg!(feature = "castgear") && presets.contains(&("cast", true));
    env.insert("bundled_gear".to_owned(), Value::Bool(bundled));
    // Two interiors replace the shared Kokiri pair with their owner.
    let defaults = [("seed_cast", false), ("field_set", false), ("bundled_gear", bundled), ("mido_house", false), ("saria_house", false)];
    for (name, value) in defaults {
        env.entry(name.to_owned()).or_insert(Value::Bool(value));
    }
    let preset = defaults.iter().chain(presets.iter()).map(|&(name, _)| name.to_owned()).collect();
    let mut walk = Walk { consts, combat: &combat, env, preset, out: Vec::new() };
    walk.seq(body);
    walk.out
}

/// Every `CHUNK_*` constant (other than its definition) that the game source names, by id.
pub fn named_chunks(game_dir: &Path, consts: &BTreeMap<String, u32>) -> BTreeMap<u32, BTreeSet<String>> {
    let mut names: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    let mut stack = vec![game_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("game source directory") {
            let path = entry.expect("directory entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let tokens = tokenize(&fs::read_to_string(&path).expect("game source"));
                for (i, t) in tokens.iter().enumerate() {
                    let defined = i >= 1 && tokens[i - 1] == "const";
                    if t.starts_with("CHUNK_") && !defined {
                        if let Some(&id) = consts.get(t) {
                            names.entry(id).or_default().insert(t.clone());
                        }
                    }
                }
            }
        }
    }
    names
}

/// The kit bundle chunk ids of `chest_site::reward_bundle`: the arms `=> Some(N)`.
pub fn reward_bundles(chest_site_source: &str) -> Vec<u32> {
    let tokens = tokenize(chest_site_source);
    let at = tokens.windows(2).position(|w| w[0] == "fn" && w[1] == "reward_bundle").expect("chest_site::reward_bundle not found");
    let open = (at..tokens.len()).find(|&i| tokens[i] == "{").expect("reward_bundle body");
    let body = &tokens[open + 1..matching(&tokens, open)];
    body.windows(4)
        .filter(|w| w[0] == "=>" && w[1] == "Some" && w[2] == "(")
        .map(|w| w[3].parse().expect("reward bundle chunk"))
        .collect()
}

/// A chunk constant of chest_site.rs (`const NAME: u32 = N;`): `PLAIN_KIT_BUNDLE`, the bundle of a chest whose reward is in the resident
/// image; `HOUSE_CHEST_BUNDLE`, Mido's house's chests.
pub fn chest_site_const(chest_site_source: &str, name: &str) -> u32 {
    let tokens = tokenize(chest_site_source);
    let at = tokens.windows(2).position(|w| w[0] == "const" && w[1] == name).unwrap_or_else(|| panic!("chest_site::{name} not found"));
    let eq = (at..tokens.len()).find(|&i| tokens[i] == "=").unwrap_or_else(|| panic!("{name} value"));
    tokens[eq + 1].parse().unwrap_or_else(|_| panic!("{name} id"))
}

/// The Deku Tree rooms whose actor list chunk is the room's kit bundle (`chest_site::list_bundle`: `matches!(room, A | B | ..)`).
/// Such a room has no chest: its list is read as the room kit, directly above the clip bank, never on top of another kit.
pub fn list_bundle_rooms(chest_site_source: &str) -> Vec<u32> {
    let tokens = tokenize(chest_site_source);
    let at = tokens.windows(2).position(|w| w[0] == "fn" && w[1] == "list_bundle").expect("chest_site::list_bundle not found");
    let open = (at..tokens.len()).find(|&i| tokens[i] == "{").expect("list_bundle body");
    let body = &tokens[open + 1..matching(&tokens, open)];
    let rooms: Vec<u32> = body.iter().filter_map(|t| t.parse().ok()).collect();
    assert!(!rooms.is_empty() && body.iter().any(|t| t == "matches"), "chest_site::list_bundle is not `matches!(room, ..)`");
    rooms
}

/// The Deku Tree rooms with placed Gohma eggs (`chest_site::eggs_part`: `(room == N).then(..)`): their eggs' world is reserved on top of
/// the room kit (`Models::room_kit_reserve(goma_eggs::EGGS_WORDS)` in main.rs `change_tree_room`) and leaves with it.
pub fn eggs_rooms(chest_site_source: &str) -> Vec<u32> {
    let tokens = tokenize(chest_site_source);
    let at = tokens.windows(2).position(|w| w[0] == "fn" && w[1] == "eggs_part").expect("chest_site::eggs_part not found");
    let open = (at..tokens.len()).find(|&i| tokens[i] == "{").expect("eggs_part body");
    let body = &tokens[open + 1..matching(&tokens, open)];
    let rooms: Vec<u32> = body.windows(3).filter(|w| w[0] == "room" && w[1] == "==").filter_map(|w| w[2].parse().ok()).collect();
    assert!(!rooms.is_empty(), "chest_site::eggs_part is not `(room == N).then(..)`");
    rooms
}

/// The Deku Tree rooms whose kit holds a gold set (`chest_site::gold_part`: the arms `N => Some(..)`).
pub fn gold_rooms(chest_site_source: &str) -> Vec<u32> {
    let tokens = tokenize(chest_site_source);
    let at = tokens.windows(2).position(|w| w[0] == "fn" && w[1] == "gold_part").expect("chest_site::gold_part not found");
    let open = (at..tokens.len()).find(|&i| tokens[i] == "{").expect("gold_part body");
    let body = &tokens[open + 1..matching(&tokens, open)];
    let rooms: Vec<u32> = body.windows(3).filter(|w| w[1] == "=>" && w[2] == "Some").filter_map(|w| w[0].parse().ok()).collect();
    assert_eq!(rooms, [3, 8, 10], "chest_site::gold_part: the arena check knows these rooms' kits");
    rooms
}

/// The kit bundles that read the gold set (`chest_site::bundle_gold`: the arms `N => gold_part(..)`).
pub fn gold_bundles(chest_site_source: &str) -> Vec<u32> {
    let tokens = tokenize(chest_site_source);
    let at = tokens.windows(2).position(|w| w[0] == "fn" && w[1] == "bundle_gold").expect("chest_site::bundle_gold not found");
    let open = (at..tokens.len()).find(|&i| tokens[i] == "{").expect("bundle_gold body");
    let body = &tokens[open + 1..matching(&tokens, open)];
    let bundles: Vec<u32> = body.windows(3).filter(|w| w[1] == "=>" && w[2] == "gold_part").filter_map(|w| w[0].parse().ok()).collect();
    assert!(!bundles.is_empty(), "chest_site::bundle_gold is not `N => gold_part(..)` arms");
    bundles
}

/// The recovery heart's kit bundle (`chest_site::reward_bundle`'s arm `0x48 => Some(N)`), whose kit reads room 3's torch stand after it
/// (`chest_site::kit_model_chunk`, `heart_reward`).
pub fn heart_bundle(chest_site_source: &str) -> u32 {
    let tokens = tokenize(chest_site_source);
    tokens.windows(5).find(|w| w[0] == "0x48" && w[1] == "=>" && w[2] == "Some" && w[3] == "(").and_then(|w| w[4].parse().ok())
        .expect("chest_site::reward_bundle arm `0x48 => Some(N)`")
}

/// A chunk array constant of chest_site.rs (`const NAME: [u32; K] = [A, B, ..];`): `GOLD_CHUNKS`.
pub fn chest_site_array(chest_site_source: &str, name: &str) -> Vec<u32> {
    let tokens = tokenize(chest_site_source);
    let at = tokens.windows(2).position(|w| w[0] == "const" && w[1] == name).unwrap_or_else(|| panic!("chest_site::{name} not found"));
    let eq = (at..tokens.len()).find(|&i| tokens[i] == "=").unwrap_or_else(|| panic!("{name} value"));
    assert_eq!(tokens[eq + 1], "[", "chest_site::{name} is not an array");
    let close = (eq..tokens.len()).find(|&i| tokens[i] == "]").unwrap_or_else(|| panic!("{name} end"));
    tokens[eq + 2..close].iter().filter(|t| *t != ",").map(|t| t.parse().unwrap_or_else(|_| panic!("{name} id {t}"))).collect()
}

/// `gold::GOLD_WORDS` (`pub const GOLD_WORDS: usize = N;`, checked against the world's size where the game compiles it).
pub fn gold_words(gold_source: &str) -> usize {
    gold_source.lines().find_map(|l| l.strip_prefix("pub const GOLD_WORDS: usize = ").and_then(|n| n.strip_suffix(';')).and_then(|n| n.parse().ok()))
        .expect("gold.rs `pub const GOLD_WORDS: usize = N;`")
}

/// `goma::EGGS_WORDS` (`pub const EGGS_WORDS: usize = N;`, checked against `size_of::<Eggs>()` where the game compiles it).
pub fn eggs_words(goma_source: &str) -> usize {
    goma_source.lines().find_map(|l| l.strip_prefix("pub const EGGS_WORDS: usize = ").and_then(|n| n.strip_suffix(';')).and_then(|n| n.parse().ok()))
        .expect("goma.rs `pub const EGGS_WORDS: usize = N;`")
}

/// The scene memory the creation story's actors take (story.rs `pub const STATE_WORDS: usize = N;`), reserved with a creation scene's bundle.
pub fn story_words(story_source: &str) -> usize {
    story_source.lines().find_map(|l| l.strip_prefix("pub const STATE_WORDS: usize = ").and_then(|n| n.strip_suffix(';')).and_then(|n| n.parse().ok()))
        .expect("story.rs `pub const STATE_WORDS: usize = N;`")
}

/// The bytes of a room's actor list that main.rs `change_tree_room` keeps on its stack from the Door op's peek (`kept_list=[0u32;N]`):
/// a list up to that size is never loaded again, so nothing is read on top of the room kit that follows.
pub fn kept_list_bytes(main_source: &str) -> u64 {
    let at = main_source.find("kept_list=[0u32;").expect("main.rs change_tree_room kept_list not found") + "kept_list=[0u32;".len();
    let words: u64 = main_source[at..].split(']').next().and_then(|n| n.trim().parse().ok()).expect("kept_list length");
    words * 4
}
