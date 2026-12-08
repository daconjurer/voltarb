#!/usr/bin/env bash
# Builds the project site into dist/voltarb, as GitHub Pages serves it under /voltarb:
# the Astro landing page at /, the mdBook guide at /book/ and rustdoc at /api/rust/.
# Then checks every link and anchor in the site and the book, including the README's links
# to the published site, which are mapped onto the build.
#
# Needs cargo, uv, pnpm, mdbook and lychee. Preview with `python3 -m http.server -d dist`
# and open http://localhost:8000/voltarb/.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
out=dist/voltarb
rm -rf dist

RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked

# The book's generated chapters, then the book. mdBook has no option to fail on warnings.
uv run python book/generate.py
rm -rf target/book
# `|| status=$?` keeps set -e from exiting before the log is shown.
status=0
log=$(mdbook build book -d "$root/target/book" 2>&1) || status=$?
echo "$log"
if [ "$status" -ne 0 ]; then
  exit "$status"
fi
if grep -q WARN <<<"$log"; then
  echo "mdbook warned; failing the build" >&2
  exit 1
fi

(cd site && pnpm install --frozen-lockfile && pnpm build)

mkdir -p "$out/api"
cp -R site/dist/. "$out/"
cp -R target/book "$out/book"
cp -R target/doc "$out/api/rust"

# rustdoc's own pages are not scanned (their links are rustdoc's), but links into them are.
lychee --offline --include-fragments --no-progress \
  --root-dir "$root/dist" \
  --remap "https://daconjurer.github.io/voltarb file://$root/$out" \
  "$out/index.html" "$out/book/**/*.html"
