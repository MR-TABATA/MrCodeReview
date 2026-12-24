//! 関連コード: 差分に出ていないコードのうち、差分と食い違うかもしれない箇所を集める。
//!
//! 「他ファイルとの不整合」は、差分だけでは判断できない。関数の引数を減らしても、呼び出し元は差分に出ない。
//! そこで、差分で変更した**名前**（関数・型・定数・設定のキーなど）を取り出し、`git grep` で、
//! 差分に出ていない使用箇所を、前後数行つきで集める。
//!
//! - 名前は、削除・変更されたもの、定義らしい行にあるものを優先する（呼び出し元が壊れうるのは、そちら）。
//! - **定義を変えた名前**（関数・型・外から使える定数・Terraform のブロック）は、使用箇所が何か所でも、全部を送る。最初の数か所は前後つき、
//!   残りはその行だけ。多く使われているほど、壊れる場所も多いため。上限で一部だけになったら、そのことを AI と利用者に伝える。
//! - **中身だけを変えた定義**も同じ。変えた行から上へさかのぼって、囲む定義の名前を見つける（名前の行は、差分に出ていないことが多い）。
//! - それ以外の、変えた行に出てきただけの名前は、使用箇所の少ない（珍しくて手がかりになる）順に調べ、一部だけを見せる。
//! - 上限（合計のバイト数・名前の数・1 つの名前あたりの件数・前後の行数）は、すべて設定。
//! - 送ったもの・送らなかったものは、レビューの記録に残す（何を根拠に見たのかを、あとから確かめられる）。

use crate::i18n::{fill, Lang};
use crate::carry;
use crate::proc;
use crate::snapshot::{FileDiff, Snapshot};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// 関連コードの合計の上限（推奨値）。
pub const MAX_BYTES: usize = 60_000;
/// 使用箇所を調べる名前の数の上限。
pub const MAX_NAMES: usize = 12;
/// 1 つの名前について、前後つきで送る使用箇所の数の上限（定義を変えた名前は、残りも 1 行ずつ送る）。
pub const HITS_PER_NAME: usize = 6;
/// 調べなかった名前を、実行メモと AI への文に並べる数の上限（記録には全部残す）。
const MAX_LISTED_NAMES: usize = 10;
/// 使用箇所の前後に添える行数。
pub const CONTEXT_LINES: usize = 3;
/// 使用箇所を先に数えて、少ない順に並べる名前の数の上限（多いほど、検索が遅くなる）。
const MAX_COUNTED: usize = 60;
/// 使用箇所を先に数えるのを待つ時間。数えられなくても、順番が変わらないだけなので、短くする。
const COUNT_TIMEOUT: Duration = Duration::from_secs(3);

/// 使う側を並べるために、クラスやファイルの名前で探す回数の上限（1 回の収集の合計）。超えたら、並べ替えに使わないだけで、使用箇所は落とさない。
const MAX_OWNER_SEARCHES: usize = 12;

const GREP_TIMEOUT: Duration = Duration::from_secs(10);
const MIN_NAME_LEN: usize = 4;
/// 1 行がこれより長いときは、切る（minify したコードなどで、1 行が巨大になる）。
const MAX_LINE_CHARS: usize = 300;

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_bytes: usize,
    pub max_names: usize,
    pub hits_per_name: usize,
    pub context_lines: usize,
    pub lockfiles: Vec<String>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_bytes: MAX_BYTES,
            max_names: MAX_NAMES,
            hits_per_name: HITS_PER_NAME,
            context_lines: CONTEXT_LINES,
            lockfiles: crate::snapshot::DEFAULT_LOCKFILES.map(String::from).to_vec(),
        }
    }
}

/// 送った使用箇所（前後つき）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snippet {
    pub name: String,
    pub file: String,
    /// 前後を含む、行の範囲（1 始まり）。
    pub start: u32,
    pub end: u32,
    /// 行番号つきのコード。
    pub text: String,
}

/// 送った使用箇所（その行だけ）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageLine {
    pub name: String,
    pub file: String,
    pub line: u32,
    pub text: String,
}

/// 調べた名前ごとの結果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NameReport {
    pub name: String,
    /// なぜ調べたか（差分で削除された名前、など）
    pub why: String,
    /// 差分に出ていない使用箇所の数（全体）
    pub hits: usize,
    /// "sent" 送った / "none" 差分の外に使用箇所が無い / "too_many" ありふれていて除いた（2.7.2 までの記録だけ） / "budget" 上限に達して送らなかった
    pub status: String,
    /// そのうち、送った使用箇所の数。古い記録には無い
    #[serde(default)]
    pub shown: Option<usize>,
    /// 使用箇所はあるが、大きすぎるなどで読めず、前後を付けられなかったファイル（使っている行だけを送る）。古い記録には無い
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Related {
    pub names: Vec<NameReport>,
    pub snippets: Vec<Snippet>,
    /// 前後を付けずに、その行だけを送った使用箇所。古い記録には無い
    #[serde(default)]
    pub lines: Vec<UsageLine>,
    /// 定義を変えたのに、調べる名前の数の上限で、使用箇所を調べなかった名前。古い記録には無い
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_looked_up: Vec<String>,
    /// 画面に出す実行メモ。
    pub notes: Vec<String>,
}

// ── 差分から名前を取り出す ─────────────────────────────────────────────────────

#[derive(Debug, Default, Clone)]
struct Seen {
    removed: bool,
    added: bool,
    definition: bool,
    /// この名前の定義を、変えた・消した場所（中身だけの変更も含む）。空でなければ、使う側を全部見せる
    defines: Vec<DefSite>,
}

impl Seen {
    /// 調べる順。定義の行を変えた名前 → 中身だけを変えた定義の名前 → それ以外
    fn rank(&self) -> u8 {
        match self.defines.iter().map(|d| d.body_only).min() {
            Some(false) => 2,
            Some(true) => 1,
            None => 0,
        }
    }
}

/// 変えた定義の場所（使う側を、関係の深い順に並べるために使う）。
#[derive(Debug, Clone, PartialEq)]
struct DefSite {
    file: String,
    /// 変更後のファイルでの行番号（消した行なら、消した位置の次の行）
    line: u32,
    indent: usize,
    /// 中身だけが変わった（`line` は、定義の行そのもの）
    body_only: bool,
}

/// 手がかりにならない語（キーワード・どこにでもある名前）。小文字で比べる。
const STOP: &[&str] = &[
    // キーワード（複数の言語）
    "function", "return", "const", "class", "import", "export", "from", "async", "await", "public", "private", "protected",
    "static", "void", "string", "number", "boolean", "true", "false", "null", "undefined", "self", "this", "else", "elif",
    "while", "match", "struct", "enum", "impl", "trait", "type", "interface", "extends", "implements", "default", "break",
    "continue", "throw", "catch", "finally", "new", "delete", "typeof", "instanceof", "with", "yield", "switch", "case",
    "None", "True", "False", "pass", "lambda", "global", "super", "crate", "mod", "use", "where", "then", "end", "begin",
    "println", "print", "var", "let", "def", "func", "fn", "pub", "mut", "ref", "int", "bool", "char", "float", "double",
    "long", "short", "byte", "object", "array", "list", "dict", "map", "set", "vec", "option", "result", "some", "ok", "err",
    "try", "for", "if", "in", "of", "as", "is", "not", "and", "or", "do",
    // どこにでもある名前
    "data", "value", "values", "index", "item", "items", "name", "names", "text", "length", "error", "errors", "message",
    "options", "params", "args", "props", "state", "event", "callback", "key", "keys", "id", "ids", "path", "file", "files",
    "node", "root", "path", "type", "info", "temp", "tmp", "test", "tests", "main", "init", "args", "kwargs", "self",
    "response", "request", "context", "config", "count", "size", "next", "prev", "first", "last", "left", "right",
];

fn is_stop(word: &str) -> bool {
    let w = word.to_lowercase();
    STOP.iter().any(|s| s.to_lowercase() == w)
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// 行から、名前（英数字と `_`。数字で始まらない）を取り出す。
fn ident_tokens(line: &str) -> Vec<&str> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if is_ident_char(b[i]) {
            let start = i;
            while i < b.len() && is_ident_char(b[i]) {
                i += 1;
            }
            let tok = &line[start..i];
            if !b[start].is_ascii_digit() && tok.len() >= MIN_NAME_LEN && tok.bytes().any(|c| c.is_ascii_alphabetic()) {
                out.push(tok);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// 定義らしい行か（呼び出し元が壊れうる、変更の中心）。
fn is_definition(line: &str) -> bool {
    let l = line.trim_start();
    ["fn ", "function ", "def ", "class ", "struct ", "enum ", "trait ", "interface ", "type ", "func ", "const ", "pub ", "export "]
        .iter()
        .any(|k| l.starts_with(k) || l.contains(&format!(" {k}")))
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn is_terraform(path: &str) -> bool {
    path.ends_with(".tf")
}

/// 説明の文書（`type something` のような文を、定義と取り違えない）。
fn is_prose(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "md" | "markdown" | "mdx" | "txt" | "rst" | "adoc")
}

/// 行の先頭の名前と、その残り。
fn leading_ident(s: &str) -> Option<(&str, &str)> {
    let end = s.bytes().position(|c| !is_ident_char(c)).unwrap_or(s.len());
    (end > 0 && !s.as_bytes()[0].is_ascii_digit()).then(|| s.split_at(end))
}

/// その行が**定義している**名前（同じ行の引数や型の名前は含めない）。定義の行でなければ `None`。
fn defined_name<'a>(path: &str, line: &'a str) -> Option<&'a str> {
    if is_prose(path) {
        return None;
    }
    if is_terraform(path) {
        // `resource "aws_db_instance" "orders" {` の、最後の引用符の中（種類の名前は、ありふれているので使わない）
        let (word, rest) = leading_ident(line.trim_start())?;
        if !matches!(word, "variable" | "output" | "module" | "resource" | "data") || !rest.trim_start().starts_with('"') {
            return None;
        }
        return rest.split('{').next()?.split('"').skip(1).step_by(2).last().filter(|n| !n.is_empty());
    }
    let mut rest = line.trim_start();
    loop {
        let (word, after) = leading_ident(rest)?;
        let next = after.trim_start();
        match word {
            // `pub(crate)` のかっこは読み飛ばす
            "pub" => rest = next.strip_prefix('(').and_then(|r| r.split_once(')')).map_or(next, |(_, r)| r.trim_start()),
            "export" | "default" | "async" | "unsafe" | "extern" | "abstract" | "public" | "private" | "protected" | "internal" | "final"
            | "declare" | "override" | "inline" => rest = next.strip_prefix("\"C\"").map_or(next, str::trim_start),
            "const" | "static" => {
                let next = next.strip_prefix("mut ").or_else(|| next.strip_prefix("val ")).map_or(next, str::trim_start); // Rust・Kotlin
                let (name, after_name) = leading_ident(next)?;
                // `const fn`・`static async function`・`const enum` などは、後ろの語が定義の語
                if (is_def_word(name) && !is_c_family(path)) || matches!(name, "async" | "unsafe" | "extern") {
                    rest = next;
                    continue;
                }
                // 関数の中の変数は拾わない
                if indent_of(line) > 0 {
                    return None;
                }
                let own = after_name.trim_start().starts_with([':', '=']) && !after_name.trim_start().starts_with("::");
                // `const LIMIT = …`・`const X: T`・Go の `const X int = …` は、直後が名前。`static PyObject *get(…)` は、直後が型
                return if own || path.ends_with(".go") { Some(name) } else { declared_name(next) };
            }
            w if is_def_word(w) => {
                // Go のメソッド: `func (c *Cart) Save(`
                let next = if w == "func" { next.strip_prefix('(').and_then(|r| r.split_once(')')).map_or(next, |(_, r)| r.trim_start()) } else { next };
                let (name, after_name) = leading_ident(next.trim_start_matches('*').trim_start())?;
                if is_def_word(name) {
                    rest = next; // `enum class Color`
                    continue;
                }
                // C の `struct foo *make_foo(…)` は、`struct foo` の定義ではなく、`make_foo` の定義
                if is_c_family(path) && !after_name.trim_start().is_empty() && !after_name.trim_start().starts_with(['{', ':', ';', '<']) && !after_name.trim_start().starts_with("final") {
                    return (indent_of(line) == 0).then(|| declared_name(next)).flatten();
                }
                return Some(name);
            }
            _ => return None,
        }
    }
}

fn is_js(path: &str) -> bool {
    matches!(path.rsplit('.').next().unwrap_or(""), "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts" | "vue" | "svelte")
}

fn is_c_family(path: &str) -> bool {
    matches!(path.rsplit('.').next().unwrap_or(""), "c" | "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "m" | "mm")
}

/// 型が先に来る宣言（`PyObject *get_price(int sku) {`・`int limits[3] = …`）の、宣言している名前（かっこや `=` の直前）。
fn declared_name(s: &str) -> Option<&str> {
    let end = s.find(['(', '=', ';', '[', '{']).unwrap_or(s.len());
    if s[end..].strip_prefix('(').is_some_and(|r| r.trim_start().starts_with(['*', '('])) {
        return None; // 関数ポインタ・`__attribute__((…))`。かっこの前は、名前ではない
    }
    let head = s[..end].trim_end();
    let start = head.bytes().rposition(|c| !is_ident_char(c)).map_or(0, |i| i + 1);
    leading_ident(&head[start..]).map(|(n, _)| n)
}

fn is_def_word(w: &str) -> bool {
    matches!(w, "fn" | "function" | "def" | "class" | "struct" | "enum" | "trait" | "interface" | "type" | "func")
}

/// 差分の変更行（追加・削除）から、名前を、調べる価値の高い順に返す。
/// `versions` は、差分の新しい側のファイルの中身（無いファイルでは、囲む定義を探さない）。
fn names(files: &[FileDiff], versions: &HashMap<String, String>) -> Vec<(String, Seen)> {
    let mut seen: HashMap<String, Seen> = HashMap::new();
    for f in files {
        let mut changed: Vec<Changed> = Vec::new();
        let mut in_hunk = false;
        let mut new_line = 0u32; // 次に来る行の、変更後のファイルでの行番号
        for line in f.text.lines() {
            if let Some(h) = line.strip_prefix("@@ ") {
                in_hunk = true;
                new_line = new_side(h).map_or(0, |(start, len)| if len == 0 { start + 1 } else { start });
                continue;
            }
            if !in_hunk {
                continue;
            }
            let (mark, body) = match line.chars().next() {
                Some('+') => ('+', &line[1..]),
                Some('-') => ('-', &line[1..]),
                Some('\\') => continue, // 「ファイルの末尾に改行が無い」の印
                _ => {
                    new_line += 1;
                    continue; // 変更の無い行（前後）
                }
            };
            let at = new_line;
            changed.push(Changed { at, added: mark == '+', text: body });
            if mark == '+' {
                new_line += 1;
            }
            // 足しただけの定義には、使う側がまだ無いはずなので、削除された行だけを見る
            if mark == '-' {
                if let Some(name) = defined_name(&f.path, body).or_else(|| constant_def(&f.path, body)).filter(|n| n.len() >= MIN_NAME_LEN && !is_stop(n)) {
                    let s = seen.entry(name.to_string()).or_default();
                    s.removed = true;
                    s.definition = true;
                    s.defines.push(DefSite { file: f.path.clone(), line: at, indent: indent_of(body), body_only: false });
                }
            }
            let def = is_definition(body);
            for tok in ident_tokens(body) {
                if is_stop(tok) {
                    continue;
                }
                let s = seen.entry(tok.to_string()).or_default();
                if mark == '+' {
                    s.added = true;
                } else {
                    s.removed = true;
                }
                s.definition |= def;
            }
        }
        if let Some(content) = versions.get(&f.path) {
            for (name, site) in enclosing_defs(&f.path, content, &changed) {
                seen.entry(name).or_default().defines.push(site);
            }
        }
    }
    let score = |s: &Seen| (if s.removed { 3 } else { 0 }) + (if s.added { 1 } else { 0 }) + (if s.definition { 2 } else { 0 }) + (if s.removed && s.added { 2 } else { 0 });
    let mut v: Vec<(String, Seen)> = seen.into_iter().collect();
    // 定義を変えた名前が先 → 点数の高い順 → 長い名前（具体的）→ 名前の順（結果を安定させる）
    v.sort_by(|a, b| b.1.rank().cmp(&a.1.rank()).then(score(&b.1).cmp(&score(&a.1))).then(b.0.len().cmp(&a.0.len())).then(a.0.cmp(&b.0)));
    v
}

fn why(s: &Seen) -> String {
    if s.rank() == 1 {
        return "中身が変更された定義".into();
    }
    let base = match (s.removed, s.added) {
        (true, true) => "差分で変更された名前（削除と追加の両方にある）",
        (true, false) => "差分で削除された名前",
        _ => "差分で追加・使われた名前",
    };
    if s.definition { format!("{base}・定義らしい行") } else { base.to_string() }
}

// ── 変えた行を囲む定義 ─────────────────────────────────────────────────────────

/// 差分で変えた 1 行。`at` は、変更後のファイルでの行番号（消した行なら、消した位置の次の行）。
struct Changed<'a> {
    at: u32,
    added: bool,
    text: &'a str,
}

/// コメントと空行。中身を変えたことにはしない。
fn is_comment_or_blank(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t == "#" || ["//", "/*", "*/", "* ", "# "].iter().any(|p| t.starts_with(p)) || (t.ends_with("*/") && !t.contains("/*"))
}

/// 字下げが、囲む関係を表さない行（空行・コメント・`#ifdef`・`out:` のようなラベル）。さかのぼるときに読み飛ばす。
fn is_skipped(path: &str, line: &str) -> bool {
    let t = line.trim();
    // JavaScript の `#total() {` は、非公開のメソッド
    is_comment_or_blank(t) || (t.starts_with('#') && !is_js(path)) || (!path.ends_with(".py") && leading_ident(t).is_some_and(|(_, rest)| rest == ":"))
}

/// 複数行にまたがる引数の終わりや、`{` だけの行。始まりの行は、同じ字下げで、さらに上にある。
fn continues_above(t: &str) -> bool {
    t.starts_with([')', '}', ']']) || t.strip_prefix('{').is_some_and(is_comment_or_blank) || leading_ident(t).is_some_and(|(w, _)| w == "where")
}

/// 作るときの処理。クラスの名前で呼ばれる。
fn is_constructor(name: &str) -> bool {
    matches!(name, "__init__" | "constructor" | "new" | "init" | "initialize")
}

/// 型の定義の行なら、その名前。引数や戻り値に `type`・`struct` があるだけの関数は含めない。
fn type_def<'a>(path: &str, line: &'a str) -> Option<&'a str> {
    let c = is_c_family(path);
    if is_terraform(path) || (c && line.split('{').next().is_some_and(|h| h.contains(['(', '=']))) {
        return None;
    }
    if let Some(name) = type_name(line).filter(|_| !c) {
        return Some(name);
    }
    let mut rest = line.trim_start();
    loop {
        let (word, after) = leading_ident(rest)?;
        let next = after.trim_start();
        match word {
            "pub" => rest = next.strip_prefix('(').and_then(|r| r.split_once(')')).map_or(next, |(_, r)| r.trim_start()),
            "export" | "default" | "declare" | "const" | "abstract" | "public" | "private" | "protected" | "internal" | "final" | "static" | "sealed" | "partial" | "typedef" => rest = next,
            "enum" | "type" | "interface" | "class" | "struct" | "trait" if after.starts_with(char::is_whitespace) => {
                let (name, _) = leading_ident(next)?;
                if matches!(name, "class" | "struct") {
                    rest = next; // `enum class Color`
                    continue;
                }
                return if c { defined_name(path, line).or(Some(name)) } else { Some(name) };
            }
            _ => return None,
        }
    }
}

