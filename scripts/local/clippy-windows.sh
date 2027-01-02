#!/bin/sh
# Run clippy on the Rust code as Windows builds it, on Linux. It finds an import, a type or
# a warning that only the Windows job of CI would show. It runs no test.
#
#     scripts/local/clippy-windows.sh
#
# Clippy links nothing, but some build scripts call the tools of MinGW. Stubs that only
# create their output file stand in for them, so nobody has to install MinGW.
set -eu
cd "$(dirname "$0")/../.."

target=x86_64-pc-windows-gnu
rustup target add "$target"

# A folder of its own: a normal build must never find the empty libraries of the stubs.
# It is a real path, because Cargo runs the build scripts in other folders.
export CARGO_TARGET_DIR="$PWD/target/clippy-windows"
stubs="$CARGO_TARGET_DIR/stubs"
mkdir -p "$stubs"
cat >"$stubs/stub" <<'STUB'
#!/bin/sh
# The output is the argument after one of these options, or the archive that `ar` gets.
take=
for argument in "$@"; do
  if [ -n "$take" ]; then
    : >"$argument"
    take=
    continue
  fi
  case $argument in
    -o | --output | --output-lib) take=1 ;;
    --output=* | --output-lib=*) : >"${argument#*=}" ;;
    -o?*) : >"${argument#-o}" ;;
    -*) ;;
    *.a | *.lib) [ -e "$argument" ] || : >"$argument" ;;
  esac
done
STUB
chmod +x "$stubs/stub"
for tool in gcc ar windres ranlib dlltool; do
  ln -sf stub "$stubs/x86_64-w64-mingw32-$tool"
done

PATH="$stubs:$PATH" cargo clippy --workspace --all-targets --locked --target "$target" -- -D warnings
