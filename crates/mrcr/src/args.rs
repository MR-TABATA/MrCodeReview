use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "mrcr",
    version,
    about = "AI が書いた変更を、コミットする前に潰す。観点特化型コードレビュー CLI"
)]
pub struct Cli {
    /// シェル補完スクリプトを出力する (bash, zsh, fish)
    #[arg(long, value_name = "SHELL")]
    pub completions: Option<String>,

    #[command(subcommand)]
    pub command: Option<Commands>,

    #[command(flatten)]
    pub review: ReviewArgs,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// 変更をレビューする（既定コマンド）
    Review(ReviewArgs),
    /// 利用可能な観点（レシピ）の一覧を表示する（サブコマンドを省くと一覧）
    Recipes(RecipesArgs),
    /// シェル補完スクリプトを出力する
    Completions {
        /// 対象シェル (bash, zsh, fish, powershell)
        shell: String,
    },
    /// エージェントに渡す「対応」の指摘を取り、直した結果を報告する（Mac アプリで「対応」にした指摘が対象）
    Handoff {
        #[command(subcommand)]
        action: HandoffAction,
    },
    /// MCP（Model Context Protocol）サーバーを起動し、コーディングエージェント（agy, Claude Code 等）と双方向連携する
    Mcp {
        #[command(subcommand)]
        action: Option<McpAction>,
    },
    /// このリポジトリの観点（.mrcodereview/recipes/）とパスごとの指示（.mrcodereview/instructions/）を、使ってよいか確認する（確認が済むまで、これらは使われない）
    Trust {
        /// 対象リポジトリのパス
        #[arg(short = 'C', long, default_value = ".")]
        repo: PathBuf,
        /// 確認を取り消す
        #[arg(long)]
        revoke: bool,
        /// 聞かずに確認する（端末でないとき用。内容を確かめたうえで使う）
        #[arg(long)]
        yes: bool,
        /// 確認の状態だけを出す（終了コード: 確認済み・対象なし=0、未確認・変更あり=1、記録を読めない=2）
        #[arg(long)]
        status: bool,
        /// --status の出力を JSON にする
        #[arg(long)]
        json: bool,
    },
    /// コミットのあとに、自動でレビューを走らせる Git フック（post-commit）を、入れる・外す・見る。結果は、通常の履歴に入る（コミットは止めない）
    Hook {
        #[command(subcommand)]
        action: HookAction,
    },
}

/// `mrcr recipes`。サブコマンドを省くと、観点の一覧（`list` と同じ）。
/// `-C` と `-l` は `global`: `mrcr recipes -C <repo> list` と `mrcr recipes list -C <repo>` のどちらでも効く。
#[derive(Args, Debug)]
pub struct RecipesArgs {
    #[command(subcommand)]
    pub action: Option<RecipesAction>,

    /// 対象リポジトリのパス
    #[arg(short = 'C', long, default_value = ".", global = true)]
    pub repo: PathBuf,

    /// 表示言語 (ja | en)
    #[arg(short = 'l', long, default_value = "ja", global = true)]
    pub lang: String,
}

