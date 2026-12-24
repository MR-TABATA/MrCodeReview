// src-tauri の構造体と対応する型。

export interface Recipe {
  id: string;
  title: string;
  /** builtin = 組み込み / repo = このリポジトリのレシピ */
  source: 'builtin' | 'repo';
  prompt: string;
  /** tool = LLM を呼ばず、外部の道具で検査する観点（いまは、実行できるものは無い） */
  kind: 'llm' | 'tool';
  /** 基準文書（設計書・仕様書）を参照する観点か */
  needs_spec?: boolean;
  /** `<!-- opt-in -->` の観点。選んだときだけ走る（初回のチェック・「すべて選ぶ」・`--all` に含めない） */
  opt_in?: boolean;
}

/** ボタンにするレシピと、気づいてほしいこと（設定の間違いなど）。 */
/** `check` の結果（CLI の `mrcr recipes check --json` と同じ形）。 */
export interface RecipeCheckIssue {
  level: 'error' | 'warning';
  code: string;
  message: string;
}
export interface RecipeCheckItem {
  id: string;
  file: string;
  issues: RecipeCheckIssue[];
}
export interface RecipeCheckReport {
  dir: string;
  checked: number;
  errors: number;
  warnings: number;
  recipes: RecipeCheckItem[];
}

export interface RecipeList {
  recipes: Recipe[];
  warnings: string[];
}

export interface ProviderInfo {
  id: string;
  label: string;
  note: string;
}

/** 登録リポジトリの、いまの状態（設定の「リポジトリ」タブ）。 */
export interface RepoStatus {
  path: string;
  /** ok: git のリポジトリ ／ missing: フォルダが無い ／ not_git: git のリポジトリではない */
  state: 'ok' | 'missing' | 'not_git';
  /** サブディレクトリを登録しているときの、リポジトリの根 */
  root: string | null;
}

/** 1 つのリポジトリの、データの量（履歴・指摘・仕分け・メモ）。 */
export interface RepoData {
  reviews: number;
  findings: number;
  triaged: number;
  memos: number;
  /** 「未」の指摘の数（未仕分け ＋ 対応中） */
  open: number;
  /** いちばん新しいレビューの日時（UNIX ミリ秒）。レビューが無ければ 0 */
  last_at: number;
}

/** リポジトリの一覧に出す、Git フックの要約（`repo_hooks`）。 */
export interface RepoHookBrief {
  /** 設定の ON/OFF（読めなかったときは false。理由は `error`） */
  enabled: boolean;
  /** フックのスクリプトに、管理のブロックが入っているか。**確認できなかったときは null**（「入っていない」と取り違えない） */
  installed: boolean | null;
  /** 確認できなかった理由。確認できたときは無い */
  error?: string | null;
}

export interface RepoDataRow extends RepoData {
  path: string;
}

/** BYOK（自分の API キー）の状態。キーそのものは来ない（末尾 4 文字だけ）。 */
export interface ByokStatus {
  /** このマシンで、キーを保管できるか（いまは macOS のキーチェーンだけ） */
  supported: boolean;
  key_set: boolean;
  key_last4: string | null;
  key_error: string | null;
  model: string;
  max_tokens: number;
  config_error: string | null;
}

export interface FileRef {
  path: string;
  bytes: number;
}

export interface Excluded {
  path: string;
  reason: string;
}

/** 比較元（差分の元になるコミット）。差分は、これからいまの作業ツリーまで。 */
export interface Base {
  /** 選んだ値（HEAD・HEAD~1・ハッシュなど） */
  spec: string;
  hash: string;
  /** そのコミットの 1 行説明 */
  subject: string;
}

/** 画面の「比較元」の選択肢。 */
/** 「前回の続きから」の材料（この観点の、前回のレビューと、そこからの続きの比較元）。 */
export interface ContinueInfo {
  id: string;
  seq: number | null;
  findings: number;
  created_at: number;
  /** 比較元の値（前回のレビュー時点の HEAD のハッシュ）。 */
  base: string;
}

export interface BaseOption {
  value: string;
  label: string;
  hint: string;
  /** 「前回のレビューの続き」のときだけ */
  last?: LastReviewInfo;
}