/// 関数・メソッド・定数の定義の行なら、その名前（型の定義は含めない）。
fn member_def<'a>(path: &str, line: &'a str, after_params: bool) -> Option<&'a str> {
    if type_def(path, line).is_some() {
        return None;
    }
    defined_name(path, line).or_else(|| block_name(path, line, after_params))
}

/// 変えた行を囲む定義（名前と場所）。足したばかりの定義は、使う側がまだ無いはずなので含めない。
/// 書き方を変えた定義（同じ名前の定義が、消した行にもある）は、`body_only` でない定義として含める。
fn enclosing_defs(path: &str, content: &str, changed: &[Changed]) -> Vec<(String, DefSite)> {
    let outline = Outline::new(path, content);
    let lines = &outline.lines;
    let added: HashSet<u32> = changed.iter().filter(|c| c.added).map(|c| c.at).collect();
    let removed: HashSet<&str> = changed.iter().filter(|c| !c.added).filter_map(|c| member_def(path, c.text, true).or_else(|| type_def(path, c.text)).or_else(|| constant_def(path, c.text))).collect();
    let mut known: HashSet<(String, u32)> = HashSet::new();
    let mut out: Vec<(String, DefSite)> = Vec::new();
    let mut push = |name: &str, line: u32| {
        let rewritten = added.contains(&line);
        if (rewritten && !removed.contains(name)) || name.len() < MIN_NAME_LEN || is_stop(name) || !known.insert((name.to_string(), line)) {
            return;
        }
        out.push((name.to_string(), DefSite { file: path.to_string(), line, indent: outline.indent[line as usize - 1], body_only: !rewritten }));
    };
    let mut walked: HashSet<(usize, bool, bool)> = HashSet::new();
    // 続けて消した行のうち、いまの行を囲むもの（外側から）。定義の行も一緒に消したとき、中身を、外側のクラスのものと取り違えない
    let mut gone: Vec<&str> = Vec::new();
    let mut gone_at = 0;
    for c in changed.iter().filter(|c| !is_comment_or_blank(c.text)) {
        let brace_below = lines.get(c.at as usize).is_some_and(|l| l.trim() == "{");
        let mut own = member_def(path, c.text, c.added && brace_below);
        if let Some(name) = own.filter(|n| c.added && !is_constructor(n)) {
            push(name, c.at);
        }
        // 定数の値を変えただけなら、その名前で探す。クラスの名前では探さない（足した定数は、`enum` の値かもしれないので、これまでどおり）
        own = own.or_else(|| constant_def(path, c.text).filter(|n| !c.added || removed.contains(n)));
        let continued = continues_above(c.text.trim_start());
        let mut limit = indent_of(c.text) + usize::from(continued);
        if c.added || c.at != gone_at {
            gone.clear();
        }
        if !c.added {
            gone_at = c.at;
            while gone.last().is_some_and(|l| indent_of(l) >= limit) {
                gone.pop();
            }
            if let Some(outer) = gone.first() {
                limit = indent_of(outer);
                own = own.or_else(|| gone.iter().rev().find_map(|l| member_def(path, l, true)));
            }
            let in_gone_type = gone.iter().any(|l| type_def(path, l).is_some());
            if !continued && !is_skipped(path, c.text) {
                gone.push(c.text);
            }
            if in_gone_type {
                continue; // 型ごと消した。型の名前は、消した定義として調べる
            }
        }
        let Some(first) = outline.above(c.at as usize - usize::from(c.at > 0), limit) else { continue };
        // 同じ行から始まるなら、結果も同じ
        if walked.insert((first, own.is_some(), own.is_some_and(is_constructor))) {
            for (name, line) in outline.enclosing(first, own) {
                push(name, line);
            }
        }
    }
    out
}

/// `{` や `},` だけの行が、これより続いたら、引数の終わりではない（データの並び）。
const MAX_CONTINUED: usize = 8;

/// ファイルの行と、それぞれを囲む行。1 行ごとに先頭まで見直さないように、先に 1 回で作る。
struct Outline<'a> {
    path: &'a str,
    lines: Vec<&'a str>,
    indent: Vec<usize>,
    /// 上の、いちばん近い、読み飛ばさない行（長さは、行数 + 1）
    prev: Vec<Option<usize>>,
    /// 上の、いちばん近い、字下げがより浅い行
    shallower: Vec<Option<usize>>,
    /// 上の、いちばん近い、字下げが同じか、より浅い行
    not_deeper: Vec<Option<usize>>,
}

impl<'a> Outline<'a> {
    fn new(path: &'a str, content: &'a str) -> Self {
        let lines: Vec<&str> = content.lines().collect();
        let indent: Vec<usize> = lines.iter().map(|l| indent_of(l)).collect();
        let (mut prev, mut shallower, mut not_deeper) = (vec![None], Vec::new(), Vec::new());
        let mut open: Vec<usize> = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            if is_skipped(path, l) {
                prev.push(prev[i]);
                shallower.push(None);
                not_deeper.push(None);
                continue;
            }
            while open.last().is_some_and(|t| indent[*t] > indent[i]) {
                open.pop();
            }
            let near = open.last().copied();
            not_deeper.push(near);
            shallower.push(near.and_then(|t| if indent[t] < indent[i] { Some(t) } else { shallower[t] }));
            open.push(i);
            prev.push(Some(i));
        }
        Outline { path, lines, indent, prev, shallower, not_deeper }
    }

    /// `before` より上で、字下げが `limit` より浅い、いちばん近い行。
    fn above(&self, before: usize, limit: usize) -> Option<usize> {
        if limit == 0 {
            return None;
        }
        let mut at = self.prev[before.min(self.lines.len())];
        while let Some(i) = at.filter(|i| self.indent[*i] >= limit) {
            at = self.shallower[i];
        }
        at
    }

    /// `first` から外側へたどって見つかる定義の、名前と行番号。内側から外側の順。`own` は、変えた行そのものが定義のときの、その名前。
    ///
    /// 関数の中なら、その関数と、さらに外側の関数（内側の関数は、外側からしか使えない）。メソッドの中のときは、クラスの名前は含めない
    /// （クラスを使う全部が出て、枠を使い切るため）。ただし、作るときの処理は、クラスの名前にする（クラスが無ければ、そのままの名前）。
    fn enclosing(&self, first: usize, own: Option<&str>) -> Vec<(&'a str, u32)> {
        let mut out = Vec::new();
        // 直前に見た行が、複数行の引数の終わり（`): number {`）か、`{` だけの行
        let mut after_params = false;
        let mut in_function = own.is_some();
        let mut in_constructor = own.is_some_and(is_constructor);
        let mut constructor: Option<(&str, u32)> = None;
        let mut continued = 0;
        let mut at = Some(first);
        while let Some(i) = at {
            let (l, t) = (self.lines[i], self.lines[i].trim());
            if continues_above(t) && continued < MAX_CONTINUED {
                continued += 1;
                after_params = t.ends_with(['{', ':']) || after_params;
                at = self.not_deeper[i];
                continue;
            }
            continued = 0;
            let line = i as u32 + 1;
            if let Some(name) = type_def(self.path, l) {
                if !in_function || in_constructor {
                    out.push((name, line));
                    constructor = None;
                }
                break;
            }
            if let Some(name) = member_def(self.path, l, after_params) {
                out.extend(constructor.take());
                in_function = true;
                in_constructor = is_constructor(name);
                if in_constructor {
                    constructor = Some((name, line));
                } else if !is_test(&self.lines, i) {
                    out.push((name, line));
                }
            }
            after_params = false;
            at = self.shallower[i];
        }
        out.extend(constructor);
        out
    }
}

/// テストの関数。どこからも呼ばれないので、調べる名前の枠を使わない。
fn is_test(lines: &[&str], at: usize) -> bool {
    let above = lines[..at].iter().rev().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
    let own = lines[at].trim();
    ["#[test", "#[tokio::test", "@Test"].iter().any(|p| above.starts_with(p)) || own.contains("def test_") || own.contains("testing.T")
}

/// `<…>` の中を除いた文字（戻り値の型 `Map<String, Integer>` のカンマを、引数の区切りと取り違えない）。
fn without_generics(s: &str) -> String {
    let mut depth = 0usize;
    s.chars()
        .filter(|c| match c {
            '<' => {
                depth += 1;
                false
            }
            '>' if depth > 0 => {
                depth -= 1;
                false
            }
            _ => depth == 0,
        })
        .collect()
}

/// 1 行で書いた定数の定義なら、その名前（`LIMIT = 30`・`static final int LIMIT = 30;`・`#define LIMIT 30`）。
/// 関数の中の変数と取り違えないように、大文字だけの名前か、クラスの定数と分かる語が付いたものに限る。
fn constant_def<'a>(path: &str, line: &'a str) -> Option<&'a str> {
    if is_prose(path) || is_terraform(path) {
        return None;
    }
    let t = line.trim_start();
    if is_c_family(path) {
        if let Some(rest) = t.strip_prefix('#').and_then(|r| r.trim_start().strip_prefix("define ")) {
            return leading_ident(rest.trim_start()).map(|(n, _)| n);
        }
    }
    let at = t.find('=')?;
    if t[at..].starts_with("==") {
        return None;
    }
    // 型の注釈（`LIMIT: int`・`limit: number`）を外す
    let head = t[..at].split(':').next()?.trim_end();
    if head.is_empty() || head.ends_with(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ']')) || head.contains(['(', '.', '"', '\'']) {
        return None;
    }
    let head = head.trim_end_matches(['[', ']']);
    let start = head.bytes().rposition(|b| !is_ident_char(b)).map_or(0, |i| i + 1);
    let (name, _) = leading_ident(&head[start..])?;
    let upper = name.chars().any(|c| c.is_ascii_uppercase()) && !name.chars().any(|c| c.is_ascii_lowercase());
    let words: Vec<&str> = head[..start].split_whitespace().collect();
    if words.is_empty() {
        return (upper && (path.ends_with(".py") || path.ends_with(".rb"))).then_some(name);
    }
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let fixed = has(&["const", "final", "readonly", "constexpr", "val"]);
    let of_class = has(&["static", "public", "private", "protected", "internal"]);
    (fixed && (upper || of_class)).then_some(name)
}

