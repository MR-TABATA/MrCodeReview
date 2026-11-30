---
name: mrcr
description: MCR（MrCodeReview）の CLI を使って、前回以降（または未コミット）のコード差分をレビューする。ユーザーが明示的に /mrcr と入力したときのみ実行する。
disable-model-invocation: true
---

# MCR で前回以降の差分をレビューする

ユーザーが `/mrcr` を入力したときに、`mrcr review --since-last` を実行してコードレビューを行います。
レビューは外部 LLM の API を消費するため、**モデルが自発的にこのスキルを呼び出してはいけません（手動入力のみ）**。

## 1. コマンドの確認

実行前に `mrcr` コマンドが利用可能か確認します。

1. `mrcr --version` を実行してバージョンを確認します。
2. もし `command not found` になる場合は、以下のパスを確認します。
   - `/opt/homebrew/bin/mrcr`
   - `/usr/local/bin/mrcr`
3. それでも見つからない場合、またはバージョンが `2.1.0` 未満の場合は、以下のインストール案内を出して停止します。

```bash
# Homebrew の場合
brew install mr-tabata/tap/mrcr
# またはアップデート
brew upgrade mrcr

# npm の場合
npm install -g @mr-tabata/mrcr
```

## 2. レビューの実行

引数に応じて以下のコマンドを実行します。

### カレントディレクトリをレビューする場合（引数なし）
```bash
mrcr review --since-last
```

### 対象リポジトリを指定する場合（引数あり）
```bash
# 名前で指定（過去の履歴から検索）
mrcr review --since-last -C <リポジトリ名>

# パスで指定
mrcr review --since-last -C <リポジトリのパス>
```

- レビュー範囲は自動判定されます:
  - 前回のレビュー履歴があれば「前回レビュー以降の差分」
  - 履歴がなければ「未コミット差分」
- 実行時に、CLI が解決した対象リポジトリ名・絶対パス・差分規模・判定理由を出力します。
- 実行結果（指摘件数・レポート保存先・要約）をユーザーにそのまま報告してください。