/** 前回のレビューの情報（バックエンドの `LastInfo`）。 */
export interface LastReviewInfo {
  /** 前回の実行時刻（UNIX ミリ秒） */
  created_at: number;
  /** 前回のレビュー時点の HEAD（短いハッシュ） */
  head_short: string;
  /** 前回と同じ HEAD で、最新のレビューが取られている観点の id。ここに無い観点は、前回より前の変更を見ていない */
  covered: string[];
}

export interface SnapshotInfo {
  repo: string;
  head: string;
  base: Base;
  diff_hash: string;
  diff_bytes: number;
  files: FileRef[];
  excluded: Excluded[];
  estimated_input_tokens: number;
}

export interface Finding {
  file: string;
  line: number | null;
  severity: string;
  title: string;
  detail: string;
  evidence: string;
  verified: boolean;
  /** linter の規則名（linter の指摘だけ） */
  rule: string | null;
  /** 基準文書（設計書・仕様書）からの引用原文 */
  spec_quote?: string | null;
  /** spec_quote が基準文書に実在するか */
  spec_verified?: boolean | null;
  /** spec_quote が一致した基準文書の表示名（複数の文書を渡したとき、どの文書の原文か）。一致しなかったとき・古い記録は無い */
  spec_source?: string | null;
}

export interface SectionMeta {
  level: number;
  title: string;
  line_start: number;
}

/** 登録した設計書フォルダ 1 つの状態（バックエンドの `SpecFolderInfo`）。登録は全体で最大 3 個 */
export interface SpecFolderInfo {
  /** 登録したフォルダ（絶対パス） */
  folder: string;
  /** フォルダを読めないときの理由（文）。あれば、ここから設計書は選べない */
  error: string | null;
}

/** 登録した設計書フォルダの一覧。設定の読み込みに失敗したときは、空にせず、理由を `error` に入れる */
export interface SpecFolderList {
  folders: SpecFolderInfo[];
  error: string | null;
}

export interface SpecParam {
  /** file: リポジトリ内 ／ folder: 設計書フォルダ（リポジトリの外） ／ paste: 貼り付け */
  source_type: 'file' | 'folder' | 'paste';
  file_path?: string | null;
  section?: string | null;
  paste_text?: string | null;
}

export interface SpecContext {
  display_name: string;
  content: string;
  content_hash: string;
  char_count: number;
}

export interface SpecPreview {
  display_name: string;
  content: string;
  char_count: number;
  estimated_tokens: number;
  content_hash: string;
  sections: SectionMeta[];
}

/** この指摘が、過去のどの指摘から仕分けを引き継いだか。 */
export interface Carry {
  from_review: string;
  from_index: number;
  state: TriageState;
  /** false = 引用がほぼ一致（完全一致ではない） */
  exact: boolean;
}

/** 前回の「対応」「待ち」の指摘が、今回どうなったか。 */
export interface Fate {
  from_review: string;
  from_index: number;
  title: string;
  file: string;
  state_before: TriageState;
  fate: 'persists' | 'gone' | 'not_reraised' | 'file_missing' | 'unknown';
}

/** 送った関連コード（差分に出ていない使用箇所）の 1 か所。 */
export interface RelatedSnippet {
  name: string;
  file: string;
  start: number;
  end: number;
  /** 行番号つきのコード */
  text: string;
}

/** 調べた名前ごとの結果。 */
export interface RelatedName {
  name: string;
  /** なぜ調べたか */
  why: string;
  /** 差分に出ていない使用箇所の数 */
  hits: number;
  status: 'sent' | 'none' | 'too_many' | 'budget';
  /** そのうち、送った使用箇所の数（古い記録には無い） */
  shown?: number | null;
}

/** 前後を付けずに、その行だけを送った使用箇所。 */
export interface RelatedLine {
  name: string;
  file: string;
  line: number;
  text: string;
}

export interface Related {
  names: RelatedName[];
  snippets: RelatedSnippet[];
  /** 古い記録には無い */
  lines?: RelatedLine[];
  /** 定義を変えたのに、上限で調べなかった名前（無いとき・古い記録では、項目ごと無い） */
  not_looked_up?: string[];
  notes: string[];
}

