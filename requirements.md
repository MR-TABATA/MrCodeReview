# Claude Code および Antigravity 向けプラグイン化

- 作成日: 2026-11-30
- 会話を再開するには（ターミナルに貼る）:
  ```
  cd /Users/hitoshi/Git/MrCodeReview && agy --resume c03aa3bf-653c-41e2-927e-a9875fa47445
  ```
- 関連: [design.md](design.md) ／ [tasks.md](tasks.md)

## 目的
MrCodeReview（MCR）を Claude Code および Google Antigravity（AGY）の両環境から簡単に利用できるように、プラグインとして配布・導入可能にする。

## やらないこと
- MCR CLI（`mrcr`）バイナリの内部ロジックやコマンド仕様の変更
  - なぜ: CLI は v2.1.0 としてすでに完成・公開されているため
- Claude Code および Antigravity 以外のエージェント（Cursor, Devin 等）向け専用設定
  - なぜ: 会話で指定された対象が Claude Code と Antigravity の 2 種であるため

## 受け入れ基準
- Claude Code のプラグインとして導入可能（`.claude-plugin/` による設定、`/mrcr` および `/mrcr-handoff` コマンド/スキル提供）（確かめ方: プラグイン設定ファイルおよびスキルの存在と構文確認）
- Antigravity のプラグインとして導入可能（`.antigravity-plugin/plugin.json` 提供）（確かめ方: AGY プラグイン設定ファイルの存在と仕様準拠確認）
- MCR の手配・指摘取得（handoff）と報告（report）を行うスキル/コマンドが含まれる（確かめ方: `skills/mrcr-handoff/SKILL.md` または `commands/mrcr-handoff.md` の確認）

## 未決事項
- プラグイン導入時の MCP サーバー自動設定の詳細（Claude Code のプラグイン定義内での MCP 自動読み込みサポート状況）

## 改訂履歴
- 2026-11-30 作成
