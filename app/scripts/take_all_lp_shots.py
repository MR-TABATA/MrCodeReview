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


def get_demo_data(lang):
    d = copy.deepcopy(lp.make_demo_data())
    ja = lang == "ja"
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
    d["hook_status"] = make_hook_status(lang)
    return d


def build_mock_script(lang):
    data = get_demo_data(lang)
    handoff_escaped = lp.HANDOFF.replace("'", "\\'")
    s = f"""
window.__DATA = {json.dumps(data, ensure_ascii=False)};
window.__TAURI_INTERNALS__ = {{
  transformCallback: () => 0,
  invoke: async (cmd, args) => {{
    const D = window.__DATA;
    switch (cmd) {{
      case 'list_providers': return D.providers;
      case 'list_bases': return [
        {{value: 'HEAD', label: '{("コミット前の変更" if lang == "ja" else "Uncommitted changes")}', hint: '{("作業ツリーの変更" if lang == "ja" else "Changes in working tree")}'}},
        {{value: 'HEAD~1', label: '{("直前のコミット" if lang == "ja" else "Latest commit")}', hint: '{("直前のコミットと、未コミットの変更" if lang == "ja" else "Last commit and uncommitted")}'}}
      ];
      case 'list_recipes': return args && args.repo ? D.recipes : {{recipes: D.recipes.recipes.filter(r => r.kind !== 'tool'), warnings: []}};
      case 'preview_snapshot': return D.snap;
      case 'list_reviews': return D.hist;
      case 'get_review': return D.review;
      case 'hook_status': return D.hook_status;
      case 'get_usage': return D.usage;
      case 'get_settings': return D.settings;
      case 'get_report': return D.report;
      case 'repos_load': return {{repos: [{{id:'a',path:'/Users/me/Git/shop-api'}},{{id:'b',path:'/Users/me/Git/blog-engine'}},{{id:'c',path:'/Users/me/Git/dotfiles'}}], limit: 3, warnings: []}};
      case 'repo_status': return (args.paths||[]).map(p => ({{path: p, state: 'ok', root: null}}));
      case 'repo_data': return (args.paths||[]).map((p, i) => ({{path: p, reviews: 3, findings: 9, triaged: 5, memos: 2, open: [24, 7, 13][i] ?? 0}}));
      case 'byok_status': return {{supported:true,key_set:true,key_last4:'a1B2',key_error:null,model:'claude-sonnet-5-5',max_tokens:8192,config_error:null}};
      case 'build_handoff': return '{handoff_escaped}';
      case 'write_handoff': return {{text: '{handoff_escaped}', path: '/Users/me/Git/shop-api/.mrcodereview/out/handoff.md', rel: '.mrcodereview/out/handoff.md', count: 2, prompt: 'Read .mrcodereview/out/handoff.md and fix the findings listed under "Fix". Do not touch "Not now".'}};
      case 'set_triage': {{
        window.__TRI = window.__TRI || D.review.triage.slice();
        window.__TRI[args.index] = args.status;
        return {{triage: window.__TRI.slice(), notes: D.review.finding_notes}};
      }}
      case 'update_handling': return {{triage: D.review.triage, notes: D.review.finding_notes}};
      case 'update_finding_memo': return {{triage: D.review.triage, notes: D.review.finding_notes}};
      case 'toggle_finding_done': return {{triage: D.review.triage, notes: D.review.finding_notes}};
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
        # 1. runlog-feed: 初期画面 実行ログタイムライン ＆ 2階層インライン展開
        # -------------------------------------------------------------
        print(f"[{lang}] 1. runlog-feed (initial screen + inline expansion)...")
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
        page.wait_for_timeout(800)

        card_btn = page.locator(".runlog-card .primary").first
        if card_btn.count() > 0:
            card_btn.click()
            page.wait_for_timeout(600)

        path_lp_feed = out_media / ("feature-runlog.png" if is_ja else "feature-runlog-en.png")
        page.screenshot(path=str(path_lp_feed))
        print(f"  -> Saved LP runlog: {path_lp_feed}")

        page.set_viewport_size({"width": 1440, "height": 1100})
        page.wait_for_timeout(400)
        path_art_feed = out_art / ("runlog-feed.png" if is_ja else "runlog-feed-en.png")
        page.screenshot(path=str(path_art_feed))
        print(f"  -> Saved README runlog: {path_art_feed}")
        ctx.close()

        # -------------------------------------------------------------
        # 2. hero: レビュー詳細画面（指摘カード・差分・つなぎ帯・仕分け）
        # -------------------------------------------------------------
        print(f"[{lang}] 2. hero (review detail screen)...")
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
        page.wait_for_timeout(600)

        hist_tab = page.locator('button[data-page="history"]')
        if hist_tab.count() > 0:
            hist_tab.click()
            page.wait_for_timeout(600)

        hist_item = page.locator(".history li").first
        if hist_item.count() > 0:
            hist_item.click()
            page.wait_for_timeout(600)

        open_page_btn = page.locator(".open-page-btn")
        if open_page_btn.count() > 0:
            open_page_btn.click()
            page.wait_for_timeout(600)

        path_lp_hero = out_media / ("hero-v2.png" if is_ja else "hero-v2-en.png")
        page.screenshot(path=str(path_lp_hero))
        print(f"  -> Saved LP hero: {path_lp_hero}")

        path_shots_hero = out_shots / "hero.png"
        page.screenshot(path=str(path_shots_hero))
        print(f"  -> Saved hero-shots: {path_shots_hero}")

        page.set_viewport_size({"width": 1440, "height": 1100})
        page.wait_for_timeout(400)
        path_art_hero = out_art / ("hero.png" if is_ja else "hero-en.png")
        page.screenshot(path=str(path_art_hero))
        print(f"  -> Saved README hero: {path_art_hero}")

        # -------------------------------------------------------------
        # 3. feature-evidence: 指摘カード一覧と根拠照合
        # -------------------------------------------------------------
        print(f"[{lang}] 3. feature-evidence (findings with quote checks)...")
        page.set_viewport_size({"width": 1200, "height": 750})
        page.wait_for_timeout(400)
        path_lp_evidence = out_media / ("feature-evidence.png" if is_ja else "feature-evidence-en.png")
        page.screenshot(path=str(path_lp_evidence))
        print(f"  -> Saved LP evidence: {path_lp_evidence}")

        # -------------------------------------------------------------
        # 4. feature-handoff: エージェント引き渡しパネル
        # -------------------------------------------------------------
        print(f"[{lang}] 4. feature-handoff (agent handoff panel)...")
        handoff_toggle = page.locator("summary:has-text('まとめて渡す内容を見る'), summary:has-text('See all that will be handed over')")
        if handoff_toggle.count() > 0:
            handoff_toggle.first.click()
            page.wait_for_timeout(400)
            page.evaluate("document.querySelector('.detail')?.scrollTo(0, 99999)")
        path_lp_handoff = out_media / ("feature-handoff.png" if is_ja else "feature-handoff-en.png")
        page.screenshot(path=str(path_lp_handoff))
        print(f"  -> Saved LP handoff: {path_lp_handoff}")

        # -------------------------------------------------------------
        # 5. feature-report: レポート画面
        # -------------------------------------------------------------
        print(f"[{lang}] 5. feature-report (report screen)...")
        report_btn = page.locator(".report-this-btn, button:has-text('レポート'), button:has-text('Report')").first
        if report_btn.count() > 0:
            report_btn.click()
            page.wait_for_timeout(600)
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
        page.wait_for_timeout(600)

        # 送る内容（details.sendbox summary）を展開
        send_summary = page.locator(".sendbox summary, details summary:has-text('送る'), details summary:has-text('Diff')").first
        if send_summary.count() > 0:
            send_summary.click()
            page.wait_for_timeout(500)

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