/// 定義の語が付かない形の、定義の名前（`totalPrice(sku) {`・`int get_price(int sku)`・`handler = () => {`・`LIMITS = {`）。
/// 変えた行を囲む行にだけ使う。`after_params` は、その下に、複数行の引数の終わりか `{` だけの行があったか。
fn block_name<'a>(path: &str, line: &'a str, after_params: bool) -> Option<&'a str> {
    let ext = path.rsplit('.').next().unwrap_or("");
    let t = line.trim();
    if ext == "py" {
        // ファイル直下の、複数行の定数
        let (name, rest) = leading_ident(t)?;
        return (indent_of(line) == 0 && rest.trim_start().starts_with([':', '=']) && t.ends_with(['{', '[', '('])).then_some(name);
    }
    let js = is_js(path);
    if !js && !is_c_family(path) && !matches!(ext, "java" | "cs" | "php" | "dart" | "kt" | "kts") {
        return None;
    }
    let mut rest = t;
    while let Some((_, r)) = leading_ident(rest).filter(|(w, _)| {
        matches!(*w, "public" | "private" | "protected" | "internal" | "static" | "async" | "override" | "final" | "readonly" | "abstract" | "export" | "default" | "virtual" | "inline" | "get" | "set")
    }) {
        if !r.starts_with(char::is_whitespace) {
            // `get(key) {` は、`get` という名前のメソッド
            break;
        }
        rest = r.trim_start();
    }
    let (first, after_first) = leading_ident(rest)?;
    const NOT_DEFS: &[&str] = &[
        "if", "else", "for", "foreach", "while", "switch", "case", "catch", "try", "finally", "do", "return", "with", "using", "lock", "synchronized", "await", "new", "throw", "const",
        "let", "var", "val", "when", "yield", "typeof", "import",
    ];
    if NOT_DEFS.contains(&first) {
        return None;
    }
    if js && after_first.trim_start().starts_with([':', '=']) && (rest.contains("=>") || rest.contains("function")) {
        return Some(first);
    }
    let open = rest.find('(')?;
    let mut head = rest[..open].trim_end();
    if head.ends_with('>') {
        // `map<T, List<T>>(…)` の、最後の `<…>` を外す
        let mut depth = 0;
        let start = head.rfind(|ch| {
            depth += match ch { '>' => 1, '<' => -1, _ => 0 };
            depth == 0
        })?;
        head = head[..start].trim_end();
    }
    if without_generics(head).contains(['=', '"', '\'', '`', '{', '}', ',']) || (matches!(ext, "kt" | "kts") && !head.split_whitespace().any(|w| w == "fun")) {
        return None;
    }
    let start = head.bytes().rposition(|b| !is_ident_char(b)).map_or(0, |i| i + 1);
    if head[..start].ends_with('.') {
        // `items.forEach(…) {` は、呼び出し
        return None;
    }
    let (name, _) = leading_ident(&head[start..])?;
    // 引数のかっこが閉じたあとが、`{` か、戻り値の型と `{` なら、定義。閉じずに終わる行は、呼び出しとも見える
    let mut depth = 0;
    let close = rest[open..].find(|ch| {
        depth += match ch { '(' => 1, ')' => -1, _ => 0 };
        depth == 0
    });
    let is_def = match close {
        Some(at) => {
            let after = rest[open + at + 1..].trim();
            (after.is_empty() && after_params) || (!after.starts_with("=>") && !after.starts_with(['.', ')', ',', ';']) && after.contains('{'))
        }
        None => after_params,
    };
    is_def.then_some(name)
}

/// 囲む定義を探すために、中身が要るファイルか。足した・消したファイルには、使う側を調べる定義が無い（サブモジュールは、中身が無い）。
fn needs_version(f: &FileDiff) -> bool {
    let mut head = f.text.lines().take_while(|l| !l.starts_with("@@ "));
    !is_prose(&f.path) && f.text.contains("\n@@ ") && !head.any(|l| l.starts_with("new file mode") || l.starts_with("deleted file mode") || (l.starts_with("index ") && l.ends_with(" 160000")))
}

/// 差分の新しい側のファイルの中身。作業ツリーが差分と合わないとき（前のコミットのレビューなど）は、差分に書かれた版を Git から読む。
fn new_version(root: &Path, f: &FileDiff, lang: Lang) -> Result<String, String> {
    let t = &lang.texts().related;
    if let Some(now) = carry::read_in_repo(root, &f.path).flatten().filter(|c| matches_new_side(c, &f.text)) {
        return Ok(now);
    }
    let index = f.text.lines().take_while(|l| !l.starts_with("@@ ")).find_map(|l| l.strip_prefix("index ")).unwrap_or("");
    let blob = index.split_whitespace().next().and_then(|r| r.split_once("..")).map_or("", |(_, new)| new);
    if blob.is_empty() || !blob.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(t.version_mismatch.into());
    }
    let child = proc::spawn(Command::new("git").arg("-C").arg(root).args(["cat-file", "blob", blob]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))
        .map_err(|e| fill(t.git_spawn, &[("e", &e.to_string())]))?;
    let out = proc::wait_with_timeout(child, GREP_TIMEOUT).map_err(|e| match e {
        proc::Wait::Timeout => fill(t.version_timeout, &[("secs", &GREP_TIMEOUT.as_secs().to_string())]),
        proc::Wait::Io(e) => e,
    })?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned()).filter(|c| matches_new_side(c, &f.text)).ok_or_else(|| t.version_mismatch.into())
}

/// `content` が、差分の新しい側と同じ行を、同じ場所に持つか。
fn matches_new_side(content: &str, diff: &str) -> bool {
    let lines: Vec<&str> = content.lines().collect();
    let mut at: Option<usize> = None;
    for l in diff.lines() {
        if let Some((start, len)) = l.strip_prefix("@@ ").and_then(new_side) {
            at = Some(if len == 0 { start as usize } else { (start as usize).saturating_sub(1) });
            continue;
        }
        let Some(n) = at.as_mut() else { continue };
        if l.starts_with(['-', '\\']) {
            continue;
        }
        if lines.get(*n) != Some(&l.get(1..).unwrap_or("")) {
            return false;
        }
        *n += 1;
    }
    true
}

// ── 差分に、すでに出ている範囲 ───────────────────────────────────────────────────

/// ハンクの見出し（`@@ ` の後ろ）の、新側の開始行と行数。
fn new_side(header: &str) -> Option<(u32, u32)> {
    let mut it = header.split_whitespace().find_map(|t| t.strip_prefix('+'))?.split(',');
    let start = it.next()?.parse().ok()?;
    Some((start, it.next().and_then(|s| s.parse().ok()).unwrap_or(1)))
}

/// ファイルごとの、差分に出ている行（新側）の範囲。ここにある使用箇所は、改めて送らない。
fn shown_ranges(files: &[FileDiff]) -> HashMap<String, Vec<(u32, u32)>> {
    let mut out: HashMap<String, Vec<(u32, u32)>> = HashMap::new();
    for f in files {
        for line in f.text.lines() {
            let Some((start, len)) = line.strip_prefix("@@ ").and_then(new_side) else { continue };
            if len > 0 {
                out.entry(f.path.clone()).or_default().push((start, start + len - 1));
            }
        }
    }
    out
}

// ── 探す ────────────────────────────────────────────────────────────────────────

/// 使用箇所の 1 行。
#[derive(Debug, Clone, PartialEq)]
struct Hit {
    file: String,
    line: u32,
    text: String,
}

/// `git grep` の、1 行ぶんの結果を読む（`path:行:内容`）。
fn parse_grep_line(line: &str) -> Option<Hit> {
    let mut parts = line.splitn(3, ':');
    let path = parts.next()?;
    let no = parts.next()?.parse::<u32>().ok()?;
    Some(Hit { file: path.to_string(), line: no, text: parts.next()?.to_string() })
}

/// 名前を含む行（単語として）を探す。追跡されている・未追跡（`.gitignore` 外）のテキストファイル。
fn grep(root: &Path, name: &str, lang: Lang) -> Result<Vec<Hit>, String> {
    grep_with(root, &["-F"], name, GREP_TIMEOUT, lang)
}

/// `pattern` に、語として当たる行。`-o` を渡すと、`text` は、当たった語だけになる。
fn grep_with(root: &Path, flags: &[&str], pattern: &str, timeout: Duration, lang: Lang) -> Result<Vec<Hit>, String> {
    let t = &lang.texts().related;
    let child = proc::spawn(
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["-c", "core.quotepath=false", "grep", "-n", "-w", "-I", "--untracked", "--no-color"])
            .args(flags)
            .args(["-e", pattern])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|e| fill(t.git_spawn, &[("e", &e.to_string())]))?;
    let out = proc::wait_with_timeout(child, timeout).map_err(|e| match e {
        proc::Wait::Timeout => fill(t.grep_timeout, &[("secs", &timeout.as_secs().to_string())]),
        proc::Wait::Io(e) => e,
    })?;
    match out.status.code() {
        Some(0) => {}
        Some(1) => return Ok(Vec::new()), // 該当なし
        _ => return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(parse_grep_line).collect())
}

fn cut(line: &str) -> String {
    if line.chars().count() > MAX_LINE_CHARS { line.chars().take(MAX_LINE_CHARS).collect::<String>() + "…" } else { line.to_string() }
}

fn numbered(lines: &[&str], start: u32) -> String {
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| format!("{:>5} | {}\n", start as usize + i, cut(l)))
        .collect()
}

/// 同じファイルの近い使用箇所を、1 つの範囲にまとめる。
fn merge_ranges(mut hits: Vec<u32>, ctx: u32, total: u32) -> Vec<(u32, u32)> {
    hits.sort_unstable();
    hits.dedup();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for h in hits {
        let (s, e) = (h.saturating_sub(ctx).max(1), (h + ctx).min(total.max(1)));
        match out.last_mut() {
            Some(last) if s <= last.1 + 1 => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// 変えた行を囲むクラスなどの名前。無ければ `None`。
fn enclosing_type(content: &str, site: &DefSite) -> Option<String> {
    let mut indent = site.indent;
    let lines: Vec<&str> = content.lines().take((site.line as usize).saturating_sub(1)).collect();
    for l in lines.iter().rev().filter(|l| !l.trim().is_empty()) {
        if indent == 0 {
            break;
        }
        if indent_of(l) >= indent {
            continue;
        }
        indent = indent_of(l);
        if let Some(name) = type_name(l) {
            return Some(name.to_string());
        }
    }
    None
}

/// `class`・`struct`・`trait`・`interface`・`impl` の行の、型の名前。
fn type_name(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix("unsafe ").unwrap_or(t).strip_prefix("impl").filter(|r| r.starts_with([' ', '<'])) {
        // `impl<T> Trait<T> for a::Type<T> {` → `Type`
        let head = rest.split('{').next()?;
        let target = match head.split_once(" for ") {
            Some((_, ty)) => ty,
            None if head.starts_with('<') => {
                let mut depth = 0;
                let end = head.find(|c| {
                    depth += match c { '<' => 1, '>' => -1, _ => 0 };
                    depth == 0
                })?;
                &head[end + 1..]
            }
            None => head,
        };
        let path = target.split(['<', ' ']).find(|w| !w.is_empty())?;
        return leading_ident(path.trim_start_matches('&').rsplit("::").next()?).map(|(n, _)| n);
    }
    let words: Vec<&str> = t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    let at = words.iter().position(|w| matches!(*w, "class" | "struct" | "trait" | "interface"))?;
    let modifiers = ["pub", "crate", "export", "default", "abstract", "public", "private", "protected", "internal", "final", "static", "declare", "sealed", "data", "open"];
    words[..at].iter().all(|w| modifiers.contains(w)).then(|| words.get(at + 1).copied()).flatten()
}

/// 定義のあるファイルを、使う側が呼ぶときの名前（`byok.rs` → `byok`、`user/index.ts` → `user`、Terraform はフォルダの名前）。
fn module_name(file: &str) -> Option<String> {
    let mut parts = file.rsplit('/');
    let base = parts.next()?;
    let stem = base.split('.').next().filter(|s| !s.is_empty())?;
    if is_terraform(file) || matches!(stem, "mod" | "index" | "__init__") {
        return parts.next().map(String::from);
    }
    // Rust の根のファイルは、名前では呼ばれない
    (!matches!(base, "lib.rs" | "main.rs")).then(|| stem.to_string())
}

fn dir_of(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(d, _)| d)
}

/// クラスやファイルの名前が出てくるファイルを探す。1 回の収集の間は、結果を使い回す（同じファイルの定義を多く変えても、1 回だけ探す）。
struct Owners<'a> {
    root: &'a Path,
    lang: Lang,
    /// 差分と同じ版の中身（行番号は、この版で数えたもの）
    versions: &'a HashMap<String, String>,
    found: HashMap<String, HashSet<String>>,
}

impl Owners<'_> {
    fn files_mentioning(&mut self, owner: &str) -> HashSet<String> {
        if let Some(files) = self.found.get(owner) {
            return files.clone();
        }
        if self.found.len() >= MAX_OWNER_SEARCHES {
            return HashSet::new();
        }
        // 探せなくても、並び順が変わらないだけ（使用箇所は、落とさない）
        let files: HashSet<String> = grep(self.root, owner, self.lang).unwrap_or_default().into_iter().map(|h| h.file).collect();
        self.found.insert(owner.to_string(), files.clone());
        files
    }

    /// 先に見せるファイル: 変えた定義と同じファイル・同じ Terraform のフォルダ・囲むクラス（無ければモジュール）の名前が出てくるファイル。
    fn closer(&mut self, sites: &[DefSite]) -> Closer {
        let mut c = Closer { files: HashSet::new(), tf_dirs: HashSet::new() };
        for s in sites {
            if is_terraform(&s.file) {
                c.tf_dirs.insert(dir_of(&s.file).to_string());
            }
            // 字下げの無い定義は、クラスの中には無いので、ファイルを読まない
            let class = if s.indent == 0 || is_terraform(&s.file) { None } else { self.versions.get(&s.file).and_then(|t| enclosing_type(t, s)) };
            if let Some(owner) = class.or_else(|| module_name(&s.file)) {
                c.files.insert(s.file.clone());
                c.files.extend(self.files_mentioning(&owner));
            }
        }
        c
    }
}

