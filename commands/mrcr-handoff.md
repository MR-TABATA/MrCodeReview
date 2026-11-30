---
description: MCR（MrCodeReview）の直近レビューの指摘事項（手配・直す一覧）を取得し、対応と報告を行います
---

# /mrcr-handoff コマンド

ユーザーが `/mrcr-handoff` を実行しました。MCR の「直す」指摘事項を確認し、対応を進めてください。

1. 直近の未対応指摘（手配リスト）を取得します。
   - MCP ツール `mrcr_get_handoff` が使える場合はそれを使用します。
   - CLI を使う場合は以下を実行します:
     `mrcr handoff` （特定リポジトリの場合は `mrcr handoff -C <repo>`）
2. 指摘がある場合:
   - 各指摘の内容（重要度、ファイル、該当行、問題点）を整理して表示します。
   - 指摘を 1 件ずつ検証・修正します。
   - 修正が完了したら、`mrcr handoff report <review_id> <finding_no> --did --text "<主語を明記した対応内容>"` で報告します（MCP ツール `mrcr_report` でも可）。
3. 指摘が 0 件の場合:
   - 「未対応の指摘はありません」と報告します。
