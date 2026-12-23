#!/bin/sh
# headroom.sh <game.map> [base.map] -- the resident headroom of one OoT link, for every lane to see (build-disc.sh prints it after the pad line).
#   link slack  the bytes between __bss_end and the bound the link asserts, STACK_INIT - STACK_RESERVE (game/build_layout.rs,
#               read from this tree; 44 KB = 0xB000, so 0x801F4F00 on a stock link). This is the number a feature may spend on .data/.bss/pad statics.
#               STACK_INIT is read from the map (RAM_BASE + RAM_SIZE - 0x100, with a RAM_SIZE_OVERRIDE the map records): 0x801FFF00 stock,
#               0x801FDF00 for a program hosted under the scene core (RAM_SIZE_OVERRIDE = 0x1FE000 in a -T file, which the map carries).
#   SDK margin  the same distance to STACK_INIT - 0x8000 (the SDK's 32 KB reserve; 0x801F7F00 stock), which older logs called "image margin ... to the RAM bound":
#               it is STACK_RESERVE - 32 KB larger than the link slack (12,288 B now, 10,240 B before the stack reserve rose).
#   pad spare the dead space between the pad statics and the arena residue: resident .text growth is absorbed here for free; at zero the
#             whole dispatch jumps a 64 KB period. A zero-initialised static moves between .bss and the pad with
#             #[cfg_attr(target_arch = "mips", link_section = ".bss.oot_pad")]: pad spare and headroom trade 1:1.
#   movers    statics (.data/.bss/.oot_dispatch) that grew or shrank by 256 B or more against base.map (default: the installed library map,
#             i.e. main as last installed), plus the five biggest statics.
map=${1:?game.map}
here=$(cd "$(dirname "$0")" && pwd)
reserve=$(sed -n 's/^pub const STACK_RESERVE_BYTES: u32 = \(0x[0-9A-Fa-f]*\);.*/\1/p' "$here/../../game/build_layout.rs" | head -1)
export STACK_RESERVE=$((${reserve:-0xB000}))
base=${2:-${HEADROOM_BASE:-"$HOME/Downloads/ps1 games/Ocarina of Time (oot-psx)/Ocarina of Time (oot-psx).map"}}
perl -e '
  my ($map, $base) = @ARGV;
  sub rd { my ($f) = @_; my (%sym, %sec, $cur, %addr); open(my $h, "<", $f) or return (\%sym, \%sec, \%addr);
    while (<$h>) {
      if (/^([0-9a-f]+) ([0-9a-f]+) +([0-9a-f]+) +(\d+) (\.[A-Za-z_.]+|[A-Za-z_.]+)$/ && $5 !~ /^\.overlay/) { $cur = $5; $sec{$cur} += hex($3); next; }
      if (/^([0-9a-f]+) ([0-9a-f]+) +([0-9a-f]+) +(\d+) {17,}(\S.*)$/ && ($cur eq ".data" || $cur eq ".bss" || $cur eq ".oot_dispatch")) {
        my ($sz, $n) = (hex($3), $5); $sym{$n} += $sz if $sz > 0; next; }
      if (/^\s+0\s+0\s+0\s+1 (RAM_SIZE_OVERRIDE|RAM_SIZE) = (.*?)\s*$/) { $addr{"=$1"} = $2; next; }
      if (/^([0-9a-f]+) [0-9a-f]+ +0 +1 +(\S+) = /) { $addr{$2} = hex($1); }
      elsif (/^([0-9a-f]+) [0-9a-f]+ +0 +1 +(\S+)$/) { $addr{$2} = hex($1); }
    } return (\%sym, \%sec, \%addr); }
  my ($s, $c, $ad) = rd($map);
  my $bss_end = $ad->{"__bss_end"}; my $used = $ad->{"__oot_pad_used_end"}; my $end = $ad->{"__oot_dispatch_end"}; my $start = $ad->{"__oot_pad_start"};
  exit 0 unless $bss_end;
  # The stack top this link wrote: psoxide.ld RAM_SIZE = DEFINED(RAM_SIZE_OVERRIDE) ? RAM_SIZE_OVERRIDE : 2M. A map without that
  # line is not a psoxide.ld link and a non-numeric override cannot be read: say so rather than print the stock numbers.
  my $rs = $ad->{"=RAM_SIZE"} // ""; my $ov = $ad->{"=RAM_SIZE_OVERRIDE"};
  die "headroom: $map has no psoxide.ld RAM_SIZE line; cannot read the stack top\n" unless $rs =~ /DEFINED\(RAM_SIZE_OVERRIDE\)/;
  die "headroom: RAM_SIZE_OVERRIDE = $ov is not a number this script reads\n" if defined $ov && $ov !~ /^(0x[0-9A-Fa-f]+|\d+)$/;
  my $ram = defined $ov ? ($ov =~ /^0x/ ? hex($ov) : $ov + 0) : 0x200000; my $stack_init = 0x80000000 + $ram - 0x100;
  my $reserve = $ENV{STACK_RESERVE} + 0; my $bound = $stack_init - $reserve; my $slack = $bound - $bss_end; my $sdk_bound = $stack_init - 0x8000; my $margin = $sdk_bound - $bss_end; my $spare = $end - $used;
  sub c { my $n = shift; 1 while $n =~ s/^(-?\d+)(\d{3})/$1,$2/; $n }
  printf "headroom: link slack %s B (bss end 0x%X, bound 0x%X = STACK_INIT - STACK_RESERVE 0x%X; the link fails below 0) | pad spare %s B | SDK-bound margin %s B (to 0x%X, floor %s) | text %s data %s bss %s pad statics %s\n",
    c($slack), $bss_end, $bound, $reserve, c($spare), c($margin), $sdk_bound, c($reserve - 0x8000), c($c->{".text"}), c($c->{".data"}), c($c->{".bss"}), c($used - $start);
  my @big = sort { $s->{$b} <=> $s->{$a} } keys %$s; my @top = map { my $n = $_; $n =~ s/\s+\(.*$//; sprintf("%s %s", (split /::/, $n)[-1], c($s->{$_})) } @big[0..4];
  print "headroom: biggest statics: ", join("; ", @top), "\n";
  my ($bs, $bc) = rd($base);
  if (%$bs) {
    my @mv = grep { abs($s->{$_} - $bs->{$_}) >= 256 } grep { exists $s->{$_} || exists $bs->{$_} } keys %{{ %$s, %$bs }};
    @mv = sort { abs(($s->{$b} // 0) - ($bs->{$b} // 0)) <=> abs(($s->{$a} // 0) - ($bs->{$a} // 0)) } @mv;
    my @t = map { my $n = $_; my $d = ($s->{$_} // 0) - ($bs->{$_} // 0); $n =~ s/\s+\(.*$//; sprintf("%s %s%s", (split /::/, $n)[-1], $d >= 0 ? "+" : "", c($d)) } @mv[0 .. ($#mv < 7 ? $#mv : 7)];
    printf "headroom: movers vs base (statics >= 256 B): %s\n", @t ? join("; ", @t) : "none";
    printf "headroom: sections vs base: text %+d data %+d bss %+d\n", $c->{".text"} - $bc->{".text"}, $c->{".data"} - $bc->{".data"}, $c->{".bss"} - $bc->{".bss"};
  }
' "$map" "$base"
