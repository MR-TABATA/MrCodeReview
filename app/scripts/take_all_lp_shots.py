#!/usr/bin/env python3
"""
Generate all LP & README screenshots for MrCodeReview (ja and en):
1. hero: Review detail screen (hero-v2, hero)
2. runlog-feed: Initial screen with execution log timeline & inline expansion (feature-runlog, runlog-feed)
3. evidence: Findings with verified quote & evidence mismatch (feature-evidence)
4. sent: Diff to send panel expanded (feature-sent)
5. handoff: Coding agent handoff panel (feature-handoff)
6. report: Report export screen (feature-report)
7. plugin: Claude Code & Antigravity plugin execution terminal (feature-plugin)

Outputs to:
- MrCodeReview/art/
- MrkTools/public/assets/mrcodereview/media/
- MrkTools/local/hero-shots/mrcodereview/
"""
import copy
import datetime
import importlib.util
import json
import os
import pathlib
import socket
import subprocess
import sys
import time
import urllib.request
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent  # MrCodeReview/
APP = ROOT / "app"
MRKTOOLS = pathlib.Path.home() / "Git/MrkTools"

EXE = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
if not os.path.exists(EXE):
    EXE = "/Users/hitoshi/Library/Caches/ms-playwright/chromium_headless_shell-1234/chrome-headless-shell-mac-arm64/chrome-headless-shell"

spec = importlib.util.spec_from_file_location("lp_en", APP / "scripts" / "take_lp_shots_en.py")
lp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lp)

JA_FINDINGS = [
    ("ユーザー入力を SQL に直接つないでいる", "id をそのまま SQL に連結しているため、`1 OR 1=1` のような入力で、全ユーザーの行が返ります。プレースホルダ（$1）に戻してください。"),
    ("秘密の値がソースに直書きされている", "コミットすると、履歴に残ります。環境変数から読む形にしてください。"),
    ("リトライの上限が無い", "失敗が続くと、無限に再試行します。"),
]
JA_RECIPES = ["セキュリティ", "潜在バグ", "例外処理", "パフォーマンス", "テスト不足", "ファイル間の不整合"]

NOW = 1795500000000
JST = datetime.timezone(datetime.timedelta(hours=9))


def ms(d, h, m, s):
    return int(datetime.datetime(2026, 11, d, h, m, s, tzinfo=JST).timestamp() * 1000)


def make_hook_status(lang):
    ja = lang == "ja"
    return {
        "repo": "/Users/me/Git/shop-api",
        "enabled": True,
        "recipes": ["bugs", "security"],
        "spec": None,
        "installed": True,
        "cli": "/opt/homebrew/bin/mrcr",
        "hook_cli": "/opt/homebrew/bin/mrcr",
        "blocked": None,
        "target_missing": False,
        "last_run": None,
        "recent": [
            {
                "run": "run-hook-1",
                "started_at_ms": ms(25, 12, 10, 0),
                "commit": "a4f82bc",
                "subject": "SQL クエリのプレースホルダ修正" if ja else "Fix SQL query placeholders",
                "recipes": ["bugs", "security"],
                "steps": [
                    {"recipe": "bugs", "index": 1, "total": 2, "ok": True, "findings": 0, "ms": 2800, "error": None},
                    {"recipe": "security", "index": 2, "total": 2, "ok": True, "findings": 1, "ms": 3200, "error": None},
                ],
                "state": "done",
                "code": 1,
                "message": "レビュー完了（指摘あり 1 件）" if ja else "Review finished (1 finding)",
                "findings": 1,
                "ms": 6000,
            }
        ],
        "log_unreadable": 0,
    }


