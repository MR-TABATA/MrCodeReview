<p align="center"><img src="art/icon.png" alt="MrCodeReview" width="128"></p>

# MrCodeReview

**AI is a black box. So don't just hand it over.**  
Check what gets sent, choose the angles, and check for bugs and regressions before you commit.

An open-source AI code review tool that inspects your uncommitted git changes aspect-by-aspect (bugs, errors, security, performance, tests, consistency, type invariants, comment accuracy, readability & duplication, refactoring suggestions, against a spec or your repository conventions ×2, Terraform ×5, documents ×5) and verifies citation accuracy to detect hallucinations.

Provides both a visual **Mac app (GUI)** and a command-line **CLI tool (`mrcr`)**, 100% free with no feature restrictions.

[日本語](README.ja.md)

<p align="center">
  <img src="art/hero-en.png" alt="MrCodeReview Mac App Screenshot" width="900">
</p>

---

## Features

### Core Experience (GUI & CLI): Review before you commit.
- **Direct BYOK (Bring Your Own Key)**: Direct communication with the Anthropic API using your local environment variables or macOS Keychain. No middleman relay servers: your diff is sent directly from your machine to the Anthropic API (it is not an offline tool).
- **Isolated Aspect Reviews**: Instead of generic code reviews, each aspect is executed independently for maximum focus and depth, then bundled into a single report.
- **Hallucination Detection**: Strictly verifies that each quoted line really appears in the body of the actual git diff (header lines such as file names do not count), automatically labeling it `Evidence found` or `⚠️ Evidence mismatch` in the app, and `Verified` or `⚠️ Unverified evidence` in CLI reports. This catches invented citations, not wrong reasoning.
- **Review History Timeline & Inline Inspection**: Review results appear in the initial screen's timeline grouped by date, and can be expanded inline without page navigation to inspect and triage findings directly.
- **Pure Rust & Tauri v2**: Ultra-lightweight and fast. Native Apple Silicon support (Developer ID signed & Apple notarized).

### Dedicated CLI (`mrcr`) Capabilities for Automation
- **Claude Code & Antigravity Plugins**: Official plugins allow you to run reviews (`/mrcr`) and automatically fix findings with database reports (`/mrcr-handoff`) directly from chat interfaces.
- **Git Hook (Background Review after Commit)**: Run `mrcr hook enable` to automatically review only the commit you just made in the background without blocking commits.
- **Add Unlimited Custom Angles with Markdown**: Place Markdown files in `.mrcodereview/recipes/` to add unlimited custom review angles for terminal and CI/CD runs.
- **Fail CI / pre-push by severity (`--fail-on`)**: `mrcr review --fail-on high` exits with code 1 only when a verified finding at or above the threshold (`high` / `medium` / `low`) exists, so low-severity noise does not break your pipeline. Every verified finding counts, whether its quote is on an added line or on a removed/context line. MrCodeReview has no feature that blocks commits: the built-in Git hook runs after the commit, and `--fail-on` only sets the exit code. Whether anything stops on it is up to your own hook or CI.
- **Two-way MCP Server**: Run `mrcr mcp setup` to connect coding agents directly to the local database.

<p align="center">
  <img src="art/runlog-feed-en.png" alt="MrCodeReview Run Log Timeline & Inline Expansion on Initial Screen" width="900">
</p>

---

## Installation

### 1. Mac App (GUI)

Download the DMG from the official site or GitHub Releases:

