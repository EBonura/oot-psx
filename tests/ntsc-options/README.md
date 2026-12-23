# NTSC File Select options

Run `sh tests/ntsc-options/verify.sh /absolute/path/to/new-folder` on the host.
Use the project's normal build slot. The reference function comes from the local
OoT source tree. The driver stubs sound requests and SRAM writes and records their
order and payload. Each step starts with a specified row, sound and targeting
setting. Four button combinations and seven values on each axis include both
thresholds, diagonal moves and B taking priority over all other inputs.

The Rust candidate takes discrete steps like Menu::stick. The comparison translates
axis values once, before calling the candidate. It does not test analog sampling,
repeat timers, menu entry, rendering, real card writes, sound output or gameplay
target selection. The candidate is not linked into the game. Keep F3 open until
the guest passes those checks, including a cold restart and Hold targeting.