def add_continuity_data(d, lang):
    ja = lang == "ja"
    rev = d["review"]
    first = d["hist"][0]
    prev = {
        **first,
        "id": "r0",
        "seq": 1,
        "created_at": ms(24, 18, 0, 0),
        "findings": 4,
        "verified": 4,
        "total_tokens": 2400,
        "counts": {"open": 0, "done": 3, "wait": 1, "dismiss": 0},
    }
    first["seq"] = rev["seq"] = 2
    first["created_at"] = ms(25, 11, 30, 0)
    d["hist"].insert(1, prev)
    rev["previous"] = {"id": "r0", "created_at": prev["created_at"], "findings": 4, "seq": 1}
    titles = (
        [
            ("ユーザー入力を SQL に直接つないでいる", "api/users.py"),
            ("レート制限超過時のステータスコードが違う", "middleware.py"),
            ("ログ出力の書式が揃っていない", "logger.py"),
            ("セッションの有効期限を確かめていない", "auth.py"),
        ]
        if ja
        else [
            ("Direct SQL string concatenation from user input", "api/users.py"),
            ("Rate limit status code mismatch", "middleware.py"),
            ("Inconsistent logging format", "logger.py"),
            ("Missing session expiration check", "auth.py"),
        ]
    )
    rev["previous_findings"] = [
        {
            "index": i,
            "title": t,
            "file": f,
            "line": (i + 1) * 10,
            "status": "done" if i < 3 else "wait",
            "memo": "PR #42 で対応" if (ja and i < 3) else ("Fixed in PR #42" if i < 3 else None),
        }
        for i, (t, f) in enumerate(titles)
    ]
    fates = ["persisted", "new", "new"]
    sources = [{"review_id": "r0", "index": 0}, None, None]
    for finding, fate, src in zip(rev["findings"], fates, sources):
        finding["fate"] = fate
        finding["source"] = src


JA_HANDOFF = (
    "以下のコードレビュー指摘を修正してください。\n"
    "(MrCodeReview / セキュリティ / HEAD 6dae70c8)\n"
    "ID: mrcr:r1\n\n"
    "## 対応\n\n"
    "1. [high] ユーザー入力を SQL に直接つないでいる\n"
    "   場所: db.js:4\n"
    "   引用: pool.query('SELECT * FROM users WHERE id = ' + id)\n"
    "   壊れ方: id をそのまま SQL に連結しているため、`1 OR 1=1` のような入力で全ユーザーの行が返ります。\n\n"
    "2. [high] 秘密の値がソースに直書きされている\n"
    "   場所: config.js:3\n"
    "   引用: secret: 'demo-not-a-real-secret'\n\n"
    "## 今回は見送り\n\n"
    "3. リトライの上限が無い (app.py:12)"
)

EN_HANDOFF = (
    "Please fix the following code review findings.\n"
    "(MrCodeReview / Security / HEAD 6dae70c8)\n"
    "ID: mrcr:r1\n\n"
    "## Fix\n\n"
    "1. [high] Direct SQL string concatenation from user input\n"
    "   Location: db.js:4\n"
    "   Quote: pool.query('SELECT * FROM users WHERE id = ' + id)\n"
    "   Scenario: Passing '1 OR 1=1' as id returns all user records\n\n"
    "2. [high] Hardcoded secret in source code\n"
    "   Location: config.js:3\n"
    "   Quote: secret: 'demo-not-a-real-secret'\n\n"
    "## Not now\n\n"
    "3. Unbounded retry loop (app.py:12)"
)


