# MrCodeReview の規約

## 利用者に見える文は、日英の表に置く。日本語を直書きしない

- 画面・端末・エラー・案内など、**利用者に見える文は、`crates/mrcr-core/src/i18n.rs` の表（日本語と英語の両方）に置く。** コードに日本語の文字列を直接書かない。
- エラーは、`Result<_, String>` で日本語の文を返さず、**型（enum）で返し、画面に出す直前に `message(lang)` で文にする**（`RepoError`・`SnapshotError`・`HookError` などと同じ形）。
- 言語の渡し方: GUI はアプリの状態（`applang`）、CLI は `--lang`、Git フック（`mrcr hook run`）は設定（`settings.json` の `language`）。
- 新しい表には、次のテストを付ける: 英語に日本語が混ざらない／日本語と英語で `{…}` の名前が同じ集合。
- **例外（日本語のままにしてよい）**:
  - エージェント向けの出力（`mrcr handoff`・MCP の説明・貼り付け用の指示）。`agent_report.rs` が日本語の語を読むため。
  - 開発者向けのログ・診断（`eprintln!` の内部診断、OS の内部 API の失敗）。
  - 記録に保存される名前（例: 貼り付けた要件の表示名）。
- **検査**: `crates/mrcr-core/tests/japanese_literals.rs` が、日本語の直書きの行数をファイルごとに数え、上限を超えると落ちる（新しいファイルは上限 0）。例外に当たるときだけ、そのファイルの `ALLOWED` に、理由つきで足す。直書きを減らしたら、上限も下げる。
- 設計と進め方: 設計書 `~/Git/Dock/spec/MrCodeReview/next/ja-literals/`（非公開）。
