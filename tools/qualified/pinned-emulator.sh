#!/bin/zsh
# The emulator pinned in emulator.lock.json: builds psoxide-gate and the headless frontend from that
# revision once, profile-guided and with the native tier, under .psoxide-emulator/<revision>/, and
# points .psoxide-emulator/current at the result. The journey and perf runners default to it.
#   tools/qualified/pinned-emulator.sh [build]    build if missing, print the bin directory
# EMULATOR_SOURCE: a local PSoXide-emulator checkout that already has the revision (default
# ../PSoXide-emulator); otherwise the revision is fetched shallow from the lock's repository.
set -e
HERE=${0:A:h}; ROOT=${HERE:h:h}
LOCK=$ROOT/emulator.lock.json
REV=$(sed -n 's/.*"revision": "\([0-9a-f]*\)".*/\1/p' $LOCK | head -1)
REPO=$(sed -n 's/.*"repository": "\([^"]*\)".*/\1/p' $LOCK | head -1)
[ -n "$REV" ] || { echo "no revision in $LOCK" >&2; exit 2 }
TREE=$ROOT/.psoxide-emulator/$REV
BIN=$TREE/target/release
STAMP=$TREE/.built
if [ ! -f $STAMP ] || [ ! -x $BIN/psoxide-gate ] || [ ! -x $BIN/frontend ]; then
  mkdir -p $TREE/src
  SRC=${EMULATOR_SOURCE:-$ROOT/../PSoXide-emulator}
  if [ -d $SRC/.git ] && git -C $SRC cat-file -e $REV^{commit} 2>/dev/null; then
    git -C $SRC archive $REV | tar -x -C $TREE/src
  else
    G=$TREE/fetch.git; rm -rf $G; git init -q --bare $G
    git -C $G fetch -q --depth 1 --no-tags $REPO $REV
    git -C $G archive FETCH_HEAD | tar -x -C $TREE/src
    rm -rf $G
  fi
  cd $TREE/src
  # The committed profile fits the package set below; a profile only binds symbols from the invocation
  # that recorded it (the emulator's Makefile build-pgo) (the native tier is the frontend default from e6665d1).
  RAW=$TREE/profile; mkdir -p $RAW
  gzip -dc pgo/psoxide.profdata.gz > $RAW/psoxide.profdata
  RUSTFLAGS="-Cprofile-use=$RAW/psoxide.profdata" CARGO_TARGET_DIR=$TREE/target \
    cargo build --locked --release -p psoxide-jit -p psoxide-gate -p psoxide-emulator \
    --bins --examples >&2
  shasum -a 256 $BIN/psoxide-gate $BIN/psoxide-emulator > $STAMP
fi
ln -sfn $BIN $ROOT/.psoxide-emulator/current
echo $BIN