def make_report_data(lang):
    ja = lang == "ja"
    if ja:
        html = """<div class="report">
  <h1>コードレビュー記録 — shop-api</h1>
  <table class="rsum">
    <tbody>
      <tr><th>対象リポジトリ</th><td>/Users/me/Git/shop-api (main)</td></tr>
      <tr><th>レビュー回数</th><td class="n">1 回（失敗 0 回）</td></tr>
      <tr><th>指摘件数</th><td class="n">3 件（対応 2 / 待ち 1 / 無視 0）</td></tr>
      <tr><th>トークン合計</th><td class="n">入力 1,500 / 出力 320 / キャッシュ読込 3,200</td></tr>
    </tbody>
  </table>
  <h2>指摘一覧</h2>
  <table class="rlist">
    <thead>
      <tr><th>#</th><th>重要度</th><th>ファイル</th><th>タイトル</th><th>根拠</th><th>判断</th></tr>
    </thead>
    <tbody>
      <tr><td class="n">1</td><td><span class="sev sev-high">high</span></td><td>db.js:4</td><td>ユーザー入力を SQL に直接つないでいる</td><td>根拠あり</td><td>対応</td></tr>
      <tr><td class="n">2</td><td><span class="sev sev-high">high</span></td><td>config.js:3</td><td>秘密の値がソースに直書きされている</td><td>根拠あり</td><td>対応</td></tr>
      <tr><td class="n">3</td><td><span class="sev sev-medium">medium</span></td><td>app.py:12</td><td>リトライの上限が無い</td><td>根拠不一致</td><td>待ち</td></tr>
    </tbody>
  </table>
  <h2>詳細</h2>
  <div class="rfinding s-fix">
    <h4><span class="sev sev-high">high</span> #1 ユーザー入力を SQL に直接つないでいる — db.js:4</h4>
    <p>id をそのまま SQL に連結しているため、<code>1 OR 1=1</code> のような入力で全ユーザーの行が返ります。プレースホルダ（$1）に戻してください。</p>
    <p class="ev-label">引用（根拠あり）</p>
    <pre>pool.query('SELECT * FROM users WHERE id = ' + id)</pre>
  </div>
  <div class="rfinding s-fix">
    <h4><span class="sev sev-high">high</span> #2 秘密の値がソースに直書きされている — config.js:3</h4>
    <p>コミットすると履歴に残ります。環境変数から読む形にしてください。</p>
    <p class="ev-label">引用（根拠あり）</p>
    <pre>secret: 'demo-not-a-real-secret'</pre>
  </div>
</div>"""
    else:
        html = """<div class="report">
  <h1>Code Review Report — shop-api</h1>
  <table class="rsum">
    <tbody>
      <tr><th>Repository</th><td>/Users/me/Git/shop-api (main)</td></tr>
      <tr><th>Reviews</th><td class="n">1 run (0 failed)</td></tr>
      <tr><th>Findings</th><td class="n">3 total (Fix 2 / Wait 1 / Dismiss 0)</td></tr>
      <tr><th>Tokens</th><td class="n">Input 1,500 / Output 320 / Cache read 3,200</td></tr>
    </tbody>
  </table>
  <h2>Findings Summary</h2>
  <table class="rlist">
    <thead>
      <tr><th>#</th><th>Severity</th><th>Location</th><th>Title</th><th>Evidence</th><th>Triage</th></tr>
    </thead>
    <tbody>
      <tr><td class="n">1</td><td><span class="sev sev-high">high</span></td><td>db.js:4</td><td>Direct SQL string concatenation from user input</td><td>Verified</td><td>Fix</td></tr>
      <tr><td class="n">2</td><td><span class="sev sev-high">high</span></td><td>config.js:3</td><td>Hardcoded secret in source code</td><td>Verified</td><td>Fix</td></tr>
      <tr><td class="n">3</td><td><span class="sev sev-medium">medium</span></td><td>app.py:12</td><td>Unbounded retry loop</td><td>Mismatch</td><td>Wait</td></tr>
    </tbody>
  </table>
  <h2>Details</h2>
  <div class="rfinding s-fix">
    <h4><span class="sev sev-high">high</span> #1 Direct SQL string concatenation from user input — db.js:4</h4>
    <p>The <code>id</code> parameter is concatenated directly into the SQL query without parameterization. Use a placeholder ($1) instead.</p>
    <p class="ev-label">Cited line (Verified)</p>
    <pre>pool.query('SELECT * FROM users WHERE id = ' + id)</pre>
  </div>
  <div class="rfinding s-fix">
    <h4><span class="sev sev-high">high</span> #2 Hardcoded secret in source code — config.js:3</h4>
    <p>Committing this file will expose secrets in git history. Read this from an environment variable instead.</p>
    <p class="ev-label">Cited line (Verified)</p>
    <pre>secret: 'demo-not-a-real-secret'</pre>
  </div>
</div>"""
    return {
        "html": html,
        "summary": {
            "reviews": 1,
            "failed": 0,
            "findings": 3,
            "fix": 2,
            "wait": 1,
            "dismiss": 0,
            "new": 0,
            "done": 0,
            "input": 1500,
            "output": 320,
            "cache_read": 3200,
            "cache_write": 410,
            "unreported": 0,
        },
    }