export interface Usage {
  input_tokens: number | null;
  output_tokens: number | null;
  cache_read_tokens: number | null;
  cache_write_tokens: number | null;
}

export interface ReviewRecord {
  id: string;
  created_at: number;
  repo: string;
  recipe: Recipe;
  provider: ProviderInfo;
  snapshot: {
    head: string;
    /** レビューしたときのブランチ名。古い記録・detached HEAD・文書レビューには、無い */
    branch?: string | null;
    /** 古い記録には無い（そのときは、HEAD との比較） */
    base?: Base;
    diff_hash: string;
    diff_bytes: number;
    files: FileRef[];
    excluded: Excluded[];
  };
  prompt: string;
  model: string;
  response_text: string;
  raw: string;
  usage: Usage;
  cost_usd: number | null;
  duration_ms: number;
  findings: Finding[];
  /** findings と同じ並び。引き継ぎ元が無ければ null（古い記録では空配列） */
  carries: (Carry | null)[];
  fates: Fate[];
  /** 実行した時点の「前回」（同じリポジトリ・同じ観点の直前）。初回・古い記録は無い */
  previous?: { id: string; created_at: number; findings: number; seq?: number | null } | null;
  /** 同じリポジトリ・同じ観点の中の連番（「潜在バグ_1」の 1） */
  seq?: number | null;
  /** 実行メモ（除外した件数など） */
  notes: string[];
  /** 送った関連コード。関連コードを使う観点のときだけ */
  related: Related | null;
  /** 参照した基準文書（設計書・仕様書）の情報。複数あるときは、先頭の 1 件 */
  spec?: SpecContext | null;
  /** 参照した基準文書の全部（指定した順）。無ければ（古い記録・1 件以下）、`spec` が全部 */
  specs?: SpecContext[];
  parse_error: string | null;
  error: string | null;
}

/** 指摘の仕分け。new = 未仕分け */
export type TriageState = 'new' | 'fix' | 'wait' | 'dismiss';

/** 指摘ごとの、対応メモ・対応済みの印・最後に仕分けた時刻。 */
export interface Note {
  memo: string;
  memo_at: number | null;
  /** 対応済みにした時刻。null = 済みにしていない */
  done_at: number | null;
  done_head: string | null;
  /** 最後に仕分けた時刻。null = 履歴なし（この機能より前の記録、または未仕分け） */
  triage_at: number | null;
  triage_head: string | null;
  /** 最後の仕分けが、あなたの操作か、前回のレビューからの引き継ぎか */
  triage_source: 'user' | 'carry' | null;
}

/** 連携エージェントの設定定義。 */
export interface AgentDef {
  id: string;
  name: string;
  command: string;
  args?: string[];
}

/** 「対応」の指摘を、CLI に渡すために書き出したファイル。 */
export interface HandoffFile {
  /** 絶対パス */
  path: string;
  /** リポジトリの根からの相対パス */
  rel: string;
  /** 「直す」にした指摘の件数 */
  count: number;
  /** CLI に貼る 1 行 */
  prompt: string;
  /** 書き出した文面そのもの（何を渡したかを、画面で見せる） */
  text: string;
}

/** 仕分けやメモを変えた結果。 */
export interface Handling {
  triage: TriageState[];
  notes: Note[];
}

/** 記録に、指摘ごとの仕分けと、対応の記録を添えたもの（記録そのものは書き換えない）。 */
/** （指摘ごとの記録は `finding_notes`。記録そのものにある `notes` は、実行メモ。） */
export type ReviewView = ReviewRecord & { triage: TriageState[]; finding_notes: Note[]; agent_reports: (AgentReport | null)[] };

/** エージェントの「対応の報告」（会話の記録から取り込んだ申告。実際に直ったかの確認ではない） */
export interface AgentReport {
  verdict: 'did' | 'skipped';
  text: string;
  /** 報告をログに書いた時刻（UNIX ミリ秒） */
  reported_at: number;
  /** 取り出したログの名前（セッションの ID） */
  source: string;
}