struct Closer {
    files: HashSet<String>,
    tf_dirs: HashSet<String>,
}

impl Closer {
    fn is_close(&self, file: &str) -> bool {
        self.files.contains(file) || (is_terraform(file) && self.tf_dirs.contains(dir_of(file)))
    }
}

/// 差分で変更した名前の、差分に出ていない使用箇所を集める。
///
/// 1 回目で、どの名前にも、前後つきの使用箇所を入れる。2 回目で、定義を変えた名前の残りを、余った枠に 1 行ずつ入れる
/// （使用箇所の多い名前が枠を独り占めして、ほかの名前が 1 つも見えなくなるのを防ぐ）。
pub fn collect(root: &Path, snap: &Snapshot, limits: &Limits, lang: Lang) -> Related {
    let t = &lang.texts().related;
    let mut rel = Related::default();
    let mut search_failed = false;
    let shown = shown_ranges(&snap.files);
    let mut versions: HashMap<String, String> = HashMap::new();
    for f in snap.files.iter().filter(|f| needs_version(f)) {
        match new_version(root, f, lang) {
            Ok(c) => {
                versions.insert(f.path.clone(), c);
            }
            Err(e) => rel.notes.push(fill(t.version_unread, &[("file", &f.path), ("e", &e)])),
        }
    }
    let mut candidates = names(&snap.files, &versions);
    rarest_first(root, &mut candidates, &shown, limits, lang);
    if candidates.is_empty() {
        rel.notes.push(t.no_names.into());
        return rel;
    }
    // 変数や引数の名前が漏れるのは、ふつうのこと。定義を変えた名前が漏れたときだけ、黙って落とさずに伝える
    rel.not_looked_up = candidates.iter().skip(limits.max_names).filter(|(_, s)| !s.defines.is_empty()).map(|(n, _)| n.clone()).collect();
    if !rel.not_looked_up.is_empty() {
        let (n, max) = (rel.not_looked_up.len().to_string(), limits.max_names.to_string());
        rel.notes.push(fill(t.not_looked_up, &[("n", &n), ("max", &max), ("names", &listed(&rel.not_looked_up))]));
    }
    let mut budget = limits.max_bytes;
    let mut budget_hit = false;
    let mut owners = Owners { root, lang, versions: &versions, found: HashMap::new() };
    // 2 回目に、その行だけを送る使用箇所（`rel.names` の番号と組にする）
    let mut wanted: Vec<(usize, Vec<Hit>)> = Vec::new();

    for (name, seen) in candidates.into_iter().take(limits.max_names) {
        if seen.defines.is_empty() {
            // 自分で変えたものの使う側を、先に全部送る。ほかの名前は、残りの枠を使う
            send_lines(&mut rel, std::mem::take(&mut wanted), &mut budget, &mut budget_hit);
        }
        let why = why(&seen);
        let hits = match grep(root, &name, lang) {
            Ok(h) => h,
            Err(e) => {
                search_failed = true;
                rel.notes.push(fill(t.search_failed, &[("name", &name), ("e", &e)]));
                continue;
            }
        };
        // 差分にすでに出ている範囲・ロックファイル・中身を変えた定義の行そのものは除く
        let mut outside: Vec<Hit> = hits
            .into_iter()
            .filter(|h| {
                is_outside(h, &shown, limits)
                    && !seen.defines.iter().any(|d| d.body_only && d.file == h.file && d.line == h.line)
            })
            .collect();
        outside.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        outside.dedup_by(|a, b| a.file == b.file && a.line == b.line);
        let total = outside.len();
        let mut report = NameReport { name: name.clone(), why, hits: total, status: "sent".into(), shown: Some(0), unreadable: Vec::new() };
        if total == 0 {
            report.status = "none".into();
            rel.names.push(report);
            continue;
        }
        let defines = !seen.defines.is_empty();
        if defines {
            let closer = owners.closer(&seen.defines);
            outside.sort_by_key(|h| !closer.is_close(&h.file)); // 安定な並べ替え（同じ組の中は、ファイル名の順のまま）
        }

        // 先頭から hits_per_name 件までを、ファイルごとにまとめて、前後つきで読む
        let mut by_file: Vec<(&str, Vec<u32>)> = Vec::new();
        for h in outside.iter().take(if budget_hit { 0 } else { limits.hits_per_name }) {
            match by_file.last_mut() {
                Some((lp, ns)) if *lp == h.file => ns.push(h.line),
                _ => by_file.push((&h.file, vec![h.line])),
            }
        }
        let first = rel.snippets.len();
        'files: for (file, lines_hit) in by_file {
            let Some(Some(content)) = carry::read_in_repo(root, file) else {
                report.unreadable.push(file.to_string());
                continue;
            };
            let all: Vec<&str> = content.lines().collect();
            for (s, e) in merge_ranges(lines_hit, limits.context_lines as u32, all.len() as u32) {
                let body = numbered(&all[(s as usize - 1).min(all.len())..(e as usize).min(all.len())], s);
                if body.len() > budget {
                    budget_hit = true;
                    break 'files;
                }
                budget -= body.len();
                rel.snippets.push(Snippet { name: name.clone(), file: file.to_string(), start: s, end: e, text: body });
            }
        }
        // 前後の範囲に入った、ほかの使用箇所も、見せた数に入れる
        let sent = &rel.snippets[first..];
        let rest: Vec<Hit> = outside.into_iter().filter(|h| !sent.iter().any(|s| s.file == h.file && h.line >= s.start && h.line <= s.end)).collect();
        report.shown = Some(total - rest.len());
        if !report.unreadable.is_empty() {
            rel.notes.push(fill(t.unreadable, &[("name", &name), ("files", &report.unreadable.join(", "))]));
        }
        // 定義を変えた名前は、残りの全部。ほかの名前は、読めなくて前後を付けられなかったぶんだけ
        let single: Vec<Hit> = if defines { rest } else { rest.into_iter().filter(|h| report.unreadable.contains(&h.file)).take(limits.hits_per_name).collect() };
        rel.names.push(report);
        if !single.is_empty() {
            wanted.push((rel.names.len() - 1, single));
        }
    }

    send_lines(&mut rel, wanted, &mut budget, &mut budget_hit);
    for r in rel.names.iter_mut().filter(|r| r.status == "sent") {
        let n = r.shown.unwrap_or(0);
        if n < r.hits {
            rel.notes.push(fill(t.partial, &[("name", &r.name), ("total", &r.hits.to_string()), ("shown", &n.to_string())]));
        }
        if n == 0 {
            r.status = "budget".into(); // 使用箇所はあるのに、1 つも入らなかった
        }
    }
    if budget_hit {
        rel.notes.push(fill(t.budget, &[("max", &limits.max_bytes.to_string())]));
    }
    if rel.snippets.is_empty() && rel.lines.is_empty() && !search_failed {
        rel.notes.push(t.none_found.into());
    }
    rel
}

/// 使っている行だけを送る。`wanted` は、`rel.names` の番号と、その使用箇所の組。
fn send_lines(rel: &mut Related, wanted: Vec<(usize, Vec<Hit>)>, budget: &mut usize, budget_hit: &mut bool) {
    for (i, rest) in wanted {
        let report = &mut rel.names[i];
        for h in rest {
            let line = UsageLine { name: report.name.clone(), file: h.file, line: h.line, text: cut(h.text.trim()) };
            let size = usage_line(&line).len();
            if size > *budget {
                *budget_hit = true;
                break;
            }
            *budget -= size;
            rel.lines.push(line);
            report.shown = report.shown.map(|n| n + 1);
        }
    }
}

/// 差分にもう出ている範囲でも、ロックファイルでもない使用箇所か。
fn is_outside(h: &Hit, shown: &HashMap<String, Vec<(u32, u32)>>, limits: &Limits) -> bool {
    let base = h.file.rsplit('/').next().unwrap_or(&h.file);
    !limits.lockfiles.iter().any(|l| l == base) && !shown.get(&h.file).is_some_and(|rs| rs.iter().any(|(s, e)| h.line >= *s && h.line <= *e))
}

/// 定義を変えていない名前を、調べる順に並べ替える: 消した行にだけある名前（使う側が取り残されやすい）→ 使用箇所の少ない名前 →
/// 差分の外では使われていない名前。定義を変えた名前は、これまでどおり先頭のまま。
fn rarest_first(root: &Path, candidates: &mut [(String, Seen)], shown: &HashMap<String, Vec<(u32, u32)>>, limits: &Limits, lang: Lang) {
    let first = candidates.iter().position(|(_, s)| s.defines.is_empty()).unwrap_or(candidates.len());
    let others = &mut candidates[first..];
    if first >= limits.max_names || others.len() < 2 {
        return;
    }
    let names: Vec<&str> = others.iter().take(MAX_COUNTED).map(|(n, _)| n.as_str()).collect();
    // 数えられなくても、順番がこれまでどおりになるだけ（1 つずつ調べるときの失敗は、実行メモに残る）
    // `-e` を並べると、名前の数だけ遅くなるので、1 つの式にまとめる（名前は、英数字と `_` だけ）
    let Ok(hits) = grep_with(root, &["-o", "-E"], &names.join("|"), COUNT_TIMEOUT, lang) else { return };
    let places: HashSet<(&str, &str, u32)> = hits.iter().filter(|h| is_outside(h, shown, limits)).map(|h| (h.text.as_str(), h.file.as_str(), h.line)).collect();
    let mut count: HashMap<String, usize> = HashMap::new();
    for (name, ..) in places {
        *count.entry(name.to_string()).or_default() += 1;
    }
    // 安定な並べ替え（同じ数なら、これまでの点数の順）
    let counted: HashSet<String> = names.iter().map(|n| n.to_string()).collect();
    others.sort_by_key(|(name, s)| match count.get(name) {
        Some(n) => (usize::from(!s.removed || s.added), *n),
        None if !counted.contains(name) => (2, 0), // 多すぎて数えなかった名前
        None => (3, 0),
    });
}

/// 名前の並び。多いときは、先頭だけを出して `…` を付ける。
fn listed(names: &[String]) -> String {
    let more = if names.len() > MAX_LISTED_NAMES { ", …" } else { "" };
    names.iter().take(MAX_LISTED_NAMES).map(String::as_str).collect::<Vec<_>>().join(", ") + more
}

fn usage_line(l: &UsageLine) -> String {
    format!("{}:{} | {}\n", l.file, l.line, l.text)
}