def get_demo_data(lang):
    d = copy.deepcopy(lp.make_demo_data())
    ja = lang == "ja"
    base_obj = {
        "spec": "HEAD",
        "hash": "6dae70c8",
        "subject": "ユーザー検索エンドポイントを追加" if ja else "Add user search endpoint",
    }
    d["snap"]["base"] = base_obj
    d["review"]["snapshot"]["base"] = base_obj
    d["review"]["snapshot"]["branch"] = "main"
    if ja:
        for f, (t, det) in zip(d["review"]["findings"], JA_FINDINGS):
            f["title"], f["detail"] = t, det
        for r, t in zip(d["recipes"]["recipes"], JA_RECIPES):
            r["title"] = t
        d["review"]["recipe"] = d["recipes"]["recipes"][0]
        d["providers"][0]["note"] = "自分の API キーで、直接送ります。中継のサーバはありません。"
        d["snap"]["excluded"] = d["review"]["snapshot"]["excluded"] = [{"path": "package-lock.json", "reason": "ロックファイル"}]
        d["hist"][0]["recipe_title"], d["hist"][1]["recipe_title"], d["hist"][2]["recipe_title"] = "セキュリティ", "潜在バグ", "例外処理"
        d["hist"][2]["provider_label"] = "Anthropic API"
        d["settings"]["values"]["language"] = "ja"
    add_continuity_data(d, lang)
    d["hist"][0]["counts"] = {"open": 2, "done": 0, "wait": 1, "dismiss": 0}
    heads = ["6dae70c8", "a4f82bc1", "8c21e0f4", "3b91a2d0"]
    for item, head in zip(d["hist"], heads):
        item["head"] = head
        item["branch"] = "main"
    d["hook_status"] = make_hook_status(lang)
    d["report"] = make_report_data(lang)
    d["handoff_text"] = JA_HANDOFF if ja else EN_HANDOFF
    d["handoff_prompt"] = (
        ".mrcodereview/out/handoff.md を読んで、「対応」に書かれた指摘を修正してください。「今回は見送り」には触れないでください。"
        if ja
        else 'Read .mrcodereview/out/handoff.md and fix the findings listed under "Fix". Do not touch "Not now".'
    )
    return d


def build_mock_script(lang):
    data = get_demo_data(lang)
    s = f"""
window.__DATA = {json.dumps(data, ensure_ascii=False)};
window.__TAURI_INTERNALS__ = {{
  transformCallback: () => 0,
  invoke: async (cmd, args) => {{
    const D = window.__DATA;
    switch (cmd) {{
      case 'app_name': return 'MrCodeReview';
      case 'list_providers': return D.providers;
      case 'list_agents': return [];
      case 'list_bases': return [
        {{value: 'HEAD', label: '{("コミット前の変更" if lang == "ja" else "Uncommitted changes")}', hint: '{("作業ツリーの変更" if lang == "ja" else "Changes in working tree")}'}},
        {{value: 'HEAD~1', label: '{("直前のコミット" if lang == "ja" else "Latest commit")}', hint: '{("直前のコミットと、未コミットの変更" if lang == "ja" else "Last commit and uncommitted")}'}}
      ];
      case 'list_recipes': return args && args.repo ? D.recipes : {{recipes: D.recipes.recipes.filter(r => r.kind !== 'tool'), warnings: []}};
      case 'preview_snapshot': return D.snap;
      case 'list_reviews': return D.hist;
      case 'get_review': return D.review;
      case 'get_agent_reports': return D.review.agent_reports;
      case 'hook_status': return D.hook_status;
      case 'get_usage':
      case 'usage_summary': return D.usage;
      case 'get_settings': return D.settings;
      case 'get_report':
      case 'report_preview': return D.report;
      case 'repos_load': return {{repos: [{{id:'a',path:'/Users/me/Git/shop-api'}},{{id:'b',path:'/Users/me/Git/blog-engine'}},{{id:'c',path:'/Users/me/Git/dotfiles'}}], limit: 3, warnings: []}};
      case 'repo_status': return (args.paths||[]).map(p => ({{path: p, state: 'ok', root: null}}));
      case 'repo_data': return (args.paths||[]).map((p, i) => ({{path: p, reviews: 3, findings: 9, triaged: 5, memos: 2, open: [24, 7, 13][i] ?? 0}}));
      case 'repo_branches': return {{'/Users/me/Git/shop-api': 'main', '/Users/me/Git/blog-engine': 'main', '/Users/me/Git/dotfiles': 'main'}};
      case 'repo_hooks': return {{'/Users/me/Git/shop-api': {{enabled: true, installed: true, blocked: null}}, '/Users/me/Git/blog-engine': {{enabled: false, installed: false, blocked: null}}, '/Users/me/Git/dotfiles': {{enabled: false, installed: false, blocked: null}}}};
      case 'byok_status': return {{supported:true,key_set:true,key_last4:'a1B2',key_error:null,model:'claude-sonnet-5-5',max_tokens:8192,config_error:null}};
      case 'build_handoff': return D.handoff_text;
      case 'write_handoff': return {{text: D.handoff_text, path: '/Users/me/Git/shop-api/.mrcodereview/out/handoff.md', rel: '.mrcodereview/out/handoff.md', count: 2, prompt: D.handoff_prompt}};
      case 'set_triage': {{
        window.__TRI = window.__TRI || D.review.triage.slice();
        window.__TRI[args.index] = args.status;
        return {{triage: window.__TRI.slice(), notes: D.review.finding_notes}};
      }}
      case 'set_memo':
      case 'set_done':
      case 'update_handling':
      case 'update_finding_memo':
      case 'toggle_finding_done': return {{triage: D.review.triage, notes: D.review.finding_notes}};
      case 'agent_log_consent': return false;
      case 'list_spec_files': return [];
      case 'data_dir_notice':
      case 'update_check':
      case 'set_menu_language':
      case 'find_repo_icon':
      case 'continue_info':
      case 'duration_stats': return null;
      default: return null;
    }}
  }},
}};
try {{
  localStorage.setItem('mrcr.repo', '/Users/me/Git/shop-api');
  localStorage.setItem('mrcr.base', 'HEAD');
  localStorage.setItem('mrcodereview.language', '{lang}');
}} catch (e) {{}}
"""
    return s