- **[Download from Official Site (mrktools.app)](https://mrktools.app/en/mrcodereview/download/)**
- **[Download from GitHub Releases](https://github.com/MR-TABATA/MrCodeReview/releases)**

> **Requirements**: macOS 13.0 or later (tested on Apple Silicon only)

### 2. CLI Tool (`mrcr`)

#### Homebrew (macOS)

```bash
brew install mr-tabata/tap/mrcr
```

#### npx (macOS, no install)

Needs Node.js 18 or later. Pin the version: without one, `npx` runs the latest code on every start.

```bash
npx @mr-tabata/mrcr@2.10.1 --help
```

macOS only for now. The binary is universal (Apple Silicon and Intel); it has been tested on Apple Silicon only.

#### Build with Cargo

```bash
git clone https://github.com/MR-TABATA/MrCodeReview.git
cd MrCodeReview
cargo install --path crates/mrcr
```

---

## Usage

### 1. Configure API Key

No relay servers. Your machine communicates directly with the LLM API:

- **Mac App**: Open Settings (⌘,) from the top right and enter your Anthropic API key (safely stored in macOS Keychain).
- **CLI**: Export via environment variable:
  ```bash
  export ANTHROPIC_API_KEY="sk-ant-..."
  ```

---

### 2. Mac App Workflow

1. Launch the app and add your Git repository from the left sidebar.
2. Select review angles (e.g., `Latent Bugs`, `Security`) from the top bar and click **"Run Review"**.
3. Triage the findings into **Fix**, **Wait**, or **Dismiss**.
4. Click **"Send to CLI"** to generate the agent hand-off prompt and Markdown file.

---

### 3. CLI (`mrcr`) Commands

```bash
# Review uncommitted changes for latent bugs (default)
mrcr review

# Run multiple angles (comma-separated)
mrcr review -r bugs,security

# Run all angles (built-in + custom recipes in .mrcodereview/recipes/, except recipes marked <!-- opt-in -->)
mrcr review --all

# Output to stdout
mrcr review -r bugs --stdout

# Output in JSON format (for CI/CD or scripts)
mrcr review -r bugs -f json --stdout

# Exit code by severity (for CI / pre-push): 1 only if a verified finding at or above the threshold exists
# (high | medium | low). Without --fail-on, any finding makes the exit code 1. Errors are always 2.
mrcr review -r bugs --fail-on high

# Specify comparison base (e.g. changes since HEAD~1)
mrcr review -b HEAD~1

# Review only the last commit (HEAD~1..HEAD), or one given commit (uncommitted changes are not included)
mrcr review --commit
mrcr review --commit <hash>

# Directly review a specification or design document (.md / .txt) without relying on git diffs
mrcr review docs/spec.md
mrcr review docs/spec.md -r doc-core,doc-claims

# Cross-check against design documents kept outside the repository: register the folder in the Mac app
# (Settings → Repositories, up to 3 folders), then pass absolute paths. Only files inside a registered folder are read
mrcr review --ext-spec /Users/me/docs/design.md --ext-spec "/Users/me/docs/design.md:##Auth"

# List available review angles
mrcr recipes

# Show the body of an angle (for a repository recipe with a built-in id: the override that is actually used)
mrcr recipes show errors

# Check the recipe files in .mrcodereview/recipes/ (no LLM is called)
mrcr recipes check
mrcr recipes check my-angle --strict
```

---

### 4. Automatic Review After Each Commit (Git Hook)

Turn it on in the Mac app (**Settings → Git Hook**, with the repository selected) or from the CLI:

```bash
mrcr hook enable -r bugs,errors   # install the hook and turn it ON (recipes are saved)
mrcr hook status                  # ON/OFF, recipes, which mrcr the hook calls, last run
mrcr hook log                     # recent runs: commit, per-recipe findings and time (-n N, --json)
mrcr hook disable                 # remove the hook (recipe settings are kept)
```

- **What it does**: after each `git commit` in that repository, a `post-commit` hook reviews **only that commit** (`mrcr review --commit <hash>`) in the background, one recipe at a time. If one recipe fails, the others still run. Results go into the normal review history, so you can triage them in the Mac app. **Commits made in the middle of a `git rebase` are not reviewed** (the skip is recorded in the run log; a hook installed by an earlier version picks this up after you disable and enable it again). The hook **never blocks** the commit. To stop on severity, run `mrcr review --fail-on high` from your own `pre-push` hook or CI.
- **Existing hooks are kept**: only a clearly marked block is added to (or removed from) `.git/hooks/post-commit`. Repositories whose `core.hooksPath` points outside `.git` (e.g. husky) are refused instead of being modified.
- **Recipes that need a spec document** (such as `spec`) require a spec file: one inside the repository (`.md` / `.txt`, relative path), or one inside a **design folder outside the repository** that you registered in the Mac app (absolute path; up to 3 folders, shared by all repositories). Set it in the Git Hook tab or with `mrcr hook enable -r spec --spec docs/spec.md` / `mrcr hook enable -r spec --ext-spec /Users/me/docs/design.md`. Together they are limited to 5 files. Note: once a hook that uses an external design document is saved, older versions of `mrcr` cannot read the hook settings file (`hooks.json`) at all.
- **Settings are stored in the app data directory** (`hooks.json`, and the run log `hooks.log`), not in the repository, so a cloned repository can never change what runs on your commits.

**Requirements and limits**

- The `mrcr` CLI must be installed (Homebrew, or `npm i -g @mr-tabata/mrcr`). A copy started with `npx` lives in a temporary cache and cannot be used by the hook.
- The hook runs the CLI, which reads the **`ANTHROPIC_API_KEY` environment variable**. A key saved in the Mac app (Keychain) is not visible to it. If the key is missing, the run is recorded as a failure in the run log (the commit is not affected).
- **Every commit calls the LLM API once per selected recipe** (pay-as-you-go). Select only the recipes you need.
- macOS only. `git commit --amend` reviews the rewritten commit again. Commits made in the middle of a `git rebase` are not reviewed.

---

## CLI Output Example

Example of reviewing a deliberately vulnerable Terraform file (hardcoded DB password, port 5432 open to `0.0.0.0/0`, deletion protection disabled):

```bash
mrcr review -r tf-security,tf-replace -l en
```

![mrcr review output example](art/review-demo.png)

Each finding cites the exact line in the diff, verified against actual changes (CLI report: `Verified` vs `Unverified evidence`; the app shows `Evidence found` vs `Evidence mismatch`).

What the check does and does not do:

- **Verified means the quote is in the diff body**: an added, removed, or unchanged (context) line. Diff header lines (file names, `diff --git`, `@@`) do not count. It does not check whether the finding's reasoning is right.
- **Where the quote is**: when a quote is only on removed or context lines, the CLI report adds a note: `Verified (quote is on a removed or context line, not an added line)`. A change that *removes* a check is naturally quoted on the removed line, so such findings still count as verified, including for `--fail-on`. If any line of a multi-line quote is on an added line, it counts as an added-line match. The same distinction is saved as `evidence_scope` (`added` / `removed_or_context`) in review records and in `--format json`; older records do not have it.
- **Line numbers** come from where the quote is found in the diff, not from the model's own count (models miscount lines). A quote that exists only on a removed line, or is not found, gets no line number. If the same text is on several added lines, the one nearest to the model's guess is used.
- The Mac app does not show the added/removed distinction yet; it shows `Evidence found` for both.

---

## Review Angles (Recipes) Catalog

Each recipe focuses on **one specific concern**. Select with `-r <id>` or run all with `--all`.

### Code (10 angles)

| ID | Focus |
|---|---|
| `bugs` | Code that works now but breaks on specific input: off-by-one, null / empty handling, units/signs, condition bugs, state update omissions, async races, unclosed resources, timezone/encoding issues |
| `errors` | Swallowed or untraceable failures: empty `catch`, fallback values on error, unchecked return codes, lost root causes, `unwrap`, missing retry limits |
| `security` | Injections (SQL, command, path, XSS, code, LDAP, mail header), missing auth/authz, hardcoded secrets, unvalidated input (SSRF, deserialization, XXE/XEE), crypto misuse, disabled TLS verification, resource exhaustion from unbounded input (DoS) |
| `performance` | Code that degrades under scale: algorithmic complexity, N+1 / loop I/O, serial async, redundant copies, memory growth, UI thread blocking |
| `tests` | Untested behavioral changes: missing branch/failure tests, stale assertions, flaky tests depending on time/sleep, fixes without regression tests |
| `consistency` | Inconsistencies with untouched code: stale callers of modified signatures, renamed symbols with leftover references. Inspects related code outside diff |
| `types` | Type designs that let broken values or invalid states be created: contradictory states, unchecked invariants, leaking internals, easily swapped same-typed values |
| `comments` | Comments that disagree with the code: stale descriptions, promises the code does not keep ("never fails", "thread-safe"), resolved TODOs |
| `simplify` | Duplication and hard-to-read code that invites misreadings or missed fixes. Style and "could be shorter" are not reported |
| `refactor` | **Not in `--all`; runs only with `-r refactor`.** Behavior-preserving rewrites that make the code easier to read and change, each with how to do it: merging duplication, splitting a function that has two jobs, early returns, using an existing function, loop rewrites. It also flags names that disagree with what the code does (`medium`) and names that invite mixing up values, such as a missing unit (`low`), with a replacement name. Every other suggestion is `low`. Also uses related code outside the diff. It may suggest more than you want to change |

### Targeted security (5 angles, not in `--all`)

Each covers a limited kind of application, so it runs **only when you pick it with `-r <id>`** (the `<!-- opt-in -->` marker in its body; `mrcr recipes` marks them "not in --all"). Common issues stay with `security`; these look only at what is specific to the target.

| ID | Focus |
|---|---|
| `security-web` | Attacks specific to web apps: clickjacking, CSRF, session fixation and hijacking, open redirect, IDOR, CORS and security headers |
| `security-desktop` | Attacks specific to desktop apps (mainly webview-based): webview-to-OS paths, IPC and permission scope, auto-update signatures, local files and sockets, custom URL schemes |
| `security-llm` | Attacks specific to LLM apps: prompt injection, unchecked use of LLM output, broad tool permissions, system prompt leakage, billing exhaustion |
| `security-oauth` | Holes in OAuth 2.0 / OIDC implementations: authorization code interception and injection (PKCE, redirect URIs), `state` and `nonce`, `id_token` validation, token handling |
| `security-auth` | Attacks on password authentication: user enumeration, brute force, dictionary and password-list attacks, joe accounts, CAPTCHA bypass |

You can use the same marker in your own recipes (see "Writing a good recipe" below).

### Against a reference document (2 angles)

These check the diff against a document you provide. They report only what that document says, and every finding quotes both the diff line and the document line (`spec_quote`).

| ID | Focus |
|---|---|
| `spec` | Contradictions between the diff and a spec / design document you pass with `--spec` (see the Git Hook notes above) |
| `conventions` | Contradictions between the diff and the repository's own conventions: `CLAUDE.md` / `AGENTS.md` at the repository root. Sent in full only when you pick it; needs your confirmation once (`mrcr trust`); not part of `--all` or the app's first-launch selection |

### Terraform / HCL (5 angles)

| ID | Focus |
|---|---|
| `tf-state` | Resource address to state mapping: `count`/`for_each` conversions, key renames without `moved`, faulty `import`/`removed` |
| `tf-replace` | Unintended recreation / data loss: attributes forcing recreation, misused `lifecycle`, apply-order downtime, deleting stateful resources |
| `tf-repro` | Environmental / temporal instability: loose version constraints, lockfile drift, major bumps, `timestamp()` calls |
| `tf-security` | Overly permissive IAM, open access (`0.0.0.0/0`, public buckets), disabled encryption/logging, unmasked secrets |
| `tf-refs` | Cross-file/cross-environment variable, output, and module link validity |

### Documents (5 angles)

Automatically evaluated when `.md`, `.mdx`, `.txt`, or `.rst` files are in the diff.

| ID | Focus |
|---|---|
| `doc-core` | Core purpose, tangible impact, consideration of alternatives, and necessity check ("is this truly needed?") |
| `doc-claims` | Unsubstantiated numbers, claims, or absolutes ("always", "none", "unrelated") |
| `doc-reality` (Experimental) | Unverified factual assertions regarding external commands, package names, versions, pricing, or limits |
| `doc-steps` | Gaps preventing reader action: missing preconditions, unmade decisions treated as final, missing rationale |
| `builder-check` | Open questions a planner still needs answered (scope, order, done-criteria), most important first. Run it explicitly with `-r builder-check`; it is not in the default set when you pass a file directly |

### Customization

Add custom recipes by creating Markdown files in `.mrcodereview/recipes/<id>.md`:

- **Same ID**: Overrides built-in recipe.
- **New ID**: Adds a custom review angle.

Built-in prompt templates can be inspected in [`recipes/`](recipes) (Japanese) and [`recipes/en/`](recipes/en) (English).

#### Writing a good recipe

You can have an AI (such as Claude Code) write a recipe, or write it yourself. The built-in recipes are the model.

- **id (file name)**: ASCII letters, digits, `-` and `_` only, up to 40 characters, lowercase. Non-ASCII characters and spaces cannot be used by the Git hook.
- **The first `# heading`** becomes the recipe's name.
- **To keep a recipe out of `--all`** (for example a recipe for one environment or framework), write `<!-- opt-in -->` in its body. It then runs only when you name it with `-r <id>`. The marker is not sent to the LLM. `mrcr recipes` marks such recipes as "not in --all". A misspelled marker is ignored, so `mrcr recipes check` warns about it.
- **Order**: role (one aim only: "a reviewer who focuses only on X") → what to look for (concrete bullets) → rules (only the diff and its surroundings, no speculation, what this recipe does not cover, no style comments) → **severity criteria** (`high` / `medium` / `low`, in terms of this recipe).
- **Severity criteria are required.** Without them, severities vary and so does the `--fail-on` decision.
- **Do not write the JSON output format or the quoting rule.** MCR appends them to the end of the recipe automatically.
- After writing, check it with `mrcr recipes check` (see below).
- The Claude Code plugin includes a guide for having an AI write recipes (the `mrcr-recipes` skill).

#### Checking recipes (`mrcr recipes check`)

```bash
mrcr recipes check             # all repository recipes (built-in ones are not checked)
mrcr recipes check my-angle    # one recipe
mrcr recipes check --strict    # warnings also make the exit code 1
mrcr recipes check --json      # machine-readable result
mrcr recipes show my-angle     # the body that is actually used
```

No LLM is called and no API key is needed. Recipe files are never modified.

- **Errors** (exit code 1): the id cannot be used by the Git hook (not ASCII letters, digits, `-`, `_`, or over 40 characters), the body is empty, or the file cannot be read.
- **Warnings**: no severity criteria (`high` / `medium` / `low`), a misspelled marker (for example `<!--spec-->`, which is ignored), no `# title`, or an override of a built-in recipe.
- **Exit codes**: 0 = no problems (or warnings only), 1 = errors (or warnings with `--strict`), 2 = the check could not run (repository not found, unknown id, or a built-in id).
- **`--ai`** also asks an LLM to look for typos, contradictions and instructions that cannot be carried out. **It calls an external LLM API and costs money** (an API key is required, and the text of the recipe file is sent). Without `--ai`, no LLM is called. The findings are counted as warnings, and findings whose quoted line is not in the file are dropped. In our small test (9 deliberate faults, 3 runs each, `claude-sonnet-5-5`), all faults were found, plus one extra finding (a wording inconsistency that really was in the test text); the faults were obvious ones, so subtle problems are not covered. Treat it as an aid, not a guarantee.
- In the Mac app, the Angles page lists the repository's recipes with their check results, and has "Edit" (opens the file in the default app) and "Show in Finder".

#### Confirming the repository's recipes and instructions (`mrcr trust`)

The repository's `.mrcodereview/recipes/` (angles) and `.mrcodereview/instructions/` (path-specific instructions) are **not used until you confirm them**, so that angles or instructions placed by someone else cannot enter what is sent to your LLM, with your API key, without your say.

```bash
mrcr trust            # show the contents and confirm
mrcr trust --status   # print the state only
mrcr trust --revoke   # withdraw the confirmation
mrcr trust --yes      # confirm without asking (for CI, where there is no terminal; after checking the contents)
```

- Changing a file withdraws the confirmation.
- Symbolic-link files are not read (so that the contents of a target outside the repository are never sent).
- **Until you confirm, the repository's angles are skipped with a warning** (the run continues). Angles you already used work as before after `mrcr trust` (`mrcr trust --yes` in CI).
- The app's Git Hook tab also shows the state, with buttons to confirm and revoke.

#### Path-specific instructions (`.mrcodereview/instructions/`)

Start the file with the paths it applies to. The rest of the body is added to the prompt of the angles you run, only when a file in the diff matches. The number of angles and LLM calls does not change.

```markdown
<!-- paths: migrations/**, **/*.sql -->
Check in particular that migrations are written so they can be rolled back.
```

Put the file at `.mrcodereview/instructions/<name>.md`.

- Globs are relative to the repository root. `*`, `**` and `?` are supported; `{a,b}`, `[abc]` and a leading `!` are not, and produce a warning.
- An instruction is added to the prompt of **every angle you run** (there is no per-angle setting).
- One body is limited to 4,000 characters (a provisional value, not measured). A longer instruction is not truncated; it is not used.
- Using it requires the `mrcr trust` confirmation above.

#### Review against your conventions (`conventions`)

Checks the diff against `CLAUDE.md` / `AGENTS.md` at the repository root. **It reports only what the conventions say**, and every finding quotes both the diff line and the conventions line.

```bash
mrcr trust                 # first time: confirm the conventions (asked separately from recipes and instructions)
mrcr review -r conventions
```

- The convention files are sent in full **only when you pick it** (it is not part of `--all` or the app's first-launch selection).
- Tried with a real LLM on a small dummy repository (three conventions, deliberately broken): all three were reported. That was one run on obvious violations; accuracy on real code has not been measured.

---

## Coding Agent (Claude Code / agy) Integration

### 1. Simple Workflow
```bash
# 1. Run review (.mrcodereview/out/review.md generated)
mrcr review -r bugs

# 2. Instruct agent to fix
claude "Read .mrcodereview/out/review.md and fix the findings"
```

### 2. Human-in-the-Loop Triage (`mrcr handoff`)
1. Review findings in the Mac app (or CLI) and mark target issues as **Fix**.
2. Let the agent fetch only the triaged items:
   ```bash
   mrcr handoff get             # Fetch all items marked Fix
   mrcr handoff get --json      # Fetch structured JSON
   ```
3. Agent applies changes and reports back:
   ```bash
   mrcr handoff report <review_id> 1,2 --did --text "Fixed null check"
   ```
4. Status and notes update in real-time in the Mac app.

> Claude Code custom skill available in [`skills/mrcr-handoff`](skills/mrcr-handoff).

### 3. Two-way Integration via MCP (Recommended)

With `mrcr mcp`, coding agents like Claude Code, `agy` (Google Antigravity), and VS Code Copilot can directly query and update the local MrCodeReview SQLite database via the standard Model Context Protocol. No manual file management or sync clicks required.

```bash
# Automatically register mrcr mcp in agy / Claude Code config
mrcr mcp setup
```

Without installing `mrcr`, you can use `npx` instead. Pin the version here too:

```bash
npx @mr-tabata/mrcr@2.10.1 mcp setup
```

Or write the entry yourself (for example `.vscode/mcp.json`):

```json
{
  "mcpServers": {
    "mrcodereview": {
      "command": "npx",
      "args": ["-y", "@mr-tabata/mrcr@2.10.1", "mcp"]
    }
  }
}
```

Update the version in this entry yourself when you upgrade. Newer versions upgrade the review database, and an older pinned version refuses to open a newer database ("update this app"). If the agent is launched from the Dock or Finder, its `PATH` may not contain `npx`; in that case, give the full path to `npx` as `command`.

Once registered, simply ask your agent in your everyday terminal session:
> "Check MrCodeReview findings for MrDiff and fix them."

The agent fetches the triaged items, applies the fixes, and records the resolution in the DB. The Mac app updates to "Resolved" in real-time.

### 4. Plugins for Claude Code & Antigravity (AGY)

You can install MrCodeReview as a plugin to use `/mrcr` (run review on diff since last review) and `/mrcr-handoff` (fix and report findings) directly from slash commands.

#### Claude Code

Add the marketplace and install the plugin:

```bash
claude plugin marketplace add MR-TABATA/MrCodeReview
claude plugin install mrcr
```

Commands available in Claude Code:
- `/mrcr`: Run review on uncommitted diff or changes since last review (`--since-last`).
- `/mrcr-handoff`: Fetch triaged findings from MrCodeReview, fix code, and report resolutions.

##### Command Arguments & Options

You can pass standard CLI arguments directly after slash commands:

**`/mrcr` arguments**
- `-r, --recipe <angles>`: Review specific angles, comma-separated (e.g. `/mrcr -r bugs,security`)
- `--all`: Run all review angles at once, including custom recipes, except recipes marked `<!-- opt-in -->` (e.g. `/mrcr --all`)
- `-C <path>`: Target repository directory (e.g. `/mrcr -C ../other-repo`)
- `-b, --base <commit>`: Base commit to diff against (e.g. `/mrcr -b main`)
- `--commit [rev]`: Review only a single commit (commit hash or `HEAD`. e.g. `/mrcr --commit a1b2c3d`)
- `--spec <path[:section]>`: Cross-check diff against a spec document (e.g. `/mrcr --spec docs/spec.md:##Auth`)
- `--ext-spec <absolute path[:section]>`: Cross-check against a design document inside a design folder registered in the Mac app, outside the repository (e.g. `/mrcr --ext-spec /Users/me/docs/design.md`)
- `-f, --format <md|json>`: Output format (e.g. `/mrcr -f json`)
- `-l, --lang <ja|en>`: Output language (e.g. `/mrcr -l en`)
- `[file]`: Directly review an entire Markdown/text document instead of a git diff (e.g. `/mrcr docs/design.md`)

**`/mrcr-handoff` arguments**
- `-C <path>`: Target repository directory (e.g. `/mrcr-handoff -C ../other-repo`)
- `[review_id]`: Fetch findings from a specific review ID (defaults to all unresolved items)

###### Common Examples

```bash
# 1. Standard review (uncommitted diff or changes since last review)
/mrcr

# 2. Focus on specific angles (bugs & security)
/mrcr -r bugs,security

# 3. Cross-check diff against a specification document
/mrcr --spec docs/spec.md

# 4. Target a specific section within the spec
/mrcr --spec docs/spec.md:##Auth

# 5. Review a specific commit (by commit hash or HEAD)
/mrcr --commit a1b2c3d
/mrcr --commit HEAD

# 6. Review another repository directory
/mrcr -C ../shop-api -r bugs

# 7. Let agent autonomously fix triaged findings and update the DB
/mrcr-handoff
```

#### Antigravity (AGY)

Clone or link this repository into your Antigravity plugins directory:

```bash
git clone https://github.com/MR-TABATA/MrCodeReview.git ~/.gemini/config/plugins/mrcr
```

Antigravity automatically discovers the skills (`mrcr`, `mrcr-handoff`) via `.antigravity-plugin/plugin.json`.

---

## License

MIT License © 2026 Hitoshi TABATA
