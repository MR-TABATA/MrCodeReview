<p align="center"><img src="art/icon.png" alt="MrCodeReview" width="128"></p>

# MrCodeReview

**レビューはコミット前に。**  
コミット前の未コミット変更を、観点（バグ・例外処理・セキュリティ・性能・テスト・整合性・型の不変条件・コメントの正確さ・読みにくさと重複・設計書やリポジトリの規約との照合 2 観点・Terraform 5 観点・文書 5 観点）ごとに AI にレビューさせ、引用行の厳密照合（ハルシネーション検証）を行うオープンソース開発ツールです。

**Mac アプリ（GUI）** と **ターミナル用 CLI（`mrcr`）** の両方を、制限なし・完全無料で提供しています。

[English](README.md)

<p align="center">
  <img src="art/hero.png" alt="MrCodeReview Mac アプリの画面" width="900">
</p>

---

## 特徴

### コア機能（GUI ＆ コマンド共通）: レビューはコミット前に。
- **自分の API キーで直接（BYOK）**: 中継サーバーなし。手元の環境変数や macOS キーチェーンから Anthropic API を直接呼び出します。差分は、手元から Anthropic API へ直接送られます（オフラインの道具ではありません）。
- **観点を混ぜない（1回1実行の原則）**: 1 つのプロンプトに複数の観点を混ぜず、観点ごとに集中して高精度にレビュー。結果は 1 つのレポートに束ねます。
- **でっち上げ（ハルシネーション）の即時検出**: モデルが引用した行が実際の差分に存在するかを文字列照合し、「根拠あり」「⚠️ 根拠不一致」を自動判定します。
- **レビュー履歴タイムライン ＆ インライン展開**: レビュー結果は初期画面のタイムラインに日付ごとに整理され、画面遷移なしでインライン展開して指摘の確認・仕分けができます。
- **Pure Rust & Tauri v2 実装**: 超軽量・高速。Apple Silicon ネイティブ対応（Developer ID 署名 ＋ Apple 公証済み）。

### ターミナルとエージェントを自動化する CLI（`mrcr`）の独自機能
- **Claude Code ＆ Antigravity プラグイン**: 公式プラグインを導入することで、チャット欄から `/mrcr`（前回以降の差分レビュー）や `/mrcr-handoff`（指摘の自動修正・DB完了報告）をスラッシュコマンドで直接実行できます。
- **Git フック（コミット直後のバックグラウンド自動レビュー）**: `mrcr hook enable` でコミット直後にバックグラウンド実行。コミット自体は止めずに、直前のコミットだけを自動でレビューします。
- **独自観点を Markdown で無尽蔵に追加**: `.mrcodereview/recipes/` に Markdown ファイルを置くだけでカスタム観点を何個でも追加でき、ターミナルや CI/CD パイプラインで実行できます。
- **重大度で CI・pre-push を止める（`--fail-on`）**: `mrcr review --fail-on high` は、しきい値（`high` / `medium` / `low`）以上の、根拠一致の指摘があるときだけ終了コード 1 にします。軽微な指摘で、パイプラインが落ちません。
- **双方向 MCP サーバー**: `mrcr mcp setup` で Claude Code や AGY とローカル DB を直結し、エージェントが指摘を読み取って対応結果を自動記録します。

<p align="center">
  <img src="art/runlog-feed.png" alt="MrCodeReview 初期画面の実行ログタイムラインとインライン展開" width="900">
</p>

---

## インストール

### 1. Mac アプリ（GUI）

公式サイトまたは GitHub Releases から DMG をダウンロードしてインストールできます。