def free_port():
    with socket.socket() as k:
        k.bind(("127.0.0.1", 0))
        return k.getsockname()[1]


def render_plugin_terminal_html(lang):
    is_ja = lang == "ja"
    title = "Claude Code — MrCodeReview Plugin" if not is_ja else "Claude Code — MrCodeReview プラグイン"
    
    cmd_1 = "/mrcr -r bugs,security"
    cmd_1_desc = "未コミット差分をバグ・セキュリティの2観点でレビュー中..." if is_ja else "Reviewing uncommitted diffs for bugs & security..."
    findings_title = "レビュー完了: 2 件の指摘（直す: 2, 保留: 0）" if is_ja else "Review complete: 2 findings (Fix: 2, Wait: 0)"
    
    f1_head = "1. api/users.py:42 [High] ユーザー入力を SQL に直接つないでいる (根拠照合済)" if is_ja else "1. api/users.py:42 [High] Direct SQL string concatenation from user input (Verified)"
    f1_desc = "プレースホルダ ($1) を使用してパラメータ化クエリに修正してください。" if is_ja else "Use parameterized query with placeholder ($1) instead."
    
    f2_head = "2. config.js:3 [Medium] 秘密情報がハードコードされている (根拠照合済)" if is_ja else "2. config.js:3 [Medium] Hardcoded secret in source code (Verified)"
    f2_desc = "環境変数 process.env.API_SECRET から取得するように変更してください。" if is_ja else "Read from environment variable process.env.API_SECRET instead."
    
    cmd_2 = "/mrcr-handoff"
    cmd_2_desc = "MCR のローカル DB から未対応の指摘 2 件を取得しました。コードを自動修正します..." if is_ja else "Fetched 2 open findings from MCR database. Automatically fixing..."
    
    fix_status = "✓ api/users.py をパラメータ化クエリに修正しました\n✓ config.js を環境変数参照に変更しました\n✓ テストを実行しすべてパスしました\n✓ MCR データベースに対応完了（done）を報告しました" if is_ja else "✓ Fixed api/users.py to use parameterized query\n✓ Updated config.js to read from environment variable\n✓ Ran unit tests: all passed\n✓ Reported resolution (done) back to MCR database"

    return f"""<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<style>
  body {{
    margin: 0;
    padding: 30px;
    background: #0f141c;
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", Roboto, Menlo, monospace;
    display: flex;
    justify-content: center;
    align-items: center;
    min-height: calc(100vh - 60px);
    box-sizing: border-box;
  }}
  .window {{
    width: 1080px;
    background: #181e29;
    border-radius: 12px;
    box-shadow: 0 24px 64px rgba(0,0,0,0.6), 0 0 0 1px rgba(255,255,255,0.1);
    overflow: hidden;
  }}
  .titlebar {{
    background: #131720;
    padding: 12px 18px;
    display: flex;
    align-items: center;
    border-bottom: 1px solid rgba(255,255,255,0.06);
  }}
  .dots {{
    display: flex;
    gap: 8px;
  }}
  .dot {{
    width: 12px;
    height: 12px;
    border-radius: 50%;
  }}
  .dot.red {{ background: #ff5f56; }}
  .dot.yellow {{ background: #ffbd2e; }}
  .dot.green {{ background: #27c93f; }}
  .wtitle {{
    margin: 0 auto;
    font-size: 13px;
    color: #8b9bb4;
    font-weight: 500;
  }}
  .content {{
    padding: 24px 28px;
    font-size: 14px;
    line-height: 1.6;
    color: #e1e7f0;
  }}
  .prompt-line {{
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 16px;
    margin-bottom: 8px;
  }}
  .prompt-badge {{
    background: #3b82f6;
    color: #fff;
    padding: 2px 8px;
    border-radius: 4px;
    font-size: 12px;
    font-weight: 600;
  }}
  .cmd {{
    font-family: Menlo, Monaco, Consolas, monospace;
    font-size: 15px;
    font-weight: 600;
    color: #60a5fa;
  }}
  .box {{
    background: #111620;
    border: 1px solid rgba(255,255,255,0.08);
    border-radius: 8px;
    padding: 14px 18px;
    margin-bottom: 16px;
    font-size: 13.5px;
  }}
  .finding-title {{
    font-weight: 600;
    color: #fbbf24;
    margin-bottom: 4px;
  }}
  .finding-desc {{
    color: #94a3b8;
    margin-bottom: 10px;
  }}
  .success-box {{
    background: rgba(34, 197, 94, 0.08);
    border: 1px solid rgba(34, 197, 94, 0.25);
    border-radius: 8px;
    padding: 14px 18px;
    color: #4ade80;
    white-space: pre-line;
    font-family: Menlo, Monaco, monospace;
    font-size: 13px;
    line-height: 1.7;
  }}
  .subtle {{
    color: #64748b;
    font-size: 13px;
    margin-bottom: 6px;
  }}
</style>
</head>
<body>
<div class="window">
  <div class="titlebar">
    <div class="dots">
      <div class="dot red"></div>
      <div class="dot yellow"></div>
      <div class="dot green"></div>
    </div>
    <div class="wtitle">{title}</div>
  </div>
  <div class="content">
    <div class="prompt-line">
      <span class="prompt-badge">Slash Command</span>
      <span class="cmd">{cmd_1}</span>
    </div>
    <div class="subtle">{cmd_1_desc}</div>
    <div class="box">
      <div style="font-weight:600; color:#38bdf8; margin-bottom:10px;">{findings_title}</div>
      <div class="finding-title">{f1_head}</div>
      <div class="finding-desc">{f1_desc}</div>
      <div class="finding-title">{f2_head}</div>
      <div class="finding-desc">{f2_desc}</div>
    </div>

    <div class="prompt-line">
      <span class="prompt-badge">Slash Command</span>
      <span class="cmd">{cmd_2}</span>
    </div>
    <div class="subtle">{cmd_2_desc}</div>
    <div class="success-box">{fix_status}</div>
  </div>
</div>
</body>
</html>"""


