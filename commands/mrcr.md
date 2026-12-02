---
description: MCR（MrCodeReview）を使って前回以降の差分（または未コミット変更）をコードレビューします
---

# /mrcr コマンド

ユーザーが `/mrcr` を実行しました。以下の手順でレビューを実行してください。

1. コマンド引数 `$ARGUMENTS` を確認します。
   - `-r <観点>`（例: `-r bugs,security`）や `--spec <設計書>`、`-C <リポジトリ>` などの指定があれば、それを `mrcr review --since-last` の引数としてそのまま渡します（例: `mrcr review --since-last $ARGUMENTS`）。
   - 引数が空なら、既定でカレントディレクトリに対し実行します:
     `mrcr review --since-last`
2. `mrcr` コマンドが存在しない場合は、Homebrew（`brew install mr-tabata/tap/mrcr`）または npm（`npm install -g @mr-tabata/mrcr`、または `npx -y @mr-tabata/mrcr@2.2.0 review --since-last`）のインストールを案内してください。
3. 実行結果の指摘事項（コード指摘）を要約してユーザーに報告し、修正を行うか確認してください。
