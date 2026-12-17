#!/usr/bin/env bash
# 公開済みの配布物の sha256 が、Homebrew の formula（homebrew/mrcr.rb）に書いた値と合うかを確かめる。
#
# 書き間違いや、別の版の値を貼ると、`brew install` が sha256 の不一致で失敗し、利用者が入れられなくなる。
# formula の url の zip を実際に取得して、sha256 を計算し、formula の値と比べる（ネットワークが要る）。
#
# 使い方: scripts/verify-formula.sh [formula のパス]    （既定: homebrew/mrcr.rb）
# 終了コード: 0 = 一致 / 1 = 不一致・取得できない・formula を読めない
#
# 版や README の食い違い（ネットワーク不要）は、crates/mrcr/tests/formula_consistency.rs が見る。
# 注意: ここで見るのは、このリポジトリの formula（下書き）。brew が読むのは MR-TABATA/homebrew-tap の
# Formula/mrcr.rb なので、tap へ写したあとの値が合っているかは、このスクリプトでは見ない。
set -euo pipefail

cd "$(dirname "$0")/.."
FORMULA="${1:-homebrew/mrcr.rb}"

[ -f "$FORMULA" ] || { echo "formula が見つかりません: $FORMULA" >&2; exit 1; }

URL=$(sed -n 's/^[[:space:]]*url "\(.*\)"[[:space:]]*$/\1/p' "$FORMULA" | head -n 1)
WANT=$(sed -n 's/^[[:space:]]*sha256 "\(.*\)"[[:space:]]*$/\1/p' "$FORMULA" | head -n 1)
[ -n "$URL" ] || { echo "formula に url の行が見つかりません: $FORMULA" >&2; exit 1; }
[ -n "$WANT" ] || { echo "formula に sha256 の行が見つかりません: $FORMULA" >&2; exit 1; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "取得: $URL"
if ! curl -fsSL --retry 3 --retry-delay 2 -o "$TMP/asset.zip" "$URL"; then
  echo "配布物を取得できません（まだ公開していない版を指している、または URL の書き間違い）: $URL" >&2
  exit 1
fi

GOT="$(shasum -a 256 "$TMP/asset.zip" | cut -d' ' -f1)"
if [ "$GOT" != "$WANT" ]; then
  echo "sha256 が合いません。" >&2
  echo "  formula: $WANT" >&2
  echo "  実物   : $GOT" >&2
  exit 1
fi
echo "sha256 は一致しました: $GOT"
