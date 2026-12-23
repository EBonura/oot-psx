//! n64ref: N64 ground-truth tools for oot-psx parity work. All std-only.
//!
//!   n64ref csframe RDRAM.bin [TAG]      cutscene frame counter
//!   n64ref find-cam RDRAM.bin TAG       locate the field Camera struct
//!   n64ref posframe RDRAM.bin [TAG]     Epona world position + heading
//!   n64ref print-rider RDRAM.bin        Player + En_Horse joint tables
//!   n64ref rider-mount RDRAM.bin [TAG]  Link-on-Epona mount placement
//!   n64ref title-parity FRAMES [opts]   PS1 vs N64 title frame capture loop
//!
//! A dump is taken with `n64dump` (see README_ramdump.md).

mod parity;
mod ram;
mod readers;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let cmd = argv.first().map(String::as_str).unwrap_or("");
    let rest = if argv.is_empty() { &argv[..] } else { &argv[1..] };
    let tag = rest.get(1).map(String::as_str).unwrap_or("?");
    let dump = || ram::Ram::load(rest.first().unwrap_or_else(|| usage()));
    match cmd {
        "csframe" => readers::csframe(&dump(), tag),
        "find-cam" => {
            let Some(t) = rest.get(1) else { usage() };
            readers::find_cam(rest.first().unwrap_or_else(|| usage()), t)
        }
        "posframe" => readers::posframe(&dump(), tag),
        "print-rider" => readers::print_rider(&dump()),
        "rider-mount" => readers::rider_mount(&dump(), tag),
        "title-parity" => std::process::exit(parity::main(rest)),
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!("usage: n64ref csframe|find-cam|posframe|print-rider|rider-mount RDRAM.bin [TAG] | title-parity FRAMES [opts]");
    std::process::exit(2)
}