/// プロンプトに入れる、関連コードの節。無ければ空。
/// 差分より**前**に置く（画面の差分タブが、差分をプロンプトの最後から読むため）。
pub fn render(rel: &Related) -> String {
    if rel.snippets.is_empty() && rel.lines.is_empty() && rel.not_looked_up.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "## 関連するコード（差分に出ていない箇所）\n\n\
         差分で変更した名前が、ほかの場所でどう使われているかです。差分と食い違っていないかを見る材料で、**ここにあるコード自体は、レビューの対象ではありません。**\n\
         指摘は、差分に出ている行に付けてください（`evidence` も、差分の行を引用します）。食い違っている場所は、ファイル名と行番号で、`detail` に書いてください。\n",
    );
    if !rel.not_looked_up.is_empty() {
        out.push_str(&format!("\n定義を変えた名前のうち、次の {} 個は、使用箇所を調べていません（使う側が無い、という意味ではありません）: {}\n", rel.not_looked_up.len(), listed(&rel.not_looked_up)));
    }
    for n in &rel.names {
        let snippets: Vec<&Snippet> = rel.snippets.iter().filter(|s| s.name == n.name).collect();
        let lines: String = rel.lines.iter().filter(|l| l.name == n.name).map(usage_line).collect();
        // 上限で 1 つも送れなかった名前も、「使う側が無い」と取り違えないように、数を伝える
        if snippets.is_empty() && lines.is_empty() && n.status != "budget" {
            continue;
        }
        out.push_str(&format!("\n### `{}`（{}）\n", n.name, n.why));
        if let Some(shown) = n.shown.filter(|s| *s < n.hits) {
            out.push_str(&format!("\n使用箇所は全部で {} か所。ここにあるのは {} か所だけです。\n", n.hits, shown));
        }
        if !n.unreadable.is_empty() {
            out.push_str(&format!("\n読めなかったため、前後を付けていないファイル: {}\n", n.unreadable.join(", ")));
        }
        for s in snippets {
            out.push_str(&format!("\n`{}` {}〜{} 行\n~~~~\n{}~~~~\n", s.file, s.start, s.end, s.text));
        }
        if !lines.is_empty() {
            out.push_str(&format!("\nほかの使用箇所（その行だけ）:\n~~~~\n{lines}~~~~\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::{self, FileDiff};

    fn fd(path: &str, text: &str) -> FileDiff {
        FileDiff { path: path.into(), bytes: text.len(), text: text.into() }
    }

    const SIG_DIFF: &str = "diff --git a/lib.js b/lib.js\n--- a/lib.js\n+++ b/lib.js\n@@ -1,4 +1,4 @@\n-export function computeArea(width, height) {\n-  return width * height;\n+export function computeArea(size) {\n+  return size * size;\n }\n const MAX_SIZE = 3;\n";

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C").arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .args(args)
            .status().unwrap().success();
        assert!(ok, "git {args:?}");
    }

    fn repo(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mrcr-related-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        for (p, c) in files {
            if let Some(parent) = Path::new(p).parent() {
                std::fs::create_dir_all(dir.join(parent)).unwrap();
            }
            std::fs::write(dir.join(p), c).unwrap();
        }
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        dir
    }

    fn snap_of(dir: &Path) -> Snapshot {
        snapshot::take(dir.to_str().unwrap()).unwrap()
    }

    #[test]
    fn names_prefer_removed_and_defined_and_skip_keywords_and_short_words() {
        let n = names(&[fd("lib.js", SIG_DIFF)], &HashMap::new());
        let order: Vec<&str> = n.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(order[0], "computeArea", "削除と追加の両方にあり、定義らしい行 → 最優先");
        assert!(order.contains(&"width") && order.contains(&"height") && order.contains(&"size") == false, "size はありふれた語として除く");
        assert!(!order.contains(&"function") && !order.contains(&"export") && !order.contains(&"return"), "キーワードは除く");
        assert!(!order.contains(&"MAX_SIZE"), "変更の無い行（前後）の名前は拾わない");
        let (_, s) = &n[0];
        assert!(s.removed && s.added && s.definition);
        // 短い語・数字だけの語は拾わない
        let n2 = names(&[fd("a.js", "@@ -0,0 +1 @@\n+let a = 1234 + ab;\n")], &HashMap::new());
        assert!(n2.is_empty(), "{n2:?}");
    }

    #[test]
    fn shown_ranges_follow_the_new_side_of_each_hunk() {
        let diff = "diff --git a/a.js b/a.js\n--- a/a.js\n+++ b/a.js\n@@ -1,2 +1,3 @@\n a\n+b\n c\n@@ -50 +60,0 @@\n-x\n@@ -70,2 +80 @@\n-y\n z\n";
        let r = shown_ranges(&[fd("a.js", diff)]);
        assert_eq!(r["a.js"], vec![(1, 3), (80, 80)], "追加が 0 行のハンクは範囲に入れない。行数が省かれていれば 1 行");
    }

    #[test]
    fn grep_lines_parse_even_when_the_content_has_colons() {
        assert_eq!(parse_grep_line("src/a.ts:12:const x = {a: 1};"), Some(Hit { file: "src/a.ts".into(), line: 12, text: "const x = {a: 1};".into() }));
        assert_eq!(parse_grep_line("garbage"), None);
        assert_eq!(parse_grep_line("a:b:c"), None);
    }

    #[test]
    fn ranges_merge_nearby_hits_and_clamp_to_the_file() {
        assert_eq!(merge_ranges(vec![10, 12, 40], 3, 100), vec![(7, 15), (37, 43)]);
        assert_eq!(merge_ranges(vec![1], 3, 5), vec![(1, 4)]);
        assert_eq!(merge_ranges(vec![5, 5], 0, 9), vec![(5, 5)]);
        assert_eq!(merge_ranges(vec![10, 17], 3, 100), vec![(7, 20)], "隣り合う範囲（1 行の隙間もない）はまとめる");
    }

    #[test]
    fn collects_callers_outside_the_diff_with_context_and_line_numbers() {
        let dir = repo("callers", &[
            ("lib.js", "export function computeArea(width, height) {\n  return width * height;\n}\nconst MAX_SIZE = 3;\n"),
            ("main.js", "import { computeArea } from './lib.js';\n\nconst a = computeArea(2, 3);\nconsole.log(a);\n"),
            ("report.js", "// report\nexport const total = computeArea(4, 5) + computeArea(6, 7);\n"),
        ]);
        std::fs::write(dir.join("lib.js"), "export function computeArea(size) {\n  return size * size;\n}\nconst MAX_SIZE = 3;\n").unwrap();
        let snap = snap_of(&dir);
        let rel = collect(&dir, &snap, &Limits::default(), Lang::Ja);

        let files: Vec<&str> = rel.snippets.iter().filter(|s| s.name == "computeArea").map(|s| s.file.as_str()).collect();
        assert_eq!(files, vec!["main.js", "report.js"], "差分に出ているファイル（lib.js）の、差分の範囲内は送らない");
        let main = rel.snippets.iter().find(|s| s.file == "main.js").unwrap();
        assert!(main.text.contains("    3 | const a = computeArea(2, 3);"), "{}", main.text);
        assert_eq!((main.start, main.end), (1, 4), "前後 3 行。ファイルの端で止まる");
        let report = rel.snippets.iter().find(|s| s.file == "report.js").unwrap();
        assert_eq!((report.start, report.end), (1, 2), "同じ行の 2 つの使用箇所は 1 つにまとまる");
        let r = rel.names.iter().find(|n| n.name == "computeArea").unwrap();
        assert_eq!((r.status.as_str(), r.hits), ("sent", 3), "main.js の import と呼び出し、report.js の 1 行（同じ行は 1 つ）: {r:?}");
        assert!(r.why.contains("変更された名前") && r.why.contains("定義らしい行"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn untracked_files_outside_the_diff_are_searched_and_lockfiles_ignored() {
        let dir = repo("untracked", &[
            ("lib.js", "export function computeArea(width, height) {\n  return width * height;\n}\n"),
            ("package-lock.json", "{ \"computeArea\": 1 }\n"),
        ]);
        std::fs::write(dir.join("lib.js"), "export function computeArea(size) {\n  return size * size;\n}\n").unwrap();
        // 小さな未追跡ファイルは、全体が差分に入る（= 差分に出ている）ので、関連コードとしては送らない
        std::fs::write(dir.join("small_user.js"), "const v = computeArea(1, 2);\n").unwrap();
        // 大きすぎて差分から外れた未追跡ファイルは、関連コードとして探す
        let big = format!("const w = computeArea(3, 4);\n{}", "// padding\n".repeat(8_000));
        std::fs::write(dir.join("big_user.js"), big).unwrap();
        let snap = snap_of(&dir);
        assert!(snap.files.iter().any(|f| f.path == "small_user.js") && !snap.files.iter().any(|f| f.path == "big_user.js"));
        let rel = collect(&dir, &snap, &Limits::default(), Lang::Ja);
        let files: Vec<&str> = rel.snippets.iter().map(|s| s.file.as_str()).collect();
        assert!(files.contains(&"big_user.js"), "差分から外れた未追跡ファイルは探す: {files:?}");
        assert!(!files.contains(&"small_user.js"), "差分に全体が出ているファイルは、重ねて送らない: {files:?}");
        assert!(!files.contains(&"package-lock.json"), "ロックファイルは除く: {files:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_used_in_many_places_is_shown_in_part_and_the_total_is_told() {
        // 定義を変えたのではなく、変更した行に、たまたま出てきた名前
        let many: String = (0..60).map(|i| format!("computeArea({i}, 1);\n\n\n\n\n\n\n\n")).collect();
        let files = own(&[("page.js", "render(computeArea(1, 2));\n"), ("calls.js", &many)]);
        let (rel, _) = run_change("common", &files, "page.js", "render(computeArea(1, 3));\n", &Limits::default());
        let r = report(&rel, "computeArea");
        assert_eq!((r.status.as_str(), r.hits, r.shown), ("sent", 60, Some(HITS_PER_NAME)));
        assert!(rel.notes.iter().any(|n| n.contains("computeArea") && n.contains("60")), "{:?}", rel.notes);
    }

    #[test]
    fn names_that_only_appear_on_the_changed_line_are_looked_up_from_the_rarest() {
        let files = own(&[
            ("page.js", "render(1);\n"),
            ("calls.js", &"oftenUsedLongName(1);\n".repeat(60)),
            ("some.js", &"sometimes(1);\n".repeat(5)),
            ("rare.js", "rareOne(1);\n"),
        ]);
        let (rel, _) = run_change("rarest", &files, "page.js", "render(oftenUsedLongName, unusedElsewhere, sometimes, rareOne);\n", &Limits { max_names: 3, ..Limits::default() });
        let order: Vec<&str> = rel.names.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(order, ["rareOne", "sometimes", "oftenUsedLongName"], "外で使われていない名前は、最後");
    }

    #[test]
    fn a_name_that_was_only_removed_comes_before_rarer_names() {
        let files = own(&[("page.js", "render(user.nickName);\n"), ("calls.js", &"show(user.nickName);\n".repeat(50)), ("rare.js", "rareOne(1);\n")]);
        let (rel, _) = run_change("removed", &files, "page.js", "render(user.rareOne);\n", &Limits::default());
        assert_eq!(rel.names[0].name, "nickName", "{:?}", rel.names);
    }

    #[test]
    fn users_of_what_was_changed_take_the_budget_before_other_names() {
        let mut files = own(&[("price.ts", "export function getPrice(sku) {\n  return roundUp(sku);\n}\n"), ("round.ts", &"// before\n// before\nroundUp(1);\n// after\n// after\n// after\n// after\n".repeat(60))]);
        files.extend((0..60).map(|i| (format!("u{i:03}.ts"), format!("getPrice(\"sku{i:03}\");\n"))));
        let (rel, _) = run_change("budget-order", &files, "price.ts", "export function getPrice(sku, tax) {\n  return roundUp(sku, tax);\n}\n", &Limits { max_bytes: 2_600, ..Limits::default() });
        assert_eq!(report(&rel, "getPrice").shown, Some(60), "{:?}", rel.notes);
        assert!(report(&rel, "roundUp").shown < Some(6), "この試験は、枠が足りないときのもの");
    }

    #[test]
    fn limits_cap_hits_per_name_bytes_and_names() {
        let calls: String = (0..30).map(|i| format!("const v{i} = computeArea({i}, 1);\n\n\n\n\n\n\n\n\n")).collect();
        let dir = repo("limits", &[
            ("lib.js", "export function computeArea(width, height) {\n  return width * height;\n}\n"),
            ("calls.js", &calls),
        ]);
        std::fs::write(dir.join("lib.js"), "export function computeArea(size) {\n  return size * size;\n}\n").unwrap();
        let snap = snap_of(&dir);
        // 1 つの名前あたり 2 件まで（離れているので、別々の範囲）
        let rel = collect(&dir, &snap, &Limits { hits_per_name: 2, ..Limits::default() }, Lang::Ja);
        assert_eq!(rel.snippets.iter().filter(|s| s.name == "computeArea").count(), 2);
        // 合計の上限が小さければ、送らず、理由を残す
        let tiny = collect(&dir, &snap, &Limits { max_bytes: 20, ..Limits::default() }, Lang::Ja);
        assert!(tiny.snippets.is_empty());
        assert!(tiny.notes.iter().any(|n| n.contains("上限（20 バイト）")), "{:?}", tiny.notes);
        assert!(tiny.names.iter().any(|n| n.status == "budget"), "{:?}", tiny.names);
        // 名前の数
        let one = collect(&dir, &snap, &Limits { max_names: 1, ..Limits::default() }, Lang::Ja);
        assert_eq!(one.names.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_used_nowhere_else_is_reported_as_none() {
        let dir = repo("none", &[("lib.js", "export function onlyHere(a) {\n  return a;\n}\n")]);
        std::fs::write(dir.join("lib.js"), "export function onlyHere(a, b) {\n  return a + b;\n}\n").unwrap();
        let rel = collect(&dir, &snap_of(&dir), &Limits::default(), Lang::Ja);
        assert!(rel.snippets.is_empty());
        assert_eq!(rel.names.iter().find(|n| n.name == "onlyHere").unwrap().status, "none");
        assert!(rel.notes.iter().any(|n| n.contains("見つかりませんでした")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn render_puts_each_name_under_its_own_heading_and_is_empty_without_snippets() {
        assert_eq!(render(&Related::default()), "");
        let rel = Related {
            names: vec![NameReport { name: "computeArea".into(), why: "差分で削除された名前".into(), hits: 2, status: "sent".into(), shown: Some(2), unreadable: vec![] }],
            snippets: vec![
                Snippet { name: "computeArea".into(), file: "main.js".into(), start: 1, end: 3, text: "    1 | a\n".into() },
                Snippet { name: "computeArea".into(), file: "report.js".into(), start: 4, end: 6, text: "    4 | b\n".into() },
            ],
            ..Related::default()
        };
        let t = render(&rel);
        assert!(t.starts_with("## 関連するコード（差分に出ていない箇所）"));
        assert!(t.contains("ここにあるコード自体は、レビューの対象ではありません"));
        assert_eq!(t.matches("### `computeArea`（差分で削除された名前）").count(), 1, "名前の見出しは 1 回だけ");
        assert!(t.contains("`main.js` 1〜3 行\n~~~~\n    1 | a\n~~~~"));
        assert!(t.contains("`report.js` 4〜6 行"));
    }

    // ── 定義を変えた名前は、使う側を全部見せる ───────────────────────────────

    /// 作ったリポジトリの 1 ファイルを変えて、集めた結果と、プロンプトに入る文を返す。
    fn run_change(tag: &str, files: &[(String, String)], path: &str, after: &str, limits: &Limits) -> (Related, String) {
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, c)| (p.as_str(), c.as_str())).collect();
        let dir = repo(tag, &refs);
        std::fs::write(dir.join(path), after).unwrap();
        let rel = collect(&dir, &snap_of(&dir), limits, Lang::Ja);
        let text = render(&rel);
        let _ = std::fs::remove_dir_all(&dir);
        (rel, text)
    }

    fn own(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files.iter().map(|(p, c)| (p.to_string(), c.to_string())).collect()
    }

    fn report<'a>(rel: &'a Related, name: &str) -> &'a NameReport {
        rel.names.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("{name} を調べていない: {:?}", rel.names))
    }

    /// 使う側 `n` ファイル（1 ファイルに 1 か所。`sku000` のように見分けられる）の、どれがプロンプトに無いか。
    fn missing(text: &str, n: usize) -> Vec<usize> {
        (0..n).filter(|i| !text.contains(&format!("sku{i:03}")) || !text.contains(&format!("u{i:03}"))).collect()
    }

    #[test]
    fn every_caller_of_a_changed_typescript_definition_is_shown() {
        for n in [5, 20, 40, 41, 50, 100, 200] {
            let mut files = own(&[("price.ts", "export function getPrice(sku: string) {\n  return 1;\n}\n")]);
            files.extend((0..n).map(|i| (format!("u{i:03}.ts"), format!("// user\nconst v = getPrice(\"sku{i:03}\");\n"))));
            let (rel, text) = run_change("all-ts", &files, "price.ts", "export function getPrice(sku: string, tax: number) {\n  return 1;\n}\n", &Limits::default());
            assert_eq!(missing(&text, n), Vec::<usize>::new(), "{n} か所のうち、見せていない場所がある");
            assert_eq!((report(&rel, "getPrice").status.as_str(), report(&rel, "getPrice").hits), ("sent", n));
            assert!(!text.contains("使用箇所は全部で"), "全部見せたときは、一部だけとは書かない");
            assert_eq!(text.matches("    1 | // user").count(), n.min(HITS_PER_NAME), "前後つきは、最初の 6 か所");
        }
    }

    #[test]
    fn every_caller_of_a_changed_python_definition_is_shown_but_not_every_use_of_its_parameters() {
        for n in [5, 41, 200] {
            let mut files = own(&[("price.py", "def get_price(sku, region):\n    return 1\n")]);
            files.extend((0..n).map(|i| (format!("u{i:03}.py"), format!("# user\nv = get_price(\"sku{i:03}\", 1)\n"))));
            files.push(("areas.py".into(), "region = 1\n".repeat(60)));
            let (rel, text) = run_change("all-py", &files, "price.py", "def get_price(sku, region, tax):\n    return 1\n", &Limits::default());
            assert_eq!(missing(&text, n), Vec::<usize>::new(), "{n} か所のうち、見せていない場所がある");
            assert!(report(&rel, "region").shown < Some(60), "引数の名前は、定義の行にあっても、全部は見せない");
        }
    }

    #[test]
    fn one_huge_name_does_not_crowd_out_the_others_and_a_partial_list_says_so() {
        let before = "def huge_name(a):\n    return a\n\n\ndef tiny_name(a):\n    return a\n";
        let mut files = own(&[("lib_x.py", before), ("tiny_user.py", "x = 0\ny = tiny_name(5)\n")]);
        files.extend((0..30).map(|i| (format!("h{i:02}.py"), (0..100).map(|k| format!("v{k} = huge_name({k})\n")).collect())));
        let limits = Limits { max_bytes: 8_000, ..Limits::default() };
        let (rel, text) = run_change("huge", &files, "lib_x.py", &before.replace("(a):", "(a, b):"), &limits);
        assert_eq!(report(&rel, "huge_name").hits, 3_000);
        assert!(text.contains("    2 | y = tiny_name(5)"), "ほかの名前にも、前後つきの場所が入る\n{text}");
        assert!(text.contains("    1 | v0 = huge_name(0)"));
        assert_eq!(text.matches("使用箇所は全部で").count(), 1, "一部だけの名前（huge_name）にだけ書く");
        // 伝えた数が、実際に載せた行の数と同じで、同じ場所を 2 回載せていない
        let mut placed: Vec<String> = Vec::new();
        let mut file = String::new();
        for l in text.lines() {
            if let Some((f, _)) = l.strip_prefix('`').and_then(|r| r.split_once('`')) {
                file = f.to_string();
            } else if l.contains("= huge_name(") {
                let head = l.split(" | ").next().unwrap().trim();
                placed.push(if head.contains(':') { head.to_string() } else { format!("{file}:{head}") });
            }
        }
        let n = placed.len();
        assert!(text.contains(&format!("使用箇所は全部で 3000 か所。ここにあるのは {n} か所だけです。")), "載せたのは {n} か所\n{text}");
        assert_eq!(report(&rel, "huge_name").shown, Some(n));
        assert_eq!(placed.iter().collect::<HashSet<_>>().len(), n, "同じ場所を 2 回載せている: {placed:?}");
        assert!(text.len() < 8_000 + 2_000, "合計の上限を守る（見出しのぶんは除く）: {}", text.len());
        assert!(rel.notes.iter().any(|n| n.contains("huge_name") && n.contains("3000 か所")), "利用者にも知らせる: {:?}", rel.notes);
    }

    #[test]
    fn files_that_mention_the_enclosing_class_come_first_and_the_rest_is_kept() {
        let filler: String = (0..12).map(|i| format!("    def step_{i}(self):\n        return {i}\n\n")).collect();
        let cart = format!("class Cart:\n{filler}    def save(self):\n        return 1\n");
        let files = own(&[
            ("cart.py", &cart),
            ("a_user.py", "class User:\n    def save(self):\n        return 2\n"),
            ("m_checkout.py", "def checkout(c):\n    c.save()\n"),
            ("z_shop.py", "from shop import Cart\n\nCart().save()\n"),
        ]);
        let (_, text) = run_change("class", &files, "cart.py", &cart.replace("def save(self)", "def save(self, now)"), &Limits::default());
        let at = |f: &str| text.find(&format!("`{f}`")).unwrap_or_else(|| panic!("{f} が無い\n{text}"));
        assert!(at("z_shop.py") < at("a_user.py") && at("z_shop.py") < at("m_checkout.py"), "{text}");
    }

    #[test]
    fn without_a_class_files_that_mention_the_module_come_first() {
        let files = own(&[
            ("src/byok.rs", "pub fn save(dir: u8) -> u8 {\n    dir\n}\n"),
            ("src/a.rs", "fn x() {\n    settings::save(1);\n}\n"),
            ("src/z.rs", "fn y() {\n    byok::save(1);\n}\n"),
        ]);
        let (_, text) = run_change("module", &files, "src/byok.rs", "pub fn save(dir: u8, c: u8) -> u8 {\n    dir\n}\n", &Limits::default());
        let at = |f: &str| text.find(&format!("`{f}`")).unwrap_or_else(|| panic!("{f} が無い\n{text}"));
        assert!(at("src/z.rs") < at("src/a.rs"), "{text}");
    }

    #[test]
    fn terraform_renames_show_every_user_but_not_every_use_of_the_resource_type() {
        for n in [5, 41, 50] {
            let var = "variable \"subnet_group\" {\n  type = string\n}\n";
            let mut files = own(&[("modules/db/main.tf", var)]);
            files.extend((0..n).map(|i| (format!("u{i:03}/use.tf"), format!("module \"m\" {{\n  subnet_group = \"sku{i:03}\"\n}}\n"))));
            let (_, text) = run_change("tf-var", &files, "modules/db/main.tf", &var.replace("subnet_group", "subnet_name"), &Limits::default());
            assert_eq!(missing(&text, n), Vec::<usize>::new(), "variable: {n} ファイル");

            let res = "resource \"aws_db_instance\" \"orders\" {\n  port = 5432\n}\n";
            let mut files = own(&[("main.tf", res)]);
            files.extend((0..n).map(|i| (format!("u{i:03}.tf"), format!("output \"sku{i:03}\" {{\n  value = aws_db_instance.orders.port\n}}\n"))));
            // 1 行だけの表示には output の名前が出ないので、ファイル名で見る
            let (rel, text) = run_change("tf-res", &files, "main.tf", &res.replace("orders", "orders_db"), &Limits::default());
            let absent: Vec<usize> = (0..n).filter(|i| !text.contains(&format!("u{i:03}.tf"))).collect();
            assert_eq!(absent, Vec::<usize>::new(), "resource: {n} ファイル");
            let common = report(&rel, "aws_db_instance");
            assert!(common.hits == n && common.shown <= Some(HITS_PER_NAME), "{common:?}");
        }
    }

    #[test]
    fn terraform_users_in_the_same_folder_or_naming_the_folder_come_first() {
        let var = "variable \"subnet_group\" {\n  type = string\n}\n";
        let files = own(&[
            ("modules/db/main.tf", var),
            ("modules/db/zz.tf", "locals {\n  g = var.subnet_group\n}\n"),
            ("envs/a/use.tf", "module \"cache\" {\n  source = \"../../modules/cache\"\n  subnet_group = 1\n}\n"),
            ("envs/z/use.tf", "module \"m\" {\n  source = \"../../modules/db\"\n  subnet_group = 1\n}\n"),
        ]);
        let (_, text) = run_change("tf-order", &files, "modules/db/main.tf", &var.replace("subnet_group", "subnet_name"), &Limits::default());
        let at = |f: &str| text.find(&format!("`{f}`")).unwrap_or_else(|| panic!("{f} が無い\n{text}"));
        assert!(at("envs/z/use.tf") < at("envs/a/use.tf") && at("modules/db/zz.tf") < at("envs/a/use.tf"), "{text}");
    }

    #[test]
    fn defined_name_takes_only_the_name_being_defined() {
        for (path, line, want) in [
            ("a.ts", "export function getPrice(sku: string) {", Some("getPrice")),
            ("a.ts", "export default async function* walk_all(x) {", Some("walk_all")),
            ("a.ts", "export const uploadLimits = {", Some("uploadLimits")),
            ("a.ts", "  const total = getPrice(sku)", None),
            ("a.ts", "const { a, b } = load()", None),
            ("a.ts", "export type OrderStatus = 'a'", Some("OrderStatus")),
            ("a.ts", "  type: string;", None),
            ("a.ts", "return function named() {", None),
            ("a.py", "    async def get_price(self, region):", Some("get_price")),
            ("a.py", "    def __init__(self):", Some("__init__")),
            ("a.c", "static PyObject *get_price(PyObject *self) {", Some("get_price")),
            ("a.cpp", "static std::vector<int> price_list(int n) {", Some("price_list")),
            ("a.c", "static const int MAX_PRICE = 5;", Some("MAX_PRICE")),
            ("a.c", "const char *price_names[] = {", Some("price_names")),
            ("a.c", "static struct price *make_price(int n) {", Some("make_price")),
            ("a.c", "struct price *find_price(int n) {", Some("find_price")),
            ("a.h", "struct price {", Some("price")),
            ("a.hpp", "class Cart final : public Base {", Some("Cart")),
            ("a.c", "static PyObject *(*handler)(int);", None),
            ("a.go", "const MaxPrice int = 5", Some("MaxPrice")),
            ("a.rs", "pub const MAX_PRICE: u8 = 5;", Some("MAX_PRICE")),
            ("a.kt", "const val MAX_PRICE: Int = 5", Some("MAX_PRICE")),
            ("a.rs", "    pub(crate) const fn limit_of(x: u8) -> u8 {", Some("limit_of")),
            ("a.rs", "pub static mut COUNTER_X: u8 = 0;", Some("COUNTER_X")),
            ("a.rs", "pub unsafe extern \"C\" fn hook_it() {", Some("hook_it")),
            ("a.go", "func (c *Cart) Save(now int) error {", Some("Save")),
            ("a.tf", "variable \"subnet_group\" {", Some("subnet_group")),
            ("a.tf", "resource \"aws_db_instance\" \"orders\" {", Some("orders")),
            ("a.tf", "  type = string", None),
            ("a.tf", "  module = \"x\"", None),
            ("README.md", "type something here", None),
        ] {
            assert_eq!(defined_name(path, line), want, "{path}: {line}");
        }
    }

    #[test]
    fn the_enclosing_type_and_the_module_name_are_found() {
        let rust = "struct A;\n\nimpl<T: Into<u8>> fmt::Display for store::Cart<T> {\n    fn x() {}\n\n    fn save() {}\n}\nfn save() {}\n";
        let at = |line, indent| enclosing_type(rust, &DefSite { file: "a.rs".into(), line, indent, body_only: false });
        assert_eq!(at(6, 4).as_deref(), Some("Cart"));
        assert_eq!(at(8, 0), None, "ファイル直下の関数を、上の impl の中と取り違えない");
        assert_eq!(type_name("impl<T> Cart<T> {"), Some("Cart"));
        assert_eq!(type_name("export abstract class Cart extends Base {"), Some("Cart"));
        assert_eq!(type_name("    # the class name"), None);
        for (f, want) in [("src/byok.rs", Some("byok")), ("src/user/mod.rs", Some("user")), ("ui/index.ts", Some("ui")), ("m/db/main.tf", Some("db")), ("main.tf", None), ("src/lib.rs", None), ("a/user-card.tsx", Some("user-card"))] {
            assert_eq!(module_name(f).as_deref(), want, "{f}");
        }
    }

    #[test]
    fn records_saved_before_the_new_fields_can_still_be_read() {
        let old = r#"{"names":[{"name":"a","why":"w","hits":3,"status":"sent"}],"snippets":[],"notes":[]}"#;
        let r: Related = serde_json::from_str(old).unwrap();
        assert_eq!((r.names[0].shown, r.lines.len()), (None, 0));
    }

    #[test]
    fn a_definition_that_was_only_added_does_not_send_every_namesake() {
        let files = own(&[("new.js", "// 空\n"), ("calls.js", &"formatLabel(1);\n".repeat(60))]);
        let (rel, _) = run_change("added", &files, "new.js", "// 空\nexport function formatLabel(a) {\n  return a;\n}\n", &Limits::default());
        assert!(report(&rel, "formatLabel").shown < Some(60));
        assert!(rel.lines.is_empty(), "{:?}", rel.lines);
    }

    #[test]
    fn a_usage_whose_surroundings_do_not_fit_is_sent_as_a_single_line() {
        let long = format!("// {}\n", "x".repeat(100));
        let user = format!("{long}{long}{long}getPrice(1);\n{long}{long}{long}");
        let files = own(&[("price.js", "export function getPrice(sku) {\n  return 1;\n}\n"), ("user.js", &user)]);
        let (rel, text) = run_change("single", &files, "price.js", "export function getPrice(sku, tax) {\n  return 1;\n}\n", &Limits { max_bytes: 200, ..Limits::default() });
        assert_eq!((rel.snippets.len(), rel.lines.len()), (0, 1));
        assert_eq!((report(&rel, "getPrice").status.as_str(), report(&rel, "getPrice").shown), ("sent", Some(1)));
        assert!(text.contains("user.js:4 | getPrice(1);"), "{text}");
    }

    #[test]
    fn a_name_that_did_not_fit_at_all_is_still_told_to_the_model() {
        let named = |name: &str, hits, status: &str, shown| NameReport { name: name.into(), why: "w".into(), hits, status: status.into(), shown: Some(shown), unreadable: vec![] };
        let rel = Related {
            names: vec![named("sentName", 1, "sent", 1), named("lostName", 5, "budget", 0), named("unusedName", 0, "none", 0)],
            snippets: vec![Snippet { name: "sentName".into(), file: "a.js".into(), start: 1, end: 1, text: "    1 | sentName()\n".into() }],
            ..Related::default()
        };
        let text = render(&rel);
        let lost = text.split("### `lostName`").nth(1).unwrap_or_else(|| panic!("見出しが無い\n{text}"));
        assert!(lost.contains("使用箇所は全部で 5 か所。ここにあるのは 0 か所だけです。"), "{text}");
        assert_eq!(text.matches("使用箇所は全部で").count(), 1);
        assert!(!text.contains("unusedName"));
    }

    #[test]
    fn a_name_that_was_not_redefined_also_says_when_only_some_usages_are_shown() {
        let mut files = own(&[("page.js", "draw(computeArea(1, 2));\n")]);
        files.extend((0..20).map(|i| (format!("u{i:02}.js"), "computeArea(3, 4);\n".to_string())));
        let (rel, text) = run_change("cut", &files, "page.js", "draw(computeArea(1, 3));\n", &Limits::default());
        assert!(text.contains("使用箇所は全部で 20 か所。ここにあるのは 6 か所だけです。"), "{text}");
        assert!(rel.lines.is_empty(), "定義を変えていない名前は、残りを送らない");
        assert!(rel.notes.iter().any(|n| n.contains("computeArea") && n.contains("20 か所") && n.contains("6 か所だけ")), "利用者にも知らせる: {:?}", rel.notes);
    }

    #[test]
    fn usages_in_a_file_too_big_to_read_are_sent_as_lines_and_the_file_is_named() {
        let big = format!("computeArea(3, 4);\n{}", format!("// {}\n", "p".repeat(96)).repeat(21_000));
        let files = own(&[("page.js", "draw(computeArea(1, 2));\n"), ("big.js", &big)]);
        let (rel, text) = run_change("unreadable", &files, "page.js", "draw(computeArea(1, 3));\n", &Limits::default());
        let r = report(&rel, "computeArea");
        assert_eq!((r.status.as_str(), r.hits, r.shown), ("sent", 1, Some(1)), "「使用箇所なし」にしない");
        assert!(text.contains("big.js:1 | computeArea(3, 4);") && text.contains("前後を付けていないファイル: big.js"), "{text}");
        assert!(rel.notes.iter().any(|n| n.contains("computeArea") && n.contains("big.js")), "{:?}", rel.notes);
    }

    #[test]
    fn owner_searches_are_reused_and_capped() {
        let dir = repo("owners", &[("shop.py", "x = 1\n"), ("user.py", "import shop\n")]);
        let mut o = Owners { root: &dir, lang: Lang::Ja, versions: &HashMap::new(), found: HashMap::new() };
        let site = |file: String| DefSite { file, line: 1, indent: 0, body_only: false };
        for _ in 0..30 {
            assert!(o.closer(&[site("shop.py".into())]).is_close("user.py"));
        }
        assert_eq!(o.found.len(), 1, "同じ名前は 1 回だけ探す");
        let many: Vec<DefSite> = (0..50).map(|i| site(format!("m{i}.py"))).collect();
        let c = o.closer(&many);
        assert_eq!(o.found.len(), MAX_OWNER_SEARCHES);
        assert!(c.is_close("m49.py"), "探さなかったぶんも、定義と同じファイルは先に見せる");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 定義を `n` 個変え、`used` なら使う側も持つ。変えた行には、定義ではない名前も多く出てくる。
    fn change_many(tag: &str, n: usize, used: bool) -> (Related, String) {
        let before: String = (0..n).map(|i| format!("def calc_{i:02}(first_{i}, second_{i}):\n    return 1\n\n")).collect();
        let user: String = if used { (0..n).map(|i| format!("calc_{i:02}(1, 2)\n")).collect() } else { "x = 1\n".into() };
        run_change(tag, &own(&[("calc.py", &before), ("user.py", &user)]), "calc.py", &before.replace("):", ", tax):"), &Limits::default())
    }

    #[test]
    fn redefined_names_beyond_the_limit_are_named_to_the_user_and_the_model() {
        let (rel, text) = change_many("beyond", 15, true);
        assert!(rel.names.iter().all(|n| n.name.starts_with("calc_")), "定義を変えた名前から先に調べる: {:?}", rel.names);
        let told: Vec<&String> = rel.notes.iter().filter(|n| n.contains("調べていません")).collect();
        assert_eq!(told.len(), 1, "{:?}", rel.notes);
        for left in ["calc_12", "calc_13", "calc_14"] {
            assert!(told[0].contains(left) && text.contains(left), "{left} が伝わっていない: {told:?}\n{text}");
        }
        assert!(told[0].contains("3 個") && told[0].contains("12 個"), "{told:?}");
        // 使う側が 1 つも見つからなくても、AI に「使う側が無い」と思わせない
        assert!(change_many("beyond-unused", 15, false).1.contains("calc_14"));
    }

    #[test]
    fn nothing_is_said_when_every_redefined_name_was_looked_up() {
        let (rel, text) = change_many("within", 12, true);
        assert_eq!(rel.names.len(), 12);
        assert!(!text.contains("調べていません") && !rel.notes.iter().any(|n| n.contains("調べていません")), "引数などの名前が漏れただけなら、伝えない: {:?}", rel.notes);
    }

    #[test]
    fn a_long_list_of_names_not_looked_up_is_shortened_but_keeps_the_count() {
        let (rel, _) = change_many("long", 40, true);
        let told = rel.notes.iter().find(|n| n.contains("調べていません")).unwrap();
        assert!(told.contains("28 個") && told.contains("calc_21") && !told.contains("calc_22") && told.contains('…'), "{told}");
        assert_eq!(rel.not_looked_up.len(), 28, "記録には全部残す");
    }

    // ── 中身だけを変えた定義も、使う側を見せる ─────────────────────────────

    const FILL_TS: &str = "  step();\n  step();\n  step();\n  step();\n  step();\n";
    const FILL_PY: &str = "    step()\n    step()\n    step()\n    step()\n    step()\n";

    /// 中身だけを変え、使う側 `user` が AI に渡るか。
    fn body_change(tag: &str, file: &str, before: &str, (from, to): (&str, &str), user: (&str, &str)) -> (Related, String) {
        assert!(before.contains(from), "{tag}");
        // 置き場の名前が、ほかのテストと重なると、同時に走ったときに、互いのフォルダを消してしまう
        run_change(&format!("inside-{tag}"), &own(&[(file, before), user]), file, &before.replace(from, to), &Limits::default())
    }

    #[test]
    fn changing_only_the_inside_of_a_definition_still_shows_its_users() {
        let ts_fn = format!("export function getPrice(sku: string): number {{\n{FILL_TS}  return 100;\n}}\n");
        let ts_multi = format!("export function getPrice(\n  sku: string,\n  region: string,\n): number {{\n{FILL_TS}  return 100;\n}}\n");
        let ts_enum = "export enum OrderStatus {\n  A1,\n  A2,\n  A3,\n  A4,\n  A5,\n  Paid,\n}\n";
        let ts_const = "export const uploadLimits = {\n  a1: 1,\n  a2: 1,\n  a3: 1,\n  a4: 1,\n  seconds: 30,\n};\n";
        let ts_method = format!("export class Cart {{\n  other() {{\n    return 1;\n  }}\n\n  totalPrice(sku: string): number {{\n{}    return 100;\n  }}\n}}\n", FILL_TS.replace("  ", "    "));
        let py_fn = format!("def get_price(\n    sku,\n):\n{FILL_PY}    return 100\n");
        let py_enum = "class OrderStatus(Enum):\n    A1 = 1\n    A2 = 2\n    A3 = 3\n    A4 = 4\n    PAID = 9\n";
        let py_const = "UPLOAD_LIMITS = {\n    \"a1\": 1,\n    \"a2\": 1,\n    \"a3\": 1,\n    \"a4\": 1,\n    \"seconds\": 30,\n}\n";
        let rs_fn = "pub fn get_price<T>(sku: T) -> u32\nwhere\n    T: Copy,\n{\n    step();\n    step();\n    step();\n    step();\n    100\n}\n";
        let c_fn = "static int\nother(void)\n{\n    return 1;\n}\n\nint get_price(int sku)\n{\n    step();\n    step();\n    step();\n#ifdef X\n    step();\n#endif\n    return 100;\n}\n";
        for (tag, want, file, before, change, user) in [
            ("ts-fn", "getPrice", "a.ts", ts_fn.as_str(), ("return 100", "return 10000"), ("user.ts", "show(getPrice(1));\n")),
            ("ts-multi", "getPrice", "a.ts", &ts_multi, ("return 100", "return 10000"), ("user.ts", "show(getPrice(1));\n")),
            ("ts-enum", "OrderStatus", "a.ts", ts_enum, ("  Paid,\n", "  Paid,\n  Refunded,\n"), ("user.ts", "switch (x as OrderStatus) {}\n")),
            ("ts-const", "uploadLimits", "a.ts", ts_const, ("seconds: 30", "seconds: 30000"), ("user.ts", "wait(uploadLimits);\n")),
            ("ts-method", "totalPrice", "a.ts", &ts_method, ("return 100", "return 10000"), ("user.ts", "show(cart.totalPrice(1));\n")),
            ("py-fn", "get_price", "a.py", &py_fn, ("return 100", "return 10000"), ("user.py", "show(get_price(1))\n")),
            ("py-enum", "OrderStatus", "a.py", py_enum, ("    PAID = 9\n", "    PAID = 9\n    REFUNDED = 10\n"), ("user.py", "if x == OrderStatus.A1: pass\n")),
            ("py-const", "UPLOAD_LIMITS", "a.py", py_const, ("30", "30000"), ("user.py", "wait(UPLOAD_LIMITS)\n")),
            ("rs-fn", "get_price", "a.rs", rs_fn, ("    100\n", "    10000\n"), ("user.rs", "fn x() { show(get_price(1)); }\n")),
            ("c-fn", "get_price", "a.c", c_fn, ("return 100", "return 10000"), ("user.c", "void x(void) { show(get_price(1)); }\n")),
            ("tf-var", "subnet_group", "m/v.tf", "variable \"subnet_group\" {\n  a = 1\n  b = 1\n  c = 1\n  d = 1\n  default = \"x\"\n}\n", ("\"x\"", "\"y\""), ("e/user.tf", "module \"m\" {\n  subnet_group = 1\n}\n")),
            ("tf-res", "orders", "v.tf", "resource \"aws_db_instance\" \"orders\" {\n  a = 1\n  b = 1\n  c = 1\n  d = 1\n  port = 5432\n}\n", ("5432", "6432"), ("user.tf", "output \"x\" {\n  value = aws_db_instance.orders.id\n}\n")),
            // 行を消しただけ
            ("deleted", "get_price", "a.py", &py_fn, ("    step()\n    return 100\n", "    return 100\n"), ("user.py", "show(get_price(1))\n")),
        ] {
            let (rel, text) = body_change(tag, file, before, change, user);
            assert_eq!(report(&rel, want).why, "中身が変更された定義", "{tag}");
            assert!(text.contains(&format!("`{}`", user.0)), "{tag}: 使う側が渡っていない\n{text}");
        }
    }

    #[test]
    fn a_common_name_whose_inside_changed_is_shown_in_full_with_its_module_first() {
        let byok = format!("pub fn save(dir: u8) -> u8 {{\n{}    dir\n}}\n", "    step();\n".repeat(6));
        let mut files = own(&[("src/byok.rs", &byok), ("src/z.rs", "fn y() {\n    byok::save(1);\n}\n")]);
        files.extend((0..60).map(|i| (format!("src/a{i:02}.rs"), "fn x() {\n    settings::save(1);\n}\n".to_string())));
        let (rel, text) = run_change("body-save", &files, "src/byok.rs", &byok.replace("    dir\n", "    dir + 1\n"), &Limits::default());
        assert_eq!((report(&rel, "save").hits, report(&rel, "save").shown), (61, Some(61)), "定義の行そのものは、使用箇所に数えない");
        assert!(report(&rel, "save").why.contains("中身が変更された定義"));
        assert!(text.find("`src/z.rs`").unwrap() < text.find("src/a00.rs").unwrap(), "{text}");
    }

    #[test]
    fn the_enclosing_name_is_looked_up_before_the_many_names_on_the_changed_line() {
        let before = format!("def get_price(sku):\n{FILL_PY}    return old_name\n");
        let many: Vec<String> = (0..30).map(|i| format!("some_quite_long_name_{i:02}")).collect();
        let (rel, _) = body_change("body-many", "a.py", &before, ("old_name", &many.join(" + ")), ("user.py", "show(get_price(1))\n"));
        assert_eq!(rel.names[0].name, "get_price", "{:?}", rel.names);
    }

    #[test]
    fn an_old_commit_is_read_at_its_own_version_not_from_the_working_tree() {
        let before = format!("def get_price(sku):\n{FILL_PY}    return 100\n");
        let dir = repo("body-commit", &[("a.py", &before), ("user.py", "show(get_price(1))\n")]);
        std::fs::write(dir.join("a.py"), before.replace("100", "10000")).unwrap();
        git(&dir, &["commit", "-qam", "change"]);
        // そのあとで、作業ツリーの行がずれた
        std::fs::write(dir.join("a.py"), format!("{}{}", "def unrelated_thing():\n    pass\n\n\n".repeat(5), before)).unwrap();
        let snap = snapshot::take_commit(dir.to_str().unwrap(), &snapshot::Limits::default(), "HEAD").unwrap();
        let rel = collect(&dir, &snap, &Limits::default(), Lang::Ja);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(rel.names.iter().any(|n| n.name == "get_price") && !rel.names.iter().any(|n| n.name == "unrelated_thing"), "{:?}", rel.names);
        assert!(rel.snippets.iter().any(|s| s.name == "get_price" && s.file == "user.py"));
    }

    #[test]
    fn names_that_give_no_clue_about_users_are_not_added() {
        let looked = |tag: &str, file: &str, before: &str, change: (&str, &str)| -> Vec<String> { body_change(tag, file, before, change, ("user.txt", "x\n")).0.names.into_iter().map(|n| n.name).collect() };
        let has = |v: &[String], n: &str| v.iter().any(|x| x == n);
        let new_fn = looked("n-new", "a.py", "x = 1\n", ("x = 1\n", "x = 1\n\n\ndef brand_new(a):\n    return a\n"));
        assert_eq!(new_fn, ["brand_new"], "足しただけの関数は、変えた行の名前としてだけ拾う");
        let comment = looked("n-comment", "a.py", &format!("def get_price(sku):\n{FILL_PY}    # old words\n    return 1\n"), ("old words", "new words"));
        assert!(!has(&comment, "get_price"), "コメントだけの変更: {comment:?}");
        let test = looked("n-test", "a.rs", "#[test]\nfn price_is_right() {\n    step();\n    step();\n    step();\n    step();\n    check(1);\n}\n", ("check(1)", "check(2)"));
        assert!(!has(&test, "price_is_right"), "テストの関数は、どこからも呼ばれない: {test:?}");
        let call = looked("n-call", "a.ts", "describeThing(\"x\", () => {\n  step();\n  step();\n  step();\n  step();\n  check(1);\n});\n", ("check(1)", "check(2)"));
        assert!(!has(&call, "describeThing"), "呼び出しを、定義と取り違えない: {call:?}");
        let method = looked("n-method", "a.py", &format!("class CartBox:\n    def total_price(self):\n{}        return 1\n", FILL_PY.replace("    ", "        ")), ("return 1", "return 2"));
        assert!(has(&method, "total_price") && !has(&method, "CartBox"), "メソッドの中身なら、クラスを使う全部は見せない: {method:?}");
        let ctor = looked("n-ctor", "a.py", &format!("class CartBox:\n    def __init__(self):\n{}        self.v = 1\n", FILL_PY.replace("    ", "        ")), ("self.v = 1", "self.v = 2"));
        assert!(has(&ctor, "CartBox") && !has(&ctor, "__init__"), "作るときの処理なら、クラスの名前で探す: {ctor:?}");
        let nested = looked("n-nested", "a.py", &format!("def outer_part():\n    def inner_part():\n{}        return 1\n", FILL_PY.replace("    ", "        ")), ("return 1", "return 2"));
        assert!(has(&nested, "outer_part") && has(&nested, "inner_part"), "内側の関数は、外側からしか使えない: {nested:?}");
    }

    #[test]
    fn block_name_tells_definitions_from_calls_and_control_flow() {
        for (path, line, after_params, want) in [
            ("a.ts", "  totalPrice(sku: string): number {", false, Some("totalPrice")),
            ("a.ts", "  static async load_all<T>(x: T) {", false, Some("load_all")),
            ("a.ts", "  get(key) {", false, Some("get")),
            ("a.ts", "  handler = async (e) => {", false, Some("handler")),
            ("a.ts", "  totalPrice(", true, Some("totalPrice")),
            ("a.ts", "  someCall(", false, None),
            ("a.ts", "  if (ready) {", false, None),
            ("a.ts", "  } else if (x) {", false, None),
            ("a.ts", "  items.forEach((i) => {", false, None),
            ("a.ts", "  describe(\"x\", () => {", false, None),
            ("a.ts", "  const total = sum(a) {", false, None),
            ("a.java", "    public List<String> namesOf(int id) throws IOException {", false, Some("namesOf")),
            ("a.cpp", "int Cart::total_price(int sku) const {", false, Some("total_price")),
            ("a.c", "int get_price(int sku)", true, Some("get_price")),
            ("a.c", "    check_all(sku);", false, None),
            ("a.kt", "    launch(Dispatchers.IO) {", false, None),
            ("a.kt", "    fun totalPrice(sku: Int): Int {", false, Some("totalPrice")),
            ("a.py", "LIMITS = {", false, Some("LIMITS")),
            ("a.py", "    local = {", false, None),
            ("a.rs", "    Some(x) => {", false, None),
        ] {
            assert_eq!(block_name(path, line, after_params), want, "{path}: {line}");
        }
    }

    /// `change` のとおりに変えたとき、調べた名前。
    fn looked(tag: &str, file: &str, before: &str, change: (&str, &str)) -> Vec<String> {
        body_change(tag, file, before, change, ("user.txt", "x\n")).0.names.into_iter().map(|n| n.name).collect()
    }

    fn has(v: &[String], n: &str) -> bool {
        v.iter().any(|x| x == n)
    }

    #[test]
    fn a_value_deep_inside_a_definition_still_leads_to_it() {
        let src = format!("export function getPrice(sku: string): number {{\n  if (ready) {{\n    for (const x of list) {{\n{}      total = 100;\n    }}\n  }}\n  const options = {{\n{}    tax: 8,\n  }};\n  return total;\n}}\n", "      step();\n".repeat(5), "    a: 1,\n".repeat(5));
        for (tag, change) in [("deep-if", ("total = 100", "total = 10000")), ("deep-options", ("tax: 8", "tax: 10"))] {
            let v = looked(tag, "a.ts", &src, change);
            assert!(has(&v, "getPrice") && !has(&v, "options"), "{tag}: {v:?}");
        }
        let tf = "resource \"aws_db_instance\" \"orders\" {\n  a = 1\n  b = 1\n  c = 1\n  d = 1\n  lifecycle {\n    x = 1\n    y = 1\n    z = 1\n    prevent_destroy = true\n  }\n}\n";
        let (rel, text) = body_change("deep-tf", "v.tf", tf, ("= true", "= false"), ("user.tf", "output \"x\" {\n  value = aws_db_instance.orders.id\n}\n"));
        assert_eq!(report(&rel, "orders").why, "中身が変更された定義");
        assert!(text.contains("`user.tf`"), "{text}");
    }

    #[test]
    fn a_changed_signature_is_looked_up_before_definitions_changed_only_inside() {
        let bodies: String = (0..12).map(|i| format!("def a_rather_long_name_{i:02}():\n{FILL_PY}    return 1\n\n")).collect();
        let before = format!("{bodies}def taxes(a):\n    pass\n");
        let after = before.replace("return 1", "return 2").replace("taxes(a)", "taxes(a, b)");
        let (rel, _) = run_change("rank", &own(&[("a.py", &before), ("user.py", "taxes(1)\n")]), "a.py", &after, &Limits::default());
        assert_eq!(rel.names[0].name, "taxes", "{:?}", rel.names);
        assert_eq!(rel.not_looked_up.len(), 1);
    }

    #[test]
    fn a_function_named_like_a_constructor_is_looked_up_when_there_is_no_class() {
        let v = looked("ctor-top", "a.ts", &format!("export function initialize(config) {{\n{FILL_TS}  return 100;\n}}\n"), ("100", "200"));
        assert!(has(&v, "initialize"), "{v:?}");
        let v = looked("ctor-class", "a.ts", &format!("export class CartBox {{\n  constructor(a) {{\n{}    this.v = 100;\n  }}\n}}\n", FILL_TS.replace("  ", "    ")), ("100", "200"));
        assert!(has(&v, "CartBox") && !has(&v, "constructor"), "{v:?}");
    }

    #[test]
    fn words_like_type_or_struct_in_a_signature_do_not_make_it_a_type() {
        let ts = format!("export class CartBox {{\n  setKind(type: string) {{\n{}    return 100;\n  }}\n}}\n", FILL_TS.replace("  ", "    "));
        let v = looked("type-arg", "a.ts", &ts, ("100", "200"));
        assert!(has(&v, "setKind") && !has(&v, "CartBox"), "{v:?}");
        let v = looked("struct-ret", "a.c", &format!("struct item *find_item(int id) {{\n{FILL_TS}  return 100;\n}}\n"), ("100", "200"));
        assert!(has(&v, "find_item") && !has(&v, "item"), "{v:?}");
        let v = looked("struct-def", "a.c", "typedef struct price_row {\n  int a;\n  int b;\n  int c;\n  int d;\n  int seconds;\n} price_row;\n", ("int seconds", "long seconds"));
        assert!(has(&v, "price_row"), "{v:?}");
    }

    #[test]
    fn comments_and_labels_at_the_line_start_do_not_stop_the_search() {
        for (tag, file, head, odd) in [
            ("odd-ts", "a.ts", "export function get_price(a) {", "// old();"),
            ("odd-ts2", "a.ts", "export function get_price(a) {", "/* old();\nmore */"),
            ("odd-py", "a.py", "def get_price(a):", "# old()"),
            ("odd-py2", "a.py", "def get_price(a):", "#old()"),
            ("odd-c", "a.c", "int get_price(int a) {", "out:"),
        ] {
            let end = if file == "a.py" { "" } else { "}\n" };
            let v = looked(tag, file, &format!("{head}\n    step();\n{odd}\n{}    return 100;\n{end}", "    step();\n".repeat(5)), ("100", "200"));
            assert!(has(&v, "get_price"), "{tag}: {v:?}");
        }
    }

    #[test]
    fn commas_inside_a_generic_return_type_do_not_hide_the_method() {
        for (tag, file, head, want) in [
            ("gen-java", "A.java", "public Map<String, List<Integer>> countBySku(int id) {", "countBySku"),
            ("gen-cs", "A.cs", "Dictionary<string, int> GetCounts() {", "GetCounts"),
            ("gen-ts", "a.ts", "pairUp<K, V extends Map<K, K>>(a: K) {", "pairUp"),
        ] {
            let v = looked(tag, file, &format!("class CartBox {{\n  {head}\n{}    return 100;\n  }}\n}}\n", "    step();\n".repeat(5)), ("100", "200"));
            assert!(has(&v, want) && !has(&v, "CartBox"), "{tag}: {v:?}");
        }
    }

    #[test]
    fn a_method_whose_signature_was_rewritten_shows_all_of_its_many_users() {
        let before = "export class CartBox {\n  totalPrice(sku) {\n    return 100;\n  }\n}\n";
        for (tag, after) in [("sig-both", before.replace("(sku)", "(sku, region)").replace("100", "200")), ("sig-only", before.replace("(sku)", "(sku, region)"))] {
            let mut files = own(&[("a.ts", before)]);
            files.extend((0..60).map(|i| (format!("u{i:02}.ts"), "show(cart.totalPrice(1));\n".to_string())));
            let (rel, _) = run_change(tag, &files, "a.ts", &after, &Limits::default());
            assert_eq!((report(&rel, "totalPrice").hits, report(&rel, "totalPrice").shown), (60, Some(60)), "{tag}");
            assert!(!rel.names.iter().any(|n| n.name == "CartBox"), "メソッドの行を変えただけで、クラスを使う全部は見せない: {tag}");
        }
        let added = looked("sig-added", "a.ts", before, ("  }\n}\n", "  }\n\n  brandNew(a) {\n    return 1;\n  }\n}\n"));
        assert!(!has(&added, "CartBox"), "メソッドを足しただけ: {added:?}");
    }

    #[test]
    fn an_old_commit_puts_the_users_of_its_own_class_first() {
        let before = "class CartBox:\n    def save(self):\n        return 1\n";
        let dir = repo("old-close", &[("m.py", before), ("a.py", "other.save()\n"), ("z.py", "CartBox().save()\n")]);
        std::fs::write(dir.join("m.py"), before.replace("(self)", "(self, x)")).unwrap();
        git(&dir, &["commit", "-qam", "change"]);
        std::fs::write(dir.join("m.py"), format!("{}{before}", "class Unrelated:\n    pass\n\n".repeat(4))).unwrap();
        let snap = snapshot::take_commit(dir.to_str().unwrap(), &snapshot::Limits::default(), "HEAD").unwrap();
        let rel = collect(&dir, &snap, &Limits::default(), Lang::Ja);
        let _ = std::fs::remove_dir_all(&dir);
        let first = rel.snippets.iter().find(|s| s.name == "save" && s.file != "m.py").unwrap();
        assert_eq!(first.file, "z.py", "{:?}", rel.snippets);
    }

    #[test]
    fn a_file_whose_version_cannot_be_read_is_told_to_the_user() {
        let before = format!("def get_price(a):\n{FILL_PY}    return 100\n");
        let dir = repo("no-version", &[("a.py", &before), ("gone.py", "def old_one():\n    pass\n")]);
        std::fs::write(dir.join("a.py"), before.replace("100", "200")).unwrap();
        std::fs::remove_file(dir.join("gone.py")).unwrap();
        std::fs::write(dir.join("new.py"), "def new_one():\n    pass\n").unwrap();
        let snap = snap_of(&dir);
        let quiet = collect(&dir, &snap, &Limits::default(), Lang::Ja);
        // 差分を作ったあとで、どちらも変わった
        std::fs::write(dir.join("a.py"), "x = 1\n").unwrap();
        std::fs::write(dir.join("new.py"), "x = 1\n").unwrap();
        let rel = collect(&dir, &snap, &Limits::default(), Lang::Ja);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!quiet.notes.iter().any(|n| n.contains("差分と同じ版")), "{:?}", quiet.notes);
        let told: Vec<_> = rel.notes.iter().filter(|n| n.contains("差分と同じ版")).collect();
        assert!(told.len() == 1 && told[0].contains("a.py"), "消した・足したファイルは、伝えない: {:?}", rel.notes);
    }

    #[test]
    fn many_changed_lines_do_not_make_the_search_quadratic() {
        let n = 30_000;
        for unit in ["insert into t values (1);\n", "  {\n    \"a\": 1\n  },\n", "  { \"a\": 1 },\n"] {
            let text = format!("[\n{}", unit.repeat(n / unit.lines().count()));
            let changed: Vec<Changed> = text.lines().enumerate().skip(1).map(|(i, l)| Changed { at: i as u32 + 1, added: true, text: l }).collect();
            let t0 = std::time::Instant::now();
            enclosing_defs("data.json", &text, &changed);
            assert!(t0.elapsed() < Duration::from_secs(3), "{unit:?}: {:?}", t0.elapsed());
        }
    }

    #[test]
    fn a_constant_changed_on_one_line_shows_all_of_its_many_users() {
        for (tag, file, line, name) in [
            ("c-py", "a.py", "UPLOAD_LIMIT = 30", "UPLOAD_LIMIT"),
            ("c-py-type", "a.py", "UPLOAD_LIMIT: int = 30", "UPLOAD_LIMIT"),
            ("c-py-class", "a.py", "class Conf:\n    UPLOAD_LIMIT = 30", "UPLOAD_LIMIT"),
            ("c-java", "A.java", "class Conf {\n  private static final Map<String, Integer> LIMITS = of(30);\n}", "LIMITS"),
            ("c-cs", "A.cs", "class Conf {\n  public const int MaxItems = 30;\n}", "MaxItems"),
            ("c-ts", "a.ts", "class Conf {\n  static readonly maxItems: number = 30;\n}", "maxItems"),
            ("c-kt", "a.kt", "class Conf {\n  companion object {\n    const val MAX_ITEMS = 30\n  }\n}", "MAX_ITEMS"),
            ("c-rs", "a.rs", "impl Conf {\n    pub const MAX_ITEMS: usize = 30;\n}", "MAX_ITEMS"),
            ("c-cpp", "a.cpp", "class Conf {\n  static constexpr int kMaxItems = 30;\n};", "kMaxItems"),
            ("c-define", "a.h", "#define MAX_ITEMS 30", "MAX_ITEMS"),
            ("c-rb", "a.rb", "class Conf\n  MAX_ITEMS = 30\nend", "MAX_ITEMS"),
        ] {
            let before = format!("{line}\n");
            let mut files = own(&[(file, &before)]);
            files.extend((0..60).map(|i| (format!("u{i:02}.txt"), format!("use({name})\n"))));
            files.extend((0..3).map(|i| (format!("v{i}.txt"), "new Conf()\n".to_string())));
            let (rel, _) = run_change(tag, &files, file, &before.replace("30", "3000"), &Limits::default());
            assert_eq!((report(&rel, name).hits, report(&rel, name).shown), (60, Some(60)), "{tag}");
            assert!(!rel.names.iter().any(|n| n.name == "Conf"), "{tag}: 定数の値を変えただけで、クラスを使う全部は見せない");
        }
    }

    #[test]
    fn a_line_that_only_looks_like_a_constant_is_not_a_definition() {
        for (path, line) in [
            ("a.py", "    limit = 30"),
            ("a.py", "    if LIMIT == 3:"),
            ("a.py", "LIMIT == 3"),
            ("a.py", "LIMIT += 1"),
            ("a.py", "Conf.LIMIT = 3"),
            ("a.py", "call(LIMIT=3)"),
            ("a.ts", "  const options = {"),
            ("a.ts", "  LIMIT = 3;"),
            ("a.cpp", "  const int count = size;"),
            ("A.java", "    final int count = 3;"),
            ("a.rs", "    let LIMIT = 3;"),
            ("a.md", "LIMIT = 30"),
        ] {
            assert_eq!(constant_def(path, line), None, "{path}: {line}");
        }
    }

    #[test]
    fn counting_many_names_first_does_not_make_the_review_slow() {
        let long: String = (0..40_000).map(|i| format!("let value_{i} = other_{i} + something_{};\n", i % 300)).collect();
        let many: Vec<String> = (0..300).map(|i| format!("something_{i}")).collect();
        let files = own(&[("page.js", "render(1);\n"), ("long.js", &long), ("rare.js", "rareOneIsHere(1);\n")]);
        let t0 = std::time::Instant::now();
        let (rel, _) = run_change("count-many", &files, "page.js", &format!("render(rareOneIsHere, {});\n", many.join(", ")), &Limits::default());
        assert!(t0.elapsed() < Duration::from_secs(8), "{:?}", t0.elapsed());
        assert_eq!(rel.names[0].name, "rareOneIsHere", "時間切れにならず、少ない順に並ぶ");
    }
}