/** 「対応内容を取り込む」の結果 */
export interface AgentFetch {
  /** まだ、ログを読む許可をもらっていない（読まずに返した） */
  needs_consent: boolean;
  found: number;
  updated: number;
  files_scanned: number;
  files_with_tag: number;
  unreadable_lines: number;
  ignored: number;
  /** 上限のために、調べなかった古いログの数 */
  skipped_files: number;
  agent_reports: (AgentReport | null)[];
}

/** 履歴に出す、仕分けの件数。4 つを足すと、指摘の数になる（`store.rs` の `TriageCounts`） */
export interface TriageCounts {
  /** 未: 未仕分けと、「対応」にしたが、まだ済んでいないもの（判断待ちを除く） */
  open: number;
  /** 判断待ち: 「対応」にしたが、エージェントが「確認して対応しなかった」と申告していて、あなたの判断が残っているもの。古いデータには無い */
  pending?: number;
  /** 済み: 「対応」で、対応済みの印がある、またはエージェントが「対応した」と申告したもの */
  done: number;
  wait: number;
  dismiss: number;
}

export interface ReviewSummary {
  id: string;
  created_at: number;
  repo: string;
  recipe_title: string;
  provider_label: string;
  findings: number;
  verified: number;
  total_tokens: number | null;
  failed: boolean;
  /** 同じリポジトリ・同じ観点の中の連番（「潜在バグ_1」の 1）。番号を振る前の記録は無い */
  seq?: number | null;
  /** 仕分けの件数。読み取りに失敗したときは null */
  counts: TriageCounts | null;
  /** レビューしたときの HEAD のコミット（全文）。古い記録・読めない記録は、無い */
  head?: string | null;
  /** レビューしたときのブランチ名。古い記録・detached HEAD・文書レビューは、無い */
  branch?: string | null;
}

/** 設定項目 1 つぶんの説明（`settings.rs` の `meta()`）。 */
export interface SettingMeta {
  key: string;
  group: string;
  label: string;
  kind: 'integer' | 'number' | 'list' | 'select';
  unit: string;
  description: string;
  why_recommended: string;
  when_to_change: string;
  recommended: unknown;
  min: number | null;
  max: number | null;
  /** リポジトリ側の設定（.mrcodereview/settings.json）でも上書きできるか */
  repo_scope: boolean;
}

export interface SettingsView {
  /** いま有効な値（設定ファイルが正しくないときは推奨値） */
  values: Record<string, unknown>;
  meta: SettingMeta[];
  path: string;
  exists: boolean;
  /** 設定ファイルが正しくないときの理由 */
  error: string | null;
  /** 選んでいるリポジトリ側の設定 */
  repo: { path: string | null; keys: string[]; error: string | null };
}

/** トークン使用量の集計の 1 行（測った値だけを足したもの）。 */
export interface UsageRow {
  key: string;
  reviews: number;
  /** 失敗した実行（トークンは足していない） */
  failed: number;
  /** 成功したが、入力か出力のトークンが報告されなかった実行 */
  unreported: number;
  input: number;
  output: number;
  cache_read: number;
  cache_write: number;
}

export interface UsageSummary {
  since: number | null;
  total: UsageRow;
  by_recipe: UsageRow[];
  by_repo: UsageRow[];
  by_model: UsageRow[];
  /** 提供元が報告した金額の合計（参考） */
  cost_usd: number | null;
  cost_reviews: number;
  /** 壊れていて読めず、この集計に含めていない記録の件数 */
  unreadable: number;
}

/** レポート（成果物にできるレビューの記録）の、出力の指定。キー名は、Rust の `report::Options` と同じ。 */
export interface ReportOptions {
  repo: string | null;
  since_ms: number | null;
  until_ms: number | null;
  include_evidence: boolean;
  include_prompt: boolean;
  include_tokens: boolean;
  include_log: boolean;
  /** 表示する時刻の時差（分）。日本は 540 */
  tz_offset_min: number;
  /** レビューを 1 件ずつ選んだとき、その識別子。渡すと、その分だけを対象にする（リポジトリと期間は使わない） */
  review_ids: string[] | null;
  /** 出力言語（en / ja） */
  lang?: string;
}

export interface ReportSummary {
  reviews: number;
  failed: number;
  findings: number;
  fix: number;
  wait: number;
  dismiss: number;
  new: number;
  done: number;
  input: number;
  output: number;
  cache_read: number;
  cache_write: number;
  unreported: number;
}