#[derive(Subcommand, Debug)]
pub enum RecipesAction {
    /// 観点の一覧を表示する（サブコマンドを省いたときと同じ）
    List,
    /// 観点の本文を表示する。実際に使われる側（リポジトリ側に同じ id があれば、その上書き）を出し、提供元を添える
    Show {
        /// 表示する観点の id
        id: String,
    },
    /// リポジトリ側の観点（.mrcodereview/recipes/*.md）を検査する。`--ai` を付けなければ LLM は呼ばない。エラーがあれば終了コード 1、警告だけなら 0（--strict で 1）、検査できないとき 2
    Check {
        /// 検査する観点の id。省くと、リポジトリ側の観点すべて（組み込みの観点は対象外）
        id: Option<String>,

        /// 警告があるときも、終了コードを 1 にする
        #[arg(long)]
        strict: bool,

        /// 結果を JSON で標準出力に出す（終了コードは同じ。検査できないときは、標準出力は空で、理由は標準エラー）
        #[arg(long)]
        json: bool,

        /// さらに、LLM で、誤字・内容の矛盾・実現できない指示を確かめる。外部の LLM の API を呼び、料金がかかる（API キーが要る。観点ファイルの本文を送る）。付けなければ、LLM は呼ばない。指摘は警告として数える（引用が観点ファイルに無い指摘は、除く）。エラーのある観点は、送らない
        #[arg(long)]
        ai: bool,

        /// `--ai` で使う LLM モデル名（未指定時: claude-sonnet-5-5）
        #[arg(short = 'm', long, requires = "ai")]
        model: Option<String>,

        /// `--ai` で、LLM の返事を待つ時間の上限（秒。10〜3600）
        #[arg(long, default_value_t = 300, value_parser = clap::value_parser!(u64).range(10..=3600), requires = "ai")]
        timeout: u64,

        /// 試験用: 外部 API を呼ばずにモック応答を使う
        #[arg(long, hide = true, requires = "ai")]
        mock: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum HookAction {
    /// フックを入れて、ON にする（既存のフックは壊さない。観点は、保存される）
    Enable {
        /// 対象リポジトリのパス
        #[arg(short = 'C', long, default_value = ".")]
        repo: PathBuf,

        /// レビュー観点（カンマ区切りで複数指定可）
        #[arg(short = 'r', long, default_value = "bugs")]
        recipe: String,

        /// 設計書が要る観点（`spec` など）に渡す設計書。リポジトリ内の相対パス（.md / .txt）。複数回指定できる（最大 5 件）
        #[arg(long, value_name = "PATH")]
        spec: Vec<String>,

        /// 設計書フォルダ（リポジトリの外。画面で選んで保存したもの）の中の設計書。設計書フォルダからの相対パス（.md / .markdown / .txt）。複数回指定できる（`--spec` と合わせて最大 5 件）。設計書フォルダは、先に画面で、このリポジトリに選んでおく
        #[arg(long, value_name = "PATH")]
        ext_spec: Vec<String>,
    },
    /// フックを外して、OFF にする（観点の設定は残す）
    Disable {
        /// 対象リポジトリのパス
        #[arg(short = 'C', long, default_value = ".")]
        repo: PathBuf,
    },
    /// 最近の実行の経過を見る（どのコミットを、どの観点で、いつ・何件・何秒で。実行中のものも出る）
    Log {
        /// 対象リポジトリのパス
        #[arg(short = 'C', long, default_value = ".")]
        repo: PathBuf,

        /// 出す実行の数（新しい順）
        #[arg(short = 'n', long, default_value_t = 5)]
        count: usize,

        /// 構造化した JSON で出す
        #[arg(long)]
        json: bool,
    },
    /// 状態を見る（ON/OFF・観点・フックが入っているか・直近の実行の結果）
    Status {
        /// 対象リポジトリのパス
        #[arg(short = 'C', long, default_value = ".")]
        repo: PathBuf,

        /// 構造化した JSON で出す
        #[arg(long)]
        json: bool,
    },
    /// Git のフックから呼ばれる（人が呼ぶものではない）。直近のコミットをレビューして、結果を履歴とログに残す。常に終了コード 0
    #[command(hide = true)]
    Run {
        /// フックの名前（いまは post-commit だけ）
        name: String,

        /// 経過を、標準エラーに出す（手で実行して、様子を見るとき。経過は、`hooks.log` には、いつも記録される）
        #[arg(long)]
        verbose: bool,

        /// 試験用: 外部 API を呼ばずにモック応答を使用する
        #[arg(long, hide = true)]
        mock: bool,
    },
}

#[derive(Subcommand, Debug, PartialEq)]
pub enum McpAction {
    /// 各エージェント（agy, Claude Code）の設定ファイルに mrcr mcp を登録する
    Setup,
}

#[derive(Subcommand, Debug)]
pub enum HandoffAction {
    /// 対応の指摘が残っているレビューの一覧（何も渡さない。記録もしない）
    List {
        /// 対象リポジトリのパス
        #[arg(short = 'C', long, default_value = ".")]
        repo: PathBuf,

        /// 構造化した JSON で出す
        #[arg(long)]
        json: bool,
    },
    /// 渡す指摘を取る。この瞬間を「渡した」として記録する。引数なしなら、このリポジトリで対応が残っているレビューを、まとめて
    Get {
        /// このレビューだけを取る（`list` で分かる ID）
        review_id: Option<String>,

        /// 対象リポジトリのパス
        #[arg(short = 'C', long, default_value = ".")]
        repo: PathBuf,

        /// 構造化した JSON で出す
        #[arg(long)]
        json: bool,
    },
    /// 直した結果（申告）を保存する。渡された「直す」の指摘にだけ書ける。保存した内容を、標準出力に出す
    #[command(group(clap::ArgGroup::new("verdict").required(true).multiple(false).args(["did", "skipped"])))]
    Report {
        /// レビューの ID（`get` が見せたもの）
        review_id: String,

        /// 指摘。`get` が見せた ID（`mrcr:<レビュー>#<番号>`）か、番号（1 始まり。`#2` でもよい）。カンマ区切りで、複数を指定できる（`1,2,5`。同じ判定・同じ文章を、全部に保存する。1 つでも、渡されていない指摘があれば、何も保存しない）
        finding: String,

        /// 直した
        #[arg(long)]
        did: bool,

        /// 直さなかった（理由を `--text` に書く）
        #[arg(long)]
        skipped: bool,

        /// 何をしたか／なぜ直さなかったか
        #[arg(long)]
        text: String,

        /// エージェントの名前（英数字と `-_.`、40 文字まで）
        #[arg(long, default_value = "agent", value_name = "NAME")]
        client: String,
    },
}

#[derive(Args, Debug, Clone)]
pub struct ReviewArgs {
    /// レビュー対象の単一文書ファイル（.md / .txt）。指定した場合は Git 差分ではなくこのファイル全文をレビューする
    #[arg(value_name = "FILE")]
    pub file: Option<PathBuf>,

    /// レビュー観点（カンマ区切りで複数指定可。例: bugs,security。ファイル指定時はデフォルトで文書レビュー観点）
    #[arg(short = 'r', long)]
    pub recipe: Option<String>,

    /// 全観点を一括実行する（組み込み＋リポジトリの .mrcodereview/recipes/ の独自レシピ。`<!-- opt-in -->` の印のある観点と conventions は含まない）
    #[arg(long)]
    pub all: bool,

    /// 対象リポジトリのパス
    #[arg(short = 'C', long, default_value = ".")]
    pub repo: PathBuf,

    /// 差分の比較元（HEAD, HEAD~1, ブランチ名など）
    #[arg(short = 'b', long, default_value = "HEAD")]
    pub base: String,

    /// 最新の成功した手動レビュー以降（または未コミット）の差分をレビューする
    #[arg(long, conflicts_with_all = ["commit", "file"])]
    pub since_last: bool,

    /// 実行契機（"cli" | "hook" | "gui" 等。内部フラグ）
    #[arg(long, hide = true)]
    pub trigger: Option<String>,

    /// コミット 1 つ（REV~1..REV）だけをレビューする。REV を省くと HEAD（直近のコミット）。未コミットの変更は含めない（post-commit のフック用）
    #[arg(long, value_name = "REV", num_args = 0..=1, default_missing_value = "HEAD", conflicts_with = "base")]
    pub commit: Option<String>,

    /// 出力形式 (md | json)
    #[arg(short = 'f', long, default_value = "md", value_parser = ["md", "json"])]
    pub format: String,

    /// 出力先ファイルパス（指定なしの場合は既定で .mrcodereview/out/review.<format> に保存）
    #[arg(short = 'o', long)]
    pub output: Option<PathBuf>,

    /// 結果を標準出力にのみ出力する（ファイルに書き出さない）
    #[arg(long)]
    pub stdout: bool,

    /// レビュー結果をローカル SQLite DB に保存しない（CI / ステートレス実行用）
    #[arg(long)]
    pub no_save: bool,

    /// 使用する LLM モデル名（未指定時はデフォルト: claude-sonnet-5-5）
    #[arg(short = 'm', long)]
    pub model: Option<String>,

    /// 表示・プロンプトの言語 (ja | en)
    #[arg(short = 'l', long, default_value = "ja")]
    pub lang: String,

    /// LLM の返事を待つ時間の上限（秒。10〜3600）。大きな差分や、考える時間の長いモデルでは延ばす
    #[arg(long, default_value_t = 300, value_parser = clap::value_parser!(u64).range(10..=3600))]
    pub timeout: u64,

    /// 設計書・仕様書のファイルパス（例: docs/spec.md または docs/spec.md:##認証仕様）。複数回指定できる（最大 5 件・合計 30,000 文字）。`-` は標準入力（1 回まで）
    #[arg(long, value_name = "PATH[:SECTION]")]
    pub spec: Vec<String>,

    /// 設計書フォルダ（リポジトリの外）の中の設計書。設計書フォルダからの相対パス（例: MrCodeReview/design.md または design.md:##認証）。複数回指定できる（`--spec` と合わせて最大 5 件・合計 30,000 文字）。設計書フォルダは、画面で選んで保存したもの、または `--spec-dir`
    #[arg(long, value_name = "PATH[:SECTION]")]
    pub ext_spec: Vec<String>,

    /// この実行だけ使う設計書フォルダ（リポジトリの外）。保存した設定より優先する。`--ext-spec` と一緒に使う
    #[arg(long, value_name = "DIR", requires = "ext_spec")]
    pub spec_dir: Option<std::path::PathBuf>,

    /// 設計書・要件のテキスト直接入力（貼り付け・標準入力相当）
    #[arg(long, value_name = "TEXT")]
    pub spec_text: Option<String>,

    /// 重大度のしきい値（high | medium | low）。付けると、終了コードが「しきい値以上の、根拠一致の指摘があれば 1、なければ 0」になる（CI・pre-push 向け）。付けなければ、指摘が 1 件でもあれば 1
    #[arg(long, value_name = "SEVERITY", value_parser = ["high", "medium", "low"])]
    pub fail_on: Option<String>,

    /// 試験用: 外部 API を呼ばずにモック応答を使用する
    #[arg(long, hide = true)]
    pub mock: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `mrcr review --timeout N` と、サブコマンドなしの `mrcr --timeout N` の、どちらの入口でも同じ値になる。
    fn timeout_of(args: &[&str]) -> Result<u64, clap::Error> {
        let mut argv = vec!["mrcr"];
        argv.extend_from_slice(args);
        let cli = Cli::try_parse_from(argv)?;
        Ok(match cli.command {
            Some(Commands::Review(r)) => r.timeout,
            _ => cli.review.timeout,
        })
    }

    fn recipes_of(args: &[&str]) -> Result<RecipesArgs, clap::Error> {
        let mut argv = vec!["mrcr", "recipes"];
        argv.extend_from_slice(args);
        match Cli::try_parse_from(argv)?.command {
            Some(Commands::Recipes(a)) => Ok(a),
            other => panic!("recipes に読まれなかった: {other:?}"),
        }
    }

    #[test]
    fn the_whole_command_definition_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn recipes_without_a_subcommand_keeps_the_old_options_and_defaults() {
        let a = recipes_of(&[]).unwrap();
        assert!(a.action.is_none());
        assert_eq!(a.repo, PathBuf::from("."));
        assert_eq!(a.lang, "ja");
        let a = recipes_of(&["-C", "x", "-l", "en"]).unwrap();
        assert!(a.action.is_none());
        assert_eq!((a.repo, a.lang.as_str()), (PathBuf::from("x"), "en"));
        let a = recipes_of(&["--repo", "x", "--lang", "en"]).unwrap();
        assert_eq!((a.repo, a.lang.as_str()), (PathBuf::from("x"), "en"));
    }

    #[test]
    fn recipes_list_takes_the_same_options_before_or_after_the_subcommand() {
        for argv in [&["list", "-C", "x", "-l", "en"][..], &["-C", "x", "-l", "en", "list"][..], &["-C", "x", "list", "-l", "en"][..]] {
            let a = recipes_of(argv).unwrap_or_else(|e| panic!("{argv:?}: {e}"));
            assert!(matches!(a.action, Some(RecipesAction::List)), "{argv:?}");
            assert_eq!((a.repo.as_path(), a.lang.as_str()), (std::path::Path::new("x"), "en"), "{argv:?}");
        }
    }

    #[test]
    fn recipes_rejects_an_unknown_subcommand() {
        assert!(recipes_of(&["nonexistent"]).is_err());
    }

    #[test]
    fn timeout_defaults_to_300_seconds_on_both_entry_points() {
        assert_eq!(timeout_of(&["review"]).unwrap(), 300);
        assert_eq!(timeout_of(&[]).unwrap(), 300);
    }

    #[test]
    fn timeout_accepts_the_range_limits_and_values_inside() {
        for entry in [&["review"][..], &[][..]] {
            for n in ["10", "11", "900", "3599", "3600"] {
                let mut a = entry.to_vec();
                a.extend_from_slice(&["--timeout", n]);
                assert_eq!(timeout_of(&a).unwrap(), n.parse::<u64>().unwrap(), "{n} は範囲内のはず");
            }
        }
    }

    #[test]
    fn timeout_rejects_values_just_outside_the_range_and_names_the_range() {
        for entry in [&["review"][..], &[][..]] {
            for n in ["9", "3601", "0", "99999"] {
                let mut a = entry.to_vec();
                a.extend_from_slice(&["--timeout", n]);
                let e = timeout_of(&a).expect_err(&format!("{n} は範囲外のはず"));
                assert_eq!(e.kind(), clap::error::ErrorKind::ValueValidation, "{n}: {e}");
                assert!(e.to_string().contains("10..=3600"), "エラーに範囲が出る: {e}");
            }
        }
    }

    #[test]
    fn timeout_rejects_non_numbers_negative_numbers_and_a_missing_value() {
        for bad in ["abc", "", "1.5", "-5", "10s"] {
            let e = timeout_of(&["review", &format!("--timeout={bad}")]).expect_err(&format!("{bad:?} は数ではない/負"));
            assert_eq!(e.kind(), clap::error::ErrorKind::ValueValidation, "{bad:?}: {e}");
        }
        let e = timeout_of(&["review", "--timeout"]).expect_err("値が無い");
        assert!(e.to_string().contains("--timeout"), "値が無いときも、どのオプションかを言う: {e}");
    }

    fn handoff(args: &[&str]) -> Result<HandoffAction, clap::Error> {
        let mut argv = vec!["mrcr", "handoff"];
        argv.extend_from_slice(args);
        match Cli::try_parse_from(argv)?.command {
            Some(Commands::Handoff { action }) => Ok(action),
            other => panic!("handoff ではない: {other:?}"),
        }
    }

    #[test]
    fn handoff_get_takes_an_optional_review_id_and_defaults_to_the_current_directory() {
        match handoff(&["get"]).unwrap() {
            HandoffAction::Get { review_id, repo, json } => assert_eq!((review_id, repo, json), (None, PathBuf::from("."), false)),
            other => panic!("{other:?}"),
        }
        match handoff(&["get", "1793-ab", "-C", "/r", "--json"]).unwrap() {
            HandoffAction::Get { review_id, repo, json } => assert_eq!((review_id.as_deref(), repo, json), (Some("1793-ab"), PathBuf::from("/r"), true)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn handoff_report_needs_exactly_one_of_did_and_skipped() {
        match handoff(&["report", "r1", "2", "--did", "--text", "直した"]).unwrap() {
            HandoffAction::Report { review_id, finding, did, skipped, text, client } => {
                assert_eq!((review_id.as_str(), finding.as_str(), did, skipped, text.as_str(), client.as_str()), ("r1", "2", true, false, "直した", "agent"));
            }
            other => panic!("{other:?}"),
        }
        match handoff(&["report", "r1", "#2", "--skipped", "--text", "前提が違う", "--client", "claude-code"]).unwrap() {
            HandoffAction::Report { did, skipped, client, .. } => assert_eq!((did, skipped, client.as_str()), (false, true, "claude-code")),
            other => panic!("{other:?}"),
        }
        let neither = handoff(&["report", "r1", "2", "--text", "x"]).expect_err("どちらも無い");
        assert_eq!(neither.kind(), clap::error::ErrorKind::MissingRequiredArgument, "{neither}");
        let both = handoff(&["report", "r1", "2", "--did", "--skipped", "--text", "x"]).expect_err("両方");
        assert_eq!(both.kind(), clap::error::ErrorKind::ArgumentConflict, "{both}");
        let no_text = handoff(&["report", "r1", "2", "--did"]).expect_err("文章が無い");
        assert_eq!(no_text.kind(), clap::error::ErrorKind::MissingRequiredArgument, "{no_text}");
    }

    #[test]
    fn handoff_has_no_release_or_revoke_subcommand() {
        for name in ["release", "revoke"] {
            let e = handoff(&[name, "r1"]).expect_err(name);
            assert_eq!(e.kind(), clap::error::ErrorKind::InvalidSubcommand, "{name}: {e}");
        }
    }
}