- **[公式サイトからダウンロード（mrktools.app）](https://mrktools.app/mrcodereview/download/)**
- **[GitHub Releases からダウンロード](https://github.com/MR-TABATA/MrCodeReview/releases)**

> **動作環境**: macOS 13.0 以降（動作確認は Apple Silicon のみ）

### 2. CLI ツール (`mrcr`)

#### Homebrew (macOS)

```bash
brew install mr-tabata/tap/mrcr
```

#### npx（macOS・インストール不要）

Node.js 18 以降が要ります。版は固定してください。版を付けないと、`npx` は起動のたびに最新のコードを実行します。

```bash
npx @mr-tabata/mrcr@2.4.0 --help
```

いまは macOS だけです。バイナリは universal（Apple Silicon と Intel）ですが、動作を確かめたのは Apple Silicon だけです。

#### Cargo でビルド

```bash
git clone https://github.com/MR-TABATA/MrCodeReview.git
cd MrCodeReview
cargo install --path crates/mrcr
```

---

## 使い方

### 1. API キーの設定

中継サーバーはありません。手元の API キーで直接 LLM を呼び出します。

- **Mac アプリ**: 画面右上の「設定（⌘,）」から Anthropic API キーを入力（macOS キーチェーンに安全に保存されます）。
- **CLI**: 環境変数に設定します。
  ```bash
  export ANTHROPIC_API_KEY="sk-ant-..."
  ```

---

### 2. Mac アプリでの操作

1. アプリを起動し、左サイドバーに Git リポジトリを追加（または選択）します。
2. 上部の観点バー（`潜在バグ`、`セキュリティ` など）を選び、**「レビュー実行」** を押します。
3. 出てきた指摘を「対応」「保留」「却下」に仕分けます。
4. **「CLI に渡す」** ボタンを押すと、Claude Code や agy に渡すプロンプトと Handoff ファイルが自動生成されます。

---

### 3. CLI (`mrcr`) での操作

```bash
# 未コミットの変更を「潜在バグ」観点でレビュー（既定）
mrcr review

# 複数観点をカンマ区切りで実行（バグとセキュリティ）
mrcr review -r bugs,security

# 全観点を一括実行（組み込み＋`.mrcodereview/recipes/` に置いた独自のレシピ）
mrcr review --all

# 結果を標準出力（stdout）に出す
mrcr review -r bugs --stdout

# JSON 形式で出力（CI / スクリプト用）
mrcr review -r bugs -f json --stdout

# 重大度で終了コードを変える（CI・pre-push 用）: しきい値（high | medium | low）以上の、根拠一致の指摘があるときだけ 1
# --fail-on を付けなければ、指摘が 1 件でもあれば 1。エラーは常に 2
mrcr review -r bugs --fail-on high

# 差分の比較元を指定（例: HEAD~1 からの変更）
mrcr review -b HEAD~1

# 直近のコミット（HEAD~1..HEAD）だけ、または指定した 1 コミットだけをレビュー（未コミットの変更は含めない）
mrcr review --commit
mrcr review --commit <ハッシュ>

# 仕様書・設計書などの文書ファイル（.md / .txt）を直接レビュー（未コミット差分ではなく文書全体を検査）
mrcr review docs/spec.md
mrcr review docs/spec.md -r doc-core,doc-claims

# 利用可能な観点一覧を表示
mrcr recipes

# 観点の本文を表示（組み込みと同じ id のリポジトリ側の観点は、実際に使われる上書き後）
mrcr recipes show errors

# .mrcodereview/recipes/ の観点ファイルを検査（LLM は呼びません）
mrcr recipes check
mrcr recipes check my-angle --strict
```

---

### 4. コミットのあとの自動レビュー（Git フック）

Mac アプリ（リポジトリを選んで、**設定 → Git フック**）か、CLI で ON にします。

```bash
mrcr hook enable -r bugs,errors   # フックを入れて ON にする（観点は保存される）
mrcr hook status                  # ON/OFF・観点・フックが呼ぶ mrcr・直近の実行
mrcr hook log                     # 最近の実行（コミット・観点ごとの件数と時間。-n 件数、--json）
mrcr hook disable                 # フックを外す（観点の設定は残る）
```

- **動き**: そのリポジトリで `git commit` するたびに、`post-commit` フックが、**そのコミットだけ**（`mrcr review --commit <ハッシュ>`）を、バックグラウンドで、観点を 1 つずつレビューします。1 つの観点が失敗しても、残りは走ります。結果は、通常のレビュー履歴に入るので、Mac アプリで仕分けできます。フックは、コミットを**止めません**。重大度で止めたいときは、自分の `pre-push` フックや CI で、`mrcr review --fail-on high` を使ってください。
- **既存のフックは壊しません**: `.git/hooks/post-commit` に、印の付いた範囲だけを足す（外す）形です。`core.hooksPath` が `.git` の外を指すリポジトリ（husky など）は、書き換えずに、断ります。
- **設計書が要る観点**（`spec` など）には、リポジトリ内の設計書（`.md` / `.txt`、相対パス）が要ります。「Git フック」タブか、`mrcr hook enable -r spec --spec docs/spec.md` で指定します。
- **設定は、アプリのデータ置き場**（`hooks.json`、実行ログは `hooks.log`）に保存し、リポジトリの中には置きません。clone したリポジトリの設定で、コミットのたびに走る内容が変わることはありません。

**必要なものと制限**

- `mrcr`（CLI）が入っていること（Homebrew、または `npm i -g @mr-tabata/mrcr`）。`npx` で起動したものは、一時のキャッシュにあるので、フックからは使えません。
- フックから呼ばれる CLI は、**環境変数 `ANTHROPIC_API_KEY`** を読みます。Mac アプリに保存したキー（キーチェーン）は、見えません。キーが無いときは、実行ログに失敗として記録されます（コミットには、影響しません）。
- **コミットのたびに、選んだ観点の数だけ、LLM の API を呼びます**（従量課金）。必要な観点だけを選んでください。
- macOS のみ。`git commit --amend` や rebase での動きは、確認していません。

---

## CLI の実行例

意図的に危ない変更を入れたデモの Terraform（DB パスワードの直書き、5432 番ポートの `0.0.0.0/0` への開放、削除保護と最終スナップショットの無効化、DB の identifier の変更）をレビューした例です。

```bash
mrcr review -r tf-security,tf-replace -l en
```

![mrcr review の出力例](art/review-demo.png)

指摘ごとに、差分からの引用行が付きます。引用行が実際の差分にあれば `根拠あり`、なければ `⚠️ 根拠不一致` と区別されます（コマンドのレポートの表示。`-l en` では `Verified`／`Unverified evidence`。上の画像は `-l en`。画面では「引用（差分に実在）」「引用（この差分には見つからない）」）。ただし、見つかるのは引用の実在であって、指摘の理屈が正しいかどうかは保証しません。

---

## レシピ（レビュー観点）一覧

レシピは、**1 つの観点だけ**を見るプロンプトです。`-r <id>[,<id>…]` で選び、`--all` で全部を実行します。
差分（観点によっては、差分の外の関連コードも）から判断し、指摘ごとに実在する行の引用を求めます。

### 汎用コード（9 観点）

| ID | 見るもの |
|---|---|
| `bugs` | 今は動くが、特定の入力で壊れるコード。1 つのずれ、null・空の扱い、単位・符号・桁あふれ、条件式の誤り、状態の更新漏れ、非同期の競合、閉じ忘れ、文字コード・タイムゾーン、コピーの直し忘れ |
| `errors` | 失敗が握りつぶされる・成功扱いになる・追えなくなるコード。空の `catch`、エラー時の代替値、戻り値・終了コードの未確認、見えない非同期の失敗、原因情報の破棄、`unwrap`、タイムアウト・再試行の上限なし |
| `security` | インジェクション（SQL・コマンド・パス・XSS）、認証・認可の抜け、ハードコードされた秘密、未検証の入力（SSRF・デシリアライズ）、暗号の誤用 |
| `performance` | データが増えると遅くなる・重くなるコード。計算量、N+1・ループ内 I/O、直列の非同期、不要なコピー、メモリの増え続け、UI スレッドのブロック、正規表現のバックトラック、索引の不足 |
| `tests` | 差分内のテストで確かめられていない挙動の変更。未テストの分岐・失敗系、古いままのテスト、弱い・自明に通る検証、時刻・乱数・`sleep` に頼る壊れやすいテスト、回帰テストのない修正 |
| `consistency` | 変えていないコードとの矛盾。シグネチャ・戻り値を変えたのに古い呼び出し元、改名したのに残る参照、対の定義の片側だけの更新。差分の外の関連コードも使う |
| `types` | 壊れた値や不正な状態を作れてしまう型の作り。矛盾する状態、検査されない不変条件、外へ出た内部表現、取り違えやすい同じ型の値 |
| `comments` | コードと食い違ったコメント。古い説明、コードが守らない約束（「失敗しない」「スレッドセーフ」）、解決済みの TODO |
| `simplify` | 読み違いや修正漏れの元になる、重複・読みにくい書き方。書き方の好み・「もっと短く書ける」は指摘しません |

### 基準となる文書と照合する（2 観点）

渡した文書を基準に、差分を照合します。文書に書かれていることだけを根拠にし、指摘ごとに、差分の行と文書の行（`spec_quote`）の両方を引用します。

| ID | 見るもの |
|---|---|
| `spec` | `--spec` で渡した設計書・仕様書と、差分の矛盾（上の Git フックの説明を参照） |
| `conventions` | リポジトリの規約（根の `CLAUDE.md`・`AGENTS.md`）と、差分の矛盾。選んだときだけ全文を送り、初回に確認（`mrcr trust`）が要り、`--all` と、アプリの初回の選択には含みません |

### Terraform / HCL（5 観点）

| ID | 見るもの |
|---|---|
| `tf-state` | アドレスと state の対応。`count`/`for_each` の切り替え・キー変更、`moved` のない改名、`import`/`removed` の誤り |
| `tf-replace` | 意図しない再作成・データ消失。再作成を強いる属性変更、`lifecycle` の誤用、適用順による停止、保護のないデータ保持リソースの削除 |
| `tf-repro` | 環境や時間で結果が変わる点。バージョン制約の欠落・緩さ、ロックファイルのずれ、メジャー更新、`timestamp()`・「最新」の取得 |
| `tf-security` | 広すぎる IAM、外部公開（`0.0.0.0/0`・公開バケット）、暗号化・ログの無効化、ハードコード・`sensitive` 抜けの秘密 |
| `tf-refs` | variable / output / module の参照が、ファイルや環境をまたいで繋がっているか。差分の外の関連ファイルも使う |

### 文書（5 観点）

設計メモ・仕様書・README 向けです。差分に `.md`・`.mdx`・`.txt`・`.rst` があるときに自動判定されます。

| ID | 見るもの |
|---|---|
| `doc-core` | 設計・仕様の目的、それによって何が変わるか、他の手段・代替案の検証不足、「それホントに必要？」の確認 |
| `doc-claims` | 出典・測定・確認の方法がないまま書かれた、数字・結果・言い切り（「必ず」「無い」「無関係」など） |
| `doc-reality`（実験的） | 確かめた形跡がないまま事実として書かれた、外部のコマンド・パッケージ・API の名前、バージョン、料金、制限 |
| `doc-steps` | 読み手が行動に移れない箇所。前提の抜け、「後で決める」を決まったものとして使う、理由や戻し方のない決定、食い違う状態の記述 |
| `builder-check` | 計画を立てるのに、まだ答えが要る質問（範囲・順序・完了の条件）を、重要度の高い順に。`-r builder-check` と指定したときだけ走ります（ファイルを直接指定したときの既定には含みません） |

### カスタマイズ（独自レシピの追加）

リポジトリの `.mrcodereview/recipes/<id>.md` に Markdown を置くだけで自由に拡張できます。

- 組み込みと**同じ ID** → 組み込みを**上書き**
- **新しい ID** → 独自の観点を**追加**

組み込みのプロンプトは [`recipes/`](recipes)（日本語。既定）と [`recipes/en/`](recipes/en)（英語。`--lang en`）にあります。

#### 良い観点の書き方

観点は、AI（Claude Code など）に書かせても、自分で書いてもかまいません。組み込みの観点が手本です。

- **id（ファイル名）**: 半角の英数字・`-`・`_` だけ、40 文字まで、小文字。日本語や空白は、Git フックで使えません。
- **先頭の `# 見出し`** が、観点の名前になります。
- **書く順**: 役割（1 つの狙いだけ。「〇〇だけに集中するレビュアーです」）→ 見るもの（具体的な箇条書き）→ 守ること（差分とその周辺だけ・憶測しない・この観点で扱わないもの・スタイルの指摘はしない）→ **重大度の基準**（`high`・`medium`・`low` を、その観点の言葉で）。
- **重大度の基準は必須**です。無いと、重大度がばらつき、`--fail-on` の判定もぶれます。
- **JSON の出力形式と、引用の規則は、書かないでください。** MCR が観点の末尾に自動で付けます。
- 書いたら、`mrcr recipes check` で確かめます（下の節）。
- Claude Code のプラグインには、AI に観点を書かせるための手引き（スキル `mrcr-recipes`）が入っています。

#### 観点の検査（`mrcr recipes check`）

```bash
mrcr recipes check             # リポジトリ側の観点すべて（組み込みの観点は対象外）
mrcr recipes check my-angle    # 1 つだけ
mrcr recipes check --strict    # 警告でも終了コードを 1 にする
mrcr recipes check --json      # 機械が読める形で出力
mrcr recipes show my-angle     # 実際に使われる本文を表示
```

LLM は呼ばず、API キーも要りません。観点ファイルは、書き換えません。

- **エラー**（終了コード 1）: id が Git フックで使えない形（半角の英数字・`-`・`_` 以外、または 40 文字超）・本文が空・ファイルを読めない。
- **警告**: 重大度の基準（`high` / `medium` / `low`）が無い・マーカーの綴りの誤り（例: `<!--spec-->`。このままでは無視されます）・`# タイトル` が無い・組み込みの観点の上書き。
- **終了コード**: 0 ＝ 問題なし（または警告だけ）、1 ＝ エラーあり（`--strict` なら警告でも）、2 ＝ 検査できない（リポジトリが見つからない・存在しない id・組み込みの id を指定した）。
- **`--ai`**: さらに、LLM で、誤字・内容の矛盾・実現できない指示を確かめます。**外部の LLM の API を呼び、料金がかかります**（API キーが必要。観点ファイルの本文を送ります）。付けなければ、LLM は呼びません。指摘は警告として数え、引用した行が観点ファイルに無い指摘は除きます。小さな試験（わざと入れた不備 9 件・各 3 回・`claude-sonnet-5-5`）では、不備はすべて見つかり、余分な指摘が 1 件ありました（試料の本文にあった表記の揺れ）。ただし、不備は分かりやすいものだけで、微妙な不備は試していません。保証ではなく、補助として使ってください。
- Mac アプリの「観点」ページには、このリポジトリの観点が、検査の結果つきで並びます。「編集」（標準のアプリでファイルを開く）と「Finder で開く」もあります。

#### リポジトリの観点・指示の確認（`mrcr trust`）

リポジトリの `.mrcodereview/recipes/`（観点）と `.mrcodereview/instructions/`（パスごとの指示）は、**確認が済むまで使われません。** ほかの人が置いた観点や指示が、あなたの確認なしに、あなたの API キーで送られる LLM への内容に入らないようにするためです。

```bash
mrcr trust            # 内容を見て、確認する
mrcr trust --status   # 状態だけを見る
mrcr trust --revoke   # 確認を取り消す
mrcr trust --yes      # 聞かずに確認する（端末の無い CI 向け。内容を確かめたうえで）
```

- ファイルを書き換えると、確認は取り消されます。
- シンボリックリンクのファイルは読みません（リンク先がリポジトリの外のときに、中身が送られないようにするため）。
- **確認が済むまで、リポジトリの観点は、警告を出して飛ばされます**（実行は続きます）。以前から使っていた観点は、`mrcr trust`（CI では `mrcr trust --yes`）のあと、これまでどおり使えます。
- Mac アプリの「Git フック」タブにも、確認の状態と、確認・取り消しのボタンがあります。

#### パスごとの指示（`.mrcodereview/instructions/`）

ファイルの先頭に、対象のパスを書きます。差分のファイルがそのパスに当たったときだけ、残りの本文が、走らせる観点のプロンプトに足されます。観点の数も、LLM を呼ぶ回数も、増えません。

```markdown
<!-- paths: migrations/**, **/*.sql -->
マイグレーションは、後戻りできる形で書かれているかを、特に見ること。
```

置き場所は `.mrcodereview/instructions/<名前>.md` です。

- glob は、リポジトリの根からの相対パスです。`*`・`**`・`?` に対応します。`{a,b}`・`[abc]`・先頭の `!` には対応せず、警告を出します。
- 指示は、**走らせる全観点**のプロンプトに足されます（観点ごとの指定はありません）。
- 1 件の本文は 4,000 文字までです（暫定の値で、未計測）。超えた指示は、切り詰めず、使いません。
- 使うには、上の `mrcr trust` での確認が要ります。

#### 規約に照らしたレビュー（`conventions`）

リポジトリの根の `CLAUDE.md`・`AGENTS.md` を基準に、差分が規約に反していないかを照合します。**規約に書かれていることだけを根拠にし**、指摘ごとに、差分の行と規約の行の両方を引用します。

```bash
mrcr trust                 # 初回に、規約の内容を確認する（観点・指示の確認とは別に聞かれます）
mrcr review -r conventions
```

- **選んだときだけ**、規約ファイルの全文を LLM に送ります（`--all` と、アプリの初回の選択には含みません）。
- 小さなダミーのリポジトリで、実際の LLM で試しました（規約 3 つを、わざと破った変更）。3 つとも指摘されました。ただし、分かりやすい違反を 1 回試しただけで、実際のコードでの精度は測っていません。

---

## コーディングエージェント（Claude Code / agy）連携

### 1. シンプルな連携
```bash
# レビューを実行（.mrcodereview/out/review.md が生成される）
mrcr review -r bugs

# エージェントにそのまま直させる
claude ".mrcodereview/out/review.md の指摘を確認してコードを修正して"
```

### 2. 人間が仕分けた指摘だけを直させる（`mrcr handoff`）
1. Mac アプリ（または CLI）でレビューし、直してほしい指摘だけを **「対応」** に仕分けます。
2. エージェントが未対応の指摘を取得して修正します。
   ```bash
   mrcr handoff get             # 直す指摘をまとめて取得
   mrcr handoff get --json      # 構造化した JSON で取得
   ```
3. エージェントが結果を報告します。
   ```bash
   mrcr handoff report <review_id> 1,2 --did --text "何を直したか"
   ```
4. 報告は Mac アプリの画面にリアルタイムで反映されます。

> Claude Code 用のスキルを [`skills/mrcr-handoff`](skills/mrcr-handoff) に同梱しています。

### 3. MCP（Model Context Protocol）による双方向連携（推奨）

`mrcr mcp` により、Claude Code や `agy`（Google Antigravity）、VS Code Copilot から直接 MCR の SQLite DB を読み書きできます。手動でファイルを開いたり取り込みボタンを押す必要はありません。

```bash
# agy や Claude Code の設定ファイルに自動登録
mrcr mcp setup
```

`mrcr` をインストールせずに、`npx` でも使えます。ここでも版を固定してください。

```bash
npx @mr-tabata/mrcr@2.4.0 mcp setup
```

設定を自分で書く場合（たとえば `.vscode/mcp.json`）:

```json
{
  "mcpServers": {
    "mrcodereview": {
      "command": "npx",
      "args": ["-y", "@mr-tabata/mrcr@2.4.0", "mcp"]
    }
  }
}
```

版を上げたときは、この設定の版も、自分で更新してください。新しい版はレビューの DB を更新し、固定した古い版は、新しい DB を開けません（「このアプリを更新してください」と出ます）。Dock や Finder から起動したエージェントは、`PATH` に `npx` が無いことがあります。その場合は、`command` に `npx` のフルパスを書いてください。

登録後は、普段通りターミナルでエージェントに伝えるだけです：
> 「MrDiff の指摘を確認して直して」

エージェントが自動で指摘一覧を読み取り、コードを修正し、MCR の DB に「対応完了」を書き戻します。Mac アプリの画面もリアルタイムに「対応済み」に同期します。

### 4. Claude Code および Antigravity（AGY）向けプラグイン

MrCodeReview をプラグインとして導入することで、`/mrcr`（前回以降の差分レビュー）や `/mrcr-handoff`（手配された指摘の修正・報告）をスラッシュコマンドとして直接実行できます。

#### Claude Code

マーケットプレイスを追加してプラグインをインストールします：

```bash
claude plugin marketplace add MR-TABATA/MrCodeReview
claude plugin install mrcr
```

利用可能なコマンド:
- `/mrcr`: 未コミット変更または前回以降の差分（`--since-last`）をレビューします。
- `/mrcr-handoff`: MCR で手配された「直す」指摘を取得し、修正して報告します。

##### コマンド引数・オプション

スラッシュコマンドの後ろに、CLI と同様のオプションをそのまま渡せます：

**`/mrcr` の引数**
- `-r, --recipe <観点>`: レビュー観点を指定（例: `/mrcr -r bugs,security`）
- `--all`: 組み込み観点＋リポジトリの独自観点をすべて一括実行（例: `/mrcr --all`）
- `-C <パス>`: 対象リポジトリのパス（例: `/mrcr -C ../other-repo`）
- `-b, --base <コミット>`: 比較元コミットを指定（例: `/mrcr -b main`）
- `--commit [コミット]`: 特定のコミット 1 つだけをレビュー（ハッシュ指定や省略時 `HEAD`。例: `/mrcr --commit a1b2c3d`）
- `--spec <パス[:節]>`: 設計書・仕様書と差分を照合（例: `/mrcr --spec docs/spec.md:##認証`）
- `-f, --format <md|json>`: 出力形式を指定（例: `/mrcr -f json`）
- `-l, --lang <ja|en>`: 言語を指定（例: `/mrcr -l en`）
- `[ファイルパス]`: Git 差分ではなく指定文書全文を直接レビュー（例: `/mrcr docs/design.md`）

**`/mrcr-handoff` の引数**
- `-C <パス>`: 対象リポジトリのパスを指定（例: `/mrcr-handoff -C ../other-repo`）
- `[review_id]`: 特定のレビュー ID の指摘のみを取得（未指定時は未対応の全指摘を自動取得）

###### よく使う実行例

```bash
# 1. 普段のレビュー（未コミットまたは前回以降の差分を自動レビュー）
/mrcr

# 2. 観点を絞ってレビュー（潜在バグとセキュリティに集中）
/mrcr -r bugs,security

# 3. 設計書と差分を突き合わせて仕様漏れ・矛盾を検証
/mrcr --spec docs/spec.md

# 4. 設計書の特定の節（見出し）に絞って照合
/mrcr --spec docs/spec.md:##認証仕様

# 5. 特定のコミットをレビュー（コミットハッシュ指定、または直前コミット HEAD）
/mrcr --commit a1b2c3d
/mrcr --commit HEAD

# 6. 別フォルダのリポジトリをレビュー
/mrcr -C ../shop-api -r bugs

# 7. 手配された「対応」の指摘をエージェントに自動修正＆DB報告させる
/mrcr-handoff
```

#### Antigravity（AGY）

プラグイン用ディレクトリにクローンまたはシンボリックリンクを配置します：

```bash
git clone https://github.com/MR-TABATA/MrCodeReview.git ~/.gemini/config/plugins/mrcr
```

Antigravity が `.antigravity-plugin/plugin.json` を通じてスキル（`mrcr`, `mrcr-handoff`）を自動検出します。

---

## ライセンス

MIT License © 2026 Hitoshi TABATA