export interface ReportPreview {
  html: string;
  summary: ReportSummary;
}

/** 「いまの差分」: レビューのときの比較元から、いまの作業ツリーまで */
export interface CurrentDiff {
  diff_text: string;
  diff_hash: string;
  /** いまの HEAD */
  head: string;
  files: number;
  excluded: Excluded[];
  /** レビューした時点の差分と、同じか */
  same_as_review: boolean;
}

/** Git フック（post-commit）の状態（`hooks::Status`）。 */
export interface HookLastRun {
  at_ms: number;
  /** 0=指摘なし・1=指摘あり・2=実行の失敗 */
  code: number;
  message: string;
}

/** 実行の中の、観点 1 つの結果。 */
export interface HookStep {
  recipe: string;
  index: number;
  total: number;
  ok: boolean;
  findings: number;
  ms: number;
  error: string | null;
}

/** 1 回の実行（開始・観点ごとの結果・終了）。 */
export interface HookRun {
  run: string;
  started_at_ms: number;
  commit: string | null;
  subject: string | null;
  recipes: string[];
  steps: HookStep[];
  /** running（実行中）・done（完了）・failed（失敗）・aborted（終わりが記録されないまま止まった） */
  state: 'running' | 'done' | 'failed' | 'aborted';
  code: number | null;
  message: string | null;
  findings: number | null;
  ms: number | null;
  /** この実行に添えられた案内（リポジトリ内の観点・指示を、確認が済んでいないため使わなかった、など）。古い版が返すときは無い */
  notes?: string[];
}

/** リポジトリ内の観点（.mrcodereview/recipes/）・パスごとの指示（.mrcodereview/instructions/）の、確認の状態。 */
export interface RepoTrust {
  repo: string;
  /** no-files（確認するものが無い）・trusted・never-confirmed・changed（確認したあとに変わった）・unreadable */
  state: 'no-files' | 'trusted' | 'never-confirmed' | 'changed' | 'unreadable';
  /** 対象のファイル（リポジトリの根からの相対パス） */
  files: string[];
  /** 使わなかった理由など */
  notes: string[];
  /** いま読んだ内容のハッシュ。確認するときに、画面に見せた内容と同じか、突き合わせる */
  hash: string;
  /** 規約ファイル（根の CLAUDE.md・AGENTS.md）の確認。観点 conventions を使うときだけ要る、別の確認 */
  conventions: RepoConventions;
}

export interface RepoConventions {
  state: 'no-files' | 'trusted' | 'never-confirmed' | 'changed' | 'unreadable';
  /** 送るファイルの名前と文字数（例: `CLAUDE.md（120 文字）`） */
  files: string[];
  /** 読まなかったファイルと理由（シンボリックリンクなど） */
  notes: string[];
  hash: string;
}

export interface HookStatus {
  repo: string;
  enabled: boolean;
  recipes: string[];
  /** 設計書が要る観点に渡す設計書（リポジトリ内の相対パス）。複数あるときは、先頭の 1 件。無ければ null */
  spec: string | null;
  /** 設計書の全部（指定した順）。無ければ空 */
  specs: string[];
  /** 設計書フォルダ（リポジトリの外）の中の設計書（設計書フォルダからの相対パス。指定した順）。無ければ空 */
  ext_specs: string[];
  installed: boolean;
  /** いま見つかる mrcr（CLI）。無ければ null */
  cli: string | null;
  /** フックのスクリプトに、実際に書かれている mrcr のパス（フックが入っていないときは null）。cli と違うことがある */
  hook_cli: string | null;
  /** フックを置けない理由（husky など）。あれば、入れられない */
  blocked: string | null;
  /** フックは入っているが、呼ぶ mrcr が無く、代わりも見つからない（更新・削除で）。入れ直す必要がある */
  target_missing: boolean;
  last_run: HookLastRun | null;
  /** 最近の実行（新しい順。途中経過つき） */
  recent: HookRun[];
  /** 実行ログの中で、読めなかった行の数（ほかのリポジトリの分を含む） */
  log_unreadable: number;
}