def capture(lang, port):
    print(f"\n==================== Capturing for {lang.upper()} ====================")
    mock = build_mock_script(lang)
    is_ja = lang == "ja"

    out_art = ROOT / "art"
    out_media = MRKTOOLS / "public/assets/mrcodereview/media"
    out_shots = MRKTOOLS / f"local/hero-shots/mrcodereview/{lang}"
    out_art.mkdir(parents=True, exist_ok=True)
    out_media.mkdir(parents=True, exist_ok=True)
    out_shots.mkdir(parents=True, exist_ok=True)

    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=EXE)

        # -------------------------------------------------------------
        # 1. runlog-feed: 履歴・ログ画面（フック実行 + レビュー履歴のインライン展開）
        # -------------------------------------------------------------
        print(f"[{lang}] 1. runlog-feed (history timeline + inline expansion)...")
        ctx = browser.new_context(
            viewport={"width": 1200, "height": 750},
            locale="ja-JP" if is_ja else "en-US",
            color_scheme="light",
            device_scale_factor=2,
        )
        page = ctx.new_page()
        page.add_init_script(mock)
        page.goto(f"http://127.0.0.1:{port}/")
        page.wait_for_selector(".topbar", timeout=15000)
        page.wait_for_timeout(400)

        page.locator('button[data-page="history"]').click()
        page.wait_for_selector("section.history-section .history > li", timeout=10000)
        page.wait_for_timeout(300)

        # 履歴一覧の先頭レビュー行を押してインライン展開（.hdetail）を開く
        page.locator("section.history-section .history > li").first.click()
        page.wait_for_selector(".hdetail .result-compact", timeout=10000)
        page.wait_for_timeout(400)

        path_lp_feed = out_media / ("feature-runlog.png" if is_ja else "feature-runlog-en.png")
        page.screenshot(path=str(path_lp_feed))
        print(f"  -> Saved LP runlog: {path_lp_feed}")

        page.set_viewport_size({"width": 1440, "height": 1050})
        page.wait_for_timeout(350)
        path_art_feed = out_art / ("runlog-feed.png" if is_ja else "runlog-feed-en.png")
        page.screenshot(path=str(path_art_feed))
        print(f"  -> Saved README runlog: {path_art_feed}")

        # -------------------------------------------------------------
        # 2. hero: レビュー結果ページ（KPI 帯・指摘テーブル・前回からの変化）
        # -------------------------------------------------------------
        print(f"[{lang}] 2. hero (review result page)...")
        page.set_viewport_size({"width": 1200, "height": 750})
        page.wait_for_timeout(200)
        page.locator(".hdetail .open-page-btn").click()
        page.wait_for_selector(".ftable", timeout=10000)
        page.wait_for_timeout(500)

        path_lp_hero = out_media / ("hero-v2.png" if is_ja else "hero-v2-en.png")
        page.screenshot(path=str(path_lp_hero))
        print(f"  -> Saved LP hero: {path_lp_hero}")

        path_shots_hero = out_shots / "hero.png"
        page.screenshot(path=str(path_shots_hero))
        print(f"  -> Saved hero-shots: {path_shots_hero}")

        page.set_viewport_size({"width": 1440, "height": 1050})
        page.wait_for_timeout(350)
        path_art_hero = out_art / ("hero.png" if is_ja else "hero-en.png")
        page.screenshot(path=str(path_art_hero))
        print(f"  -> Saved README hero: {path_art_hero}")

        # -------------------------------------------------------------
        # 3. feature-evidence: 指摘の展開（根拠あり引用 & 根拠不一致）
        # -------------------------------------------------------------
        print(f"[{lang}] 3. feature-evidence (findings with verified & mismatch quote checks)...")
        page.set_viewport_size({"width": 1200, "height": 750})
        page.wait_for_timeout(250)
        rows = page.locator(".ftable .frow:not(.frow-head)")
        # #3（根拠不一致）を展開して根拠照合と引用不一致を見せる
        if rows.count() >= 3:
            rows.nth(2).click()
            page.wait_for_timeout(350)
        page.evaluate("""() => {
            const tbl = document.querySelector('.ftable');
            const detail = document.querySelector('.detail') || document.scrollingElement;
            const bc = document.querySelector('.page-head, .crumb');
            if (tbl && detail) {
                const bcBottom = bc ? bc.getBoundingClientRect().bottom : 104;
                const delta = tbl.getBoundingClientRect().top - bcBottom - 14;
                detail.scrollTop += delta;
                window.scrollBy(0, delta);
            }
        }""")
        page.wait_for_timeout(250)
        path_lp_evidence = out_media / ("feature-evidence.png" if is_ja else "feature-evidence-en.png")
        page.screenshot(path=str(path_lp_evidence))
        print(f"  -> Saved LP evidence: {path_lp_evidence}")

        # -------------------------------------------------------------
        # 4. feature-handoff: エージェント引き渡しパネル
        # -------------------------------------------------------------
        print(f"[{lang}] 4. feature-handoff (agent handoff panel)...")
        # 展開していた指摘を閉じてから引き渡しパネルを見やすく表示
        if rows.count() >= 3:
            rows.nth(2).click()
            page.wait_for_timeout(250)
        send_all_btn = page.locator(".handoffall button.run.copy")
        if send_all_btn.count() > 0:
            send_all_btn.first.click()
            page.wait_for_selector(".handoffall .confirm.done", timeout=5000)
            page.wait_for_timeout(300)
        handoff_toggle = page.locator(".handoffprev > summary")
        if handoff_toggle.count() > 0:
            handoff_toggle.first.click()
            page.wait_for_timeout(300)
        page.evaluate("""() => {
            const h = document.querySelector('.handoffall');
            const detail = document.querySelector('.detail') || document.scrollingElement;
            const bc = document.querySelector('.page-head, .crumb');
            if (h && detail) {
                const bcBottom = bc ? bc.getBoundingClientRect().bottom : 104;
                const delta = h.getBoundingClientRect().top - bcBottom - 14;
                detail.scrollTop += delta;
                window.scrollBy(0, delta);
            }
        }""")
        page.wait_for_timeout(250)
        path_lp_handoff = out_media / ("feature-handoff.png" if is_ja else "feature-handoff-en.png")
        page.screenshot(path=str(path_lp_handoff))
        print(f"  -> Saved LP handoff: {path_lp_handoff}")

        # -------------------------------------------------------------
        # 5. feature-report: レポート画面
        # -------------------------------------------------------------
        print(f"[{lang}] 5. feature-report (report screen)...")
        page.evaluate("window.scrollTo(0, 0); document.querySelector('.detail')?.scrollTo(0, 0);")
        page.wait_for_timeout(150)
        page.locator(".report-this-btn").first.click()
        page.wait_for_selector(".rpreview .report", timeout=10000)
        page.wait_for_timeout(400)
        path_lp_report = out_media / ("feature-report.png" if is_ja else "feature-report-en.png")
        page.screenshot(path=str(path_lp_report))
        print(f"  -> Saved LP report: {path_lp_report}")

        ctx.close()

        # -------------------------------------------------------------
        # 6. feature-sent: 新規レビュー画面 送る内容（Diff to send）展開
        # -------------------------------------------------------------
        print(f"[{lang}] 6. feature-sent (diff to send panel expanded)...")
        ctx = browser.new_context(
            viewport={"width": 1200, "height": 750},
            locale="ja-JP" if is_ja else "en-US",
            color_scheme="light",
            device_scale_factor=2,
        )
        page = ctx.new_page()
        page.add_init_script(mock)
        page.goto(f"http://127.0.0.1:{port}/")
        page.wait_for_selector(".topbar", timeout=15000)
        page.wait_for_selector("details.sendbox > summary", timeout=10000)
        page.wait_for_timeout(400)

        # 送る内容（details.sendbox > summary）だけを正確に展開
        page.locator("details.sendbox > summary").first.click()
        page.wait_for_selector("details.sendbox[open] .files", timeout=5000)
        page.wait_for_timeout(350)

        path_lp_sent = out_media / ("feature-sent.png" if is_ja else "feature-sent-en.png")
        page.screenshot(path=str(path_lp_sent))
        print(f"  -> Saved LP sent: {path_lp_sent}")
        ctx.close()

        # -------------------------------------------------------------
        # 7. feature-plugin: Claude Code / Antigravity プラグインのターミナル画面
        # -------------------------------------------------------------
        print(f"[{lang}] 7. feature-plugin (plugin slash command terminal)...")
        ctx = browser.new_context(
            viewport={"width": 1200, "height": 750},
            color_scheme="dark",
            device_scale_factor=2,
        )
        page = ctx.new_page()
        terminal_html = render_plugin_terminal_html(lang)
        page.set_content(terminal_html)
        page.wait_for_timeout(400)

        path_lp_plugin = out_media / ("feature-plugin.png" if is_ja else "feature-plugin-en.png")
        page.screenshot(path=str(path_lp_plugin))
        print(f"  -> Saved LP plugin: {path_lp_plugin}")
        ctx.close()

        browser.close()


def main():
    port = free_port()
    print(f"Starting Vite on port {port}...")
    vite = subprocess.Popen(
        ["npx", "vite", "--port", str(port), "--strictPort", "--host", "127.0.0.1"],
        cwd=APP,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        for _ in range(120):
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=2).read()
                break
            except Exception:
                time.sleep(0.5)
        else:
            sys.exit("Vite が起動しませんでした")
        print("Vite started successfully.")

        capture("ja", port)
        capture("en", port)
        print("\nAll screenshots generated successfully!")
    finally:
        vite.terminate()


if __name__ == "__main__":
    main()
